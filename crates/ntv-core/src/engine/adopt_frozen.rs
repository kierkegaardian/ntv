//! Bounded validation of the initial capture, including interrupted setup.
use super::*;
use crate::setup_paths::SafeDir;
use std::{io::Read, os::unix::fs::MetadataExt};

pub(super) const METADATA_LIMIT: u64 = 32 * 1024 * 1024;
pub(super) type InitialFiles = BTreeMap<String, (u64, String)>;

fn stamp(m: &fs::Metadata) -> (u64, u64, u64, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

pub(super) fn read(root: &SafeDir, relative: &str, limit: u64) -> Result<Vec<u8>> {
    let (parent, name) = parent(root, relative)?;
    let mut file = parent.open_file(&name, false, false)?;
    let before = file.metadata()?;
    if before.len() > limit {
        return Err(Error::Integrity("adoption metadata exceeds limit".into()));
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    file.by_ref()
        .take(before.len() + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != before.len()
        || stamp(&before) != stamp(&file.metadata()?)
        || stamp(&before) != stamp(&fs::symlink_metadata(parent.anchored().join(name))?)
    {
        return Err(Error::StaleView);
    }
    parent.revalidate()?;
    root.revalidate()?;
    Ok(bytes)
}

fn parent(root: &SafeDir, relative: &str) -> Result<(SafeDir, String)> {
    if relative != ".ntv" && normalize_relative(Path::new(relative), false)? != relative {
        return Err(Error::RequestMismatch);
    }
    let path = Path::new(relative);
    let parent = SafeDir::open(
        &root.path.join(path.parent().ok_or(Error::RequestMismatch)?),
        false,
    )?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::RequestMismatch)?;
    Ok((parent, name.into()))
}

pub(super) fn initial_files(root: &SafeDir, snapshot: Uuid, view: Uuid) -> Result<InitialFiles> {
    [
        "project.json".into(),
        "state.json".into(),
        "policies/current.json".into(),
        "operations/00000000000000000001.json".into(),
        format!("snapshots/{snapshot}.json"),
        format!("views/{view}.json"),
    ]
    .into_iter()
    .map(|path: String| {
        let bytes = read(root, &path, METADATA_LIMIT)?;
        Ok((
            path,
            (
                bytes.len() as u64,
                blake3::hash(&bytes).to_hex().to_string(),
            ),
        ))
    })
    .collect()
}

pub(super) fn validate(record: &bootstrap::Bootstrap, root: &SafeDir) -> Result<()> {
    let proof = record.adoption.as_ref().ok_or(Error::RequestMismatch)?;
    let pending_unbound = !super::adopt_preview::has_locator(&record.root)?;
    // A bound owner may have legitimately advanced after a lost setup response.
    // Before locator publication every initial metadata file must remain exact.
    for (path, (length, digest)) in &proof.initial_files {
        if !pending_unbound
            && (path == "state.json" || path.starts_with("views/") || path.starts_with("policies/"))
        {
            continue;
        }
        let bytes = read(root, path, (*length).min(METADATA_LIMIT))?;
        if bytes.len() as u64 != *length || blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity(
                "adoption starting metadata changed".into(),
            ));
        }
    }
    let project: Project = serde_json::from_slice(&read(root, "project.json", METADATA_LIMIT)?)?;
    super::adopt_current::validate(root, record, &project)?;
    if project.id != record.locator.project_id
        || !crate::model::writable_format(project.format)
        || record.locator.format != FORMAT_VERSION
        || record.locator.store_path.as_ref() != Some(&record.store)
    {
        return Err(Error::InvalidLocator);
    }
    let snapshot: Snapshot = serde_json::from_slice(&read(
        root,
        &format!("snapshots/{}.json", proof.snapshot_id),
        METADATA_LIMIT,
    )?)?;
    if snapshot.id != proof.snapshot_id
        || snapshot.format != FORMAT_VERSION
        || snapshot.manifest != proof.manifest_digest
        || snapshot.sequence != 1
        || snapshot.parent.is_some()
        || snapshot.actor != project.owner
    {
        return Err(Error::Integrity("adoption starting state changed".into()));
    }
    let store = Store::new(root.path.clone());
    store.object_relative_path(&proof.manifest_digest)?;
    let bytes = read(
        root,
        &format!("manifests/{}.json", proof.manifest_digest),
        METADATA_LIMIT,
    )?;
    if blake3::hash(&bytes).to_hex().as_str() != proof.manifest_digest {
        return Err(Error::Integrity(
            "adoption manifest checksum mismatch".into(),
        ));
    }
    let manifest = crate::trees::manifest_from_bytes(&bytes, project.format, &|path| {
        read(root, path, METADATA_LIMIT)
    })?;
    let mut total = 0u64;
    if manifest.entries.len() > 100_000 {
        return Err(Error::Integrity("adoption entry limit exceeded".into()));
    }
    for entry in manifest.entries {
        total = total.checked_add(entry.size).ok_or(Error::StaleView)?;
        if entry.size > super::adopt_preview::PREVIEW_FILE_LIMIT
            || total > super::adopt_preview::PREVIEW_TOTAL_LIMIT
        {
            return Err(Error::Integrity("adoption content limit exceeded".into()));
        }
        let (parent, name) = parent(root, &store.object_relative_path(&entry.blob)?)?;
        let mut file = parent.open_file(&name, false, false)?;
        let before = file.metadata()?;
        if before.len() != entry.size {
            return Err(Error::Integrity("adoption content length changed".into()));
        }
        let mut hash = blake3::Hasher::new();
        let mut count = 0u64;
        let mut buffer = [0u8; 65536];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > entry.size {
                return Err(Error::StaleView);
            }
            hash.update(&buffer[..n]);
        }
        if count != entry.size
            || hash.finalize().to_hex().as_str() != entry.blob
            || stamp(&before) != stamp(&file.metadata()?)
            || stamp(&before) != stamp(&fs::symlink_metadata(parent.anchored().join(name))?)
        {
            return Err(Error::Integrity("adoption content changed".into()));
        }
        parent.revalidate()?;
    }
    root.revalidate()
}
