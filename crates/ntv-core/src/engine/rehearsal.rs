//! Owner-authorized disposable recovery with retained attempts and exact retries.
use super::*;
use crate::setup_paths::SafeDir;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RehearsalReport {
    pub rehearsal_version: u32,
    pub request_id: Uuid,
    pub actor: String,
    pub time: String,
    pub destination: PathBuf,
    pub saved_state: u64,
    pub files: usize,
    pub bytes: u64,
    pub verified_saved_states: usize,
    pub embedded_archives: usize,
    pub deleted_archive_records: usize,
    pub limits: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    fingerprint: String,
    project: Uuid,
    instance: Option<Uuid>,
    bundle_digest: String,
    actor: String,
    time: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    attempt: String,
    digest: String,
    report: RehearsalReport,
}

pub fn rehearse_backup(
    from: &Path,
    file: &Path,
    destination: &Path,
    request_id: Uuid,
) -> Result<(RehearsalReport, InspectionGuard)> {
    bundle_validation::validate_input_path(file)?;
    bundle_validation::validate_input_path(destination)?;
    let destination = crate::setup_paths::absolute(destination)?;
    let file = crate::setup_paths::absolute(file)?;
    let (live, guard) = owner_inspection::open(from)?;
    let project = live.project()?;
    let parent = SafeDir::open(destination.parent().ok_or(Error::Unavailable)?, false)?;
    let name = destination
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Unavailable)?;
    super::rehearsal_build::check_destination(&live, guard.owner_root(), &destination)?;
    let fingerprint = blake3::hash(&serde_json::to_vec(&(
        "rehearse-backup",
        &file,
        &destination,
        request_id,
    ))?)
    .to_hex()
    .to_string();
    let sandbox_name = format!(".ntv-rehearsal-{request_id}");
    let sandbox_path = parent.path.join(&sandbox_name);
    let existing = fs::symlink_metadata(&sandbox_path).is_ok();
    // Validate before creating any output. A replay never accepts a different input.
    let bundle = bundle_validation::load(&file, Some(project.id))?;
    if !existing && fs::symlink_metadata(&destination).is_ok() {
        return Err(Error::StoreNotEmpty(destination));
    }
    let sandbox = parent.child(&sandbox_name, true)?;
    sandbox.require_owned()?;
    use std::os::unix::fs::PermissionsExt;
    if fs::metadata(&sandbox.path)?.permissions().mode() & 0o777 != 0o700 {
        return Err(Error::Unavailable);
    }
    let lock = sandbox.open_file("lock", true, true)?;
    lock.try_lock_exclusive().map_err(|_| Error::Busy)?;
    let request = if sandbox.path.join("request.json").exists() {
        let r: Request = serde_json::from_slice(&sandbox.read("request.json")?)?;
        if r.fingerprint != fingerprint
            || r.project != project.id
            || r.instance != project.instance_id
            || r.bundle_digest != bundle.digest
        {
            return Err(Error::RequestMismatch);
        }
        r
    } else {
        // Before an immutable request exists, only an empty private workspace and lock are ours.
        if fs::read_dir(&sandbox.path)?.any(|e| e.is_ok_and(|e| e.file_name() != "lock")) {
            return Err(Error::RecoveryPending);
        }
        let r = Request {
            fingerprint,
            project: project.id,
            instance: project.instance_id,
            bundle_digest: bundle.digest.clone(),
            actor: project.owner,
            time: Store::now(),
        };
        sandbox.replace("request.json", &serde_json::to_vec(&r)?)?;
        r
    };
    crate::fault::point("rehearsal_requested")?;
    let ready_path = sandbox.path.join("ready.json");
    let ready: Ready = if ready_path.exists() {
        serde_json::from_slice(&sandbox.read("ready.json")?)?
    } else {
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(Error::StoreNotEmpty(destination));
        }
        let attempt = format!("attempt-{}", Uuid::new_v4());
        let folder = sandbox.child(&attempt, true)?;
        let report = super::rehearsal_build::build(
            &bundle,
            &folder,
            &destination,
            request_id,
            &request.actor,
            &request.time,
        )?;
        let digest = crate::publication::fingerprint(&folder.path)?;
        let ready = Ready {
            attempt,
            digest,
            report,
        };
        sandbox.replace("ready.json", &serde_json::to_vec(&ready)?)?;
        ready
    };
    if !ready.attempt.starts_with("attempt-")
        || Uuid::parse_str(&ready.attempt[8..]).is_err()
        || ready.report.destination != destination
        || ready.report.request_id != request_id
    {
        return Err(Error::Integrity(
            "invalid rehearsal publication receipt".into(),
        ));
    }
    guard.revalidate()?;
    parent.revalidate()?;
    let attempt = sandbox.path.join(&ready.attempt);
    if fs::symlink_metadata(&destination).is_ok() {
        super::rehearsal_build::verify_output(&destination)?;
        if fs::symlink_metadata(&attempt).is_ok()
            || crate::publication::fingerprint(&destination)? != ready.digest
        {
            return Err(Error::RecoveryPending);
        }
    } else {
        super::rehearsal_build::verify_output(&attempt)?;
        if crate::publication::fingerprint(&attempt)? != ready.digest {
            return Err(Error::Integrity("rehearsal attempt changed".into()));
        }
        crate::fault::point("rehearsal_ready")?;
        // Both paths are anchored to retained descriptors; never overwrite an existing entry.
        super::rehearsal_build::publish(&sandbox, &ready.attempt, &parent, name)?;
        crate::fault::point("rehearsal_published")?;
    }
    super::rehearsal_build::verify_output(&destination)?;
    if crate::publication::fingerprint(&destination)? != ready.digest {
        return Err(Error::Integrity("published rehearsal changed".into()));
    }
    guard.revalidate()?;
    parent.revalidate()?;
    Ok((ready.report, guard))
}
