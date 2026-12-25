//! Capture exactly the approved regular files with limits applied before allocation.
use super::adopt_preview::{AdoptionEntry, PREVIEW_FILE_LIMIT, PREVIEW_TOTAL_LIMIT};
use crate::{
    Error, Result,
    model::{Manifest, ManifestEntry},
    scan::ScanResult,
    setup_paths::SafeDir,
};
use std::{collections::BTreeMap, fs, io::Read, os::unix::fs::MetadataExt, path::Path};

fn stamp(m: &fs::Metadata) -> (u64, u64, u64, u32, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mode(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

pub(super) fn capture(root: &SafeDir, approved: &[AdoptionEntry]) -> Result<ScanResult> {
    let mut entries = Vec::new();
    let mut blobs = BTreeMap::new();
    let mut total = 0u64;
    for entry in approved.iter().filter(|e| e.disposition == "capture") {
        if crate::path::normalize_relative(Path::new(&entry.path), false)? != entry.path {
            return Err(Error::UnsafePath("invalid approved capture path".into()));
        }
        let size = entry.bytes.ok_or(Error::StaleView)?;
        total = total.checked_add(size).ok_or(Error::StaleView)?;
        if size > PREVIEW_FILE_LIMIT || total > PREVIEW_TOTAL_LIMIT || entries.len() >= 100_000 {
            return Err(Error::Message("adoption capture limit exceeded".into()));
        }
        let relative = Path::new(&entry.path);
        let parent = SafeDir::open(
            &root.path.join(relative.parent().ok_or(Error::StaleView)?),
            false,
        )?;
        let name = relative
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::StaleView)?;
        let mut file = parent.open_file(name, false, false)?;
        let before = file.metadata()?;
        if before.len() != size || Some(before.mode() & 0o111 != 0) != entry.executable {
            return Err(Error::StaleView);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.by_ref().take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size
            || stamp(&before) != stamp(&file.metadata()?)
            || stamp(&before) != stamp(&fs::symlink_metadata(parent.anchored().join(name))?)
        {
            return Err(Error::StaleView);
        }
        let digest = blake3::hash(&bytes).to_hex().to_string();
        if Some(&digest) != entry.blake3.as_ref() {
            return Err(Error::StaleView);
        }
        entries.push(ManifestEntry {
            path: entry.path.clone(),
            blob: digest.clone(),
            size,
            executable: entry.executable,
            // The approved plan binds the executable flag, not the full mode:
            // permissions are recorded from the first save after adoption.
            mode: None,
        });
        blobs
            .entry(digest)
            .or_insert(crate::captured_blob::CapturedBlob::Inline(bytes));
        parent.revalidate()?;
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    crate::path::validate_portable_collisions(entries.iter().map(|e| e.path.as_str()))?;
    root.revalidate()?;
    Ok(ScanResult {
        manifest: Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries,
        },
        blobs,
    })
}
