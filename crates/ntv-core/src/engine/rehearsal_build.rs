use super::*;
use crate::setup_paths::SafeDir;
use std::os::fd::AsRawFd;

pub(super) fn check_destination(
    store: &Store,
    owner_root: &Path,
    destination: &Path,
) -> Result<()> {
    // Output trees never receive the digest sidecar.
    crate::hash_cache::protect(destination);
    if destination.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| s.starts_with(".ntv-rehearsal-"))
    }) {
        return Err(Error::UnsafePath(
            "rehearsal evidence directories are reserved".into(),
        ));
    }
    let data = crate::setup_paths::absolute(&data_root()?)?;
    let mut forbidden = vec![store.root.clone(), owner_root.to_path_buf(), data];
    forbidden.extend(read_registry()?.projects.into_values());
    for path in store.json_files(&store.root.join("views"))? {
        let view: ViewRecord = serde_json::from_slice(&store.read_bytes(path)?)?;
        forbidden.push(view.root);
    }
    if forbidden
        .iter()
        .any(|p| destination.starts_with(p) || p.starts_with(destination))
        || destination
            .ancestors()
            .skip(1)
            .any(|p| fs::symlink_metadata(p.join(".ntv")).is_ok())
    {
        return Err(Error::StoreInsideView);
    }
    Ok(())
}

pub(super) fn build(
    bundle: &bundle_validation::ValidatedBundle,
    folder: &SafeDir,
    destination: &Path,
    request_id: Uuid,
    actor: &str,
    time: &str,
) -> Result<super::rehearsal::RehearsalReport> {
    let store = Store::new(folder.path.join("store"));
    store.create_layout()?;
    let files = bundle.store.bundle_files.as_ref();
    let files = files.ok_or(Error::Unavailable)?;
    // The history, and the current files once more.
    let current = bundle.store.snapshot_manifest(bundle.store.state()?.head)?;
    let current: u64 = current.entries.iter().map(|e| e.size).sum();
    crate::backup_output::require_space(&folder.path, files.space().saturating_add(current))?;
    files.extract(&store.root)?;
    crate::fault::point("rehearsal_extracted")?;
    store.verify_permissions()?;
    store.verify_data()?;
    store.reset_restored_authorization()?;
    let (saved_states, _, _) = store.verify_data()?;
    crate::fault::point("rehearsal_verified")?;
    let head = store.snapshot(store.state()?.head)?;
    let manifest = store.manifest(&head.manifest)?;
    let source = folder.path.join("files");
    materialize_new(&store, &manifest, &source, true)?;
    // The proof copy is private (0600/0700), so modes are not compared.
    let scanned = crate::scan::for_format(crate::scan::scan_tree_readonly(&source, &[])?, 4);
    let mut expected = manifest.clone();
    for entry in &mut expected.entries {
        entry.executable = Some(entry.executable.unwrap_or(false));
        entry.mode = None;
    }
    if entry_map(&expected) != entry_map(&scanned.manifest) {
        return Err(Error::Integrity("rehearsal materialization differs".into()));
    }
    crate::fault::point("rehearsal_materialized")?;
    let report = super::rehearsal::RehearsalReport { rehearsal_version: 1, request_id, actor: actor.into(), time: time.into(), destination: destination.into(), saved_state: head.sequence,
        files: manifest.entries.len(), bytes: manifest.entries.iter().map(|e| e.size).sum(), verified_saved_states: saved_states,
        embedded_archives: bundle.report.embedded_archives, deleted_archive_records: bundle.report.deleted_archive_records,
        limits: "Verified a detached native store and exact current saved file bytes/executable flags. Earlier agent access is inactive. Registry and live project unchanged. Embedded archives remain available in the detached store; previously deleted archive content and unsaved files are outside recovery. This is local trusted-host proof, not off-device access or human recovery acceptance.".into() };
    folder.write_new("receipt.json", &serde_json::to_vec_pretty(&report)?, false)?;
    let text = format!(
        "# NTV recovery rehearsal\n\nVerified saved progress {}: {} files, {} bytes.\n\nRequest: {}\n\nRestored native store: `store/`\nSaved files: `files/`\n\n{}\n",
        report.saved_state, report.files, report.bytes, request_id, report.limits
    );
    folder.write_new("REPORT.md", text.as_bytes(), false)?;
    folder.sync()?;
    Ok(report)
}

pub(super) fn publish(from: &SafeDir, source: &str, to: &SafeDir, destination: &str) -> Result<()> {
    use std::ffi::CString;
    let source = CString::new(source).map_err(|_| Error::Unavailable)?;
    let destination = CString::new(destination).map_err(|_| Error::Unavailable)?;
    let from_file = fs::File::open(from.anchored())?;
    let to_file = fs::File::open(to.anchored())?;
    let rc = unsafe {
        libc::renameat2(
            from_file.as_raw_fd(),
            source.as_ptr(),
            to_file.as_raw_fd(),
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc < 0 {
        return Err(Error::RecoveryPending);
    }
    from.sync()?;
    to.sync()
}

/// Replays must re-establish restrictive permissions, which the byte digest omits.
pub(super) fn verify_output(root: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    SafeDir::open(root, false)?.require_owned()?;
    for entry in WalkDir::new(root).follow_links(false) {
        let entry =
            entry.map_err(|_| Error::Integrity("cannot inspect rehearsal permissions".into()))?;
        let m = fs::symlink_metadata(entry.path())?;
        let private = if m.is_dir() {
            m.mode() & 0o777 == 0o700
        } else if m.is_file() {
            m.nlink() == 1 && matches!(m.mode() & 0o777, 0o600 | 0o700)
        } else {
            false
        };
        if !private || m.uid() != unsafe { libc::geteuid() } {
            return Err(Error::Integrity("rehearsal evidence permissions changed; preserve it and use a fresh destination and request".into()));
        }
    }
    Store::new(root.join("store")).verify_permissions()
}
