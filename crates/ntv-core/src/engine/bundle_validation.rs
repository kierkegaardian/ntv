//! Opens a native backup of either format, then runs the same complete
//! validation for check, coverage, rehearsal, upgrade and restore.
use super::*;
use crate::backup_files::BackupFiles;
use std::io::{BufReader, Read, Seek};

pub(super) struct ValidatedBundle {
    pub digest: String,
    pub store: Store,
    pub report: BackupCheck,
}

#[derive(Debug, serde::Serialize)]
pub struct BackupCheck {
    pub valid: bool,
    pub project_matches: bool,
    pub bundle_bytes: u64,
    pub decoded_bytes: u64,
    pub files: usize,
    pub saved_states: usize,
    pub manifests: usize,
    pub objects: usize,
    pub embedded_archives: usize,
    pub deleted_archive_records: usize,
}

pub(super) fn validate_input_path(path: &Path) -> Result<()> {
    let value = path
        .to_str()
        .ok_or_else(|| Error::UnsafePath("non-UTF8 input".into()))?;
    if value.is_empty()
        || value.contains(['\\', '\0'])
        || value.ends_with('/')
        || value
            .trim_start_matches('/')
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..")
        || value.starts_with("//")
    {
        return Err(Error::UnsafePath(
            "use a literal backup file path without aliases or traversal".into(),
        ));
    }
    Ok(())
}

pub(super) fn load(path: &Path, expected_project: Option<Uuid>) -> Result<ValidatedBundle> {
    validate_input_path(path)?;
    let absolute = crate::setup_paths::absolute(path)?;
    let parent =
        crate::setup_paths::SafeDir::open(absolute.parent().ok_or(Error::Unavailable)?, false)?;
    let mut file = parent.open_file(
        absolute
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Error::Unavailable)?,
        false,
        false,
    )?;
    let before = file.metadata()?;
    let mut start = [0; 512];
    let read = file.by_ref().take(512).read(&mut start)?;
    file.rewind()?;
    let opened = if crate::backup_reader::recognised(&start[..read]) {
        let found =
            crate::backup_reader::scan(BufReader::with_capacity(1 << 17, &file), before.len())?;
        Opened {
            project_id: found.project_id,
            digest: found.checksum,
            decoded_bytes: found.bytes,
            files: BackupFiles::in_file(file.try_clone()?, before.clone(), found.files),
        }
    } else if start[..read].starts_with(b"{") {
        decode(&mut file, before.len())?
    } else {
        return Err(Error::Integrity("this is not an NTV backup file".into()));
    };
    if crate::streaming::stamp(&before) != crate::streaming::stamp(&file.metadata()?) {
        return Err(Error::StaleView);
    }
    parent.revalidate()?;
    validate(opened, before.len(), expected_project)
}

/// A backup file whose own checksums are right; its history is not checked yet.
struct Opened {
    project_id: Uuid,
    /// Stands for the whole file.
    digest: String,
    decoded_bytes: u64,
    files: BackupFiles,
}

fn checked_total(total: u64, size: u64) -> Result<u64> {
    if size > MAX_BUNDLE_FILE_BYTES {
        return Err(Error::BackupFileTooLarge(size));
    }
    let total = total + size;
    if total > MAX_BUNDLE_BYTES {
        return Err(Error::BackupTotalTooLarge(total));
    }
    Ok(total)
}

/// The JSON file NTV wrote before 0.10.0, held in memory within its limits.
fn decode(file: &mut fs::File, length: u64) -> Result<Opened> {
    let limit = MAX_BUNDLE_BYTES * 2;
    if length > limit {
        return Err(Error::BackupEncodingTooLarge(length));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Error::BackupEncodingTooLarge(bytes.len() as u64));
    }
    let bundle: NativeBundle = serde_json::from_slice(&bytes)?;
    if bundle.payload.format != FORMAT_VERSION {
        return Err(Error::Integrity("unsupported bundle format".into()));
    }
    if blake3::hash(&serde_json::to_vec(&bundle.payload)?)
        .to_hex()
        .as_str()
        != bundle.checksum
    {
        return Err(Error::Integrity("native bundle checksum mismatch".into()));
    }
    let digest = blake3::hash(&bytes).to_hex().to_string();
    drop(bytes);
    let mut decoded = BTreeMap::new();
    let mut total = 0_u64;
    let mut names = crate::backup_names::Names::default();
    for file in bundle.payload.files {
        names.add(&file.path)?;
        let content = base64::engine::general_purpose::STANDARD
            .decode(&file.bytes_base64)
            .map_err(|_| Error::Integrity("invalid bundle encoding".into()))?;
        total = checked_total(total, content.len() as u64)?;
        decoded.insert(file.path, content);
    }
    names.finish()?;
    Ok(Opened {
        project_id: bundle.payload.project_id,
        digest,
        decoded_bytes: total,
        files: BackupFiles::in_memory(decoded),
    })
}

fn validate(
    opened: Opened,
    bundle_bytes: u64,
    expected_project: Option<Uuid>,
) -> Result<ValidatedBundle> {
    if expected_project.is_some_and(|id| id != opened.project_id) {
        return Err(Error::Integrity(
            "backup belongs to a different project".into(),
        ));
    }
    let files = opened.files.paths().count();
    let store = Store::from_bundle(opened.files);
    if store.project()?.id != opened.project_id {
        return Err(Error::Integrity("bundle project identity mismatch".into()));
    }
    let (saved_states, manifests, objects) = store.verify_data()?;
    let (embedded_archives, deleted_archive_records) = verify_archives(&store)?;
    if let Some(files) = &store.bundle_files {
        files.unchanged()?;
    }
    Ok(ValidatedBundle {
        digest: opened.digest,
        report: BackupCheck {
            valid: true,
            project_matches: expected_project.is_some(),
            bundle_bytes,
            decoded_bytes: opened.decoded_bytes,
            files,
            saved_states,
            manifests,
            objects,
            embedded_archives,
            deleted_archive_records,
        },
        store,
    })
}

fn verify_archives(store: &Store) -> Result<(usize, usize)> {
    use crate::retention::ArchiveDisposition;
    let catalog = store.retention()?;
    let mut embedded = BTreeSet::new();
    for path in store.data_files(&store.root.join("retention/packs"), true)? {
        let (pack, checksum) = crate::archive_pack::decode(&store.read_bytes(&path)?)?;
        let record = catalog
            .archives
            .get(&pack.plan.id)
            .ok_or_else(|| Error::Integrity("unrecorded backup archive".into()))?;
        if path
            != store
                .root
                .join(format!("retention/packs/{}.ntva", pack.plan.id))
            || checksum != record.checksum
        {
            return Err(Error::Integrity(
                "backup archive differs from its record".into(),
            ));
        }
        embedded.insert(pack.plan.id);
    }
    for (id, record) in &catalog.archives {
        if record.disposition == ArchiveDisposition::Archived && !embedded.contains(id) {
            return Err(Error::Integrity(
                "backup is missing required archive data".into(),
            ));
        }
    }
    Ok((
        embedded.len(),
        catalog
            .archives
            .values()
            .filter(|r| r.disposition == ArchiveDisposition::Deleted)
            .count(),
    ))
}

pub fn check_backup(
    from: &Path,
    file: &Path,
) -> Result<(BackupCheck, super::owner_inspection::InspectionGuard)> {
    // Syntax only before authorization; never probe a non-owner's input file.
    validate_input_path(file)?;
    let (store, guard) = super::owner_inspection::open(from)?;
    let validated = load(file, Some(store.project()?.id))?;
    guard.revalidate()?;
    Ok((validated.report, guard))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_limits_are_inclusive_and_report_the_bound_that_failed() {
        let previous = MAX_BUNDLE_BYTES - MAX_BUNDLE_FILE_BYTES;
        assert_eq!(
            checked_total(previous, MAX_BUNDLE_FILE_BYTES).unwrap(),
            MAX_BUNDLE_BYTES
        );
        assert!(matches!(
            checked_total(previous + 1, MAX_BUNDLE_FILE_BYTES),
            Err(Error::BackupTotalTooLarge(bytes)) if bytes == MAX_BUNDLE_BYTES + 1
        ));
        assert!(matches!(
            checked_total(previous, MAX_BUNDLE_FILE_BYTES + 1),
            Err(Error::BackupFileTooLarge(bytes)) if bytes == MAX_BUNDLE_FILE_BYTES + 1
        ));
    }
}
