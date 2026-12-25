//! Verified removal (review round 4). A file a plan deletes is first renamed,
//! without replacing anything, to this journal's private temporary name in
//! the same folder; it is checked there through one descriptor and unlinked
//! only if it is still the expected image. A file replaced after NTV's last
//! check is renamed back (never over a new file) and the plan stops as
//! pending recovery, so the replacement is never lost.
use std::ffi::CString;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::model::{ManifestEntry, Materialization};
use crate::store::Store;
use crate::{Error, Result};

fn name_of(temp: &str) -> Result<CString> {
    CString::new(
        Path::new(temp)
            .file_name()
            .ok_or(Error::RecoveryPending)?
            .as_bytes(),
    )
    .map_err(|_| Error::RecoveryPending)
}

fn rename(parent: &std::fs::File, from: &CString, to: &CString) -> std::io::Result<()> {
    let done = unsafe {
        libc::renameat2(
            parent.as_raw_fd(),
            from.as_ptr(),
            parent.as_raw_fd(),
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Removes `path` if it still holds `before` with the exact mode `fence`
/// that `recheck` saw (any permission change since is a divergence).
pub(crate) fn remove(
    plan: &Materialization,
    path: &str,
    before: Option<&ManifestEntry>,
    fence: Option<u32>,
    temp: &str,
) -> Result<()> {
    let (parent, leaf) = crate::fsunix::open_parent_dir(&plan.root, Path::new(path), false)?;
    if Path::new(temp).parent() != Path::new(path).parent() {
        return Err(Error::RecoveryPending);
    }
    let name = name_of(temp)?;
    crate::fault::point("removal_checked")?;
    match rename(&parent, &leaf, &name) {
        Ok(()) => {}
        // Gone already: the deletion the plan wanted.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(Error::RecoveryPending),
    }
    parent.sync_all()?;
    crate::fault::point("removal_quarantined")?;
    let accept = |file: &mut std::fs::File, metadata: &std::fs::Metadata| -> Result<bool> {
        let (blob, size) = crate::streaming::copy(file, None)?;
        let actual = ManifestEntry {
            path: path.into(),
            blob,
            size,
            executable: Some(crate::modes::captured(metadata) & 0o111 != 0),
            mode: Some(crate::modes::captured(metadata)),
        };
        Ok(actual.mode == fence && before.is_some_and(|b| crate::modes::holds(&actual, b)))
    };
    if crate::fsinstall::displaced_accepted(&parent, &name, &accept)? {
        if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        parent.sync_all()?;
        return Ok(());
    }
    // Someone's file: put it back unless a new one took the name meanwhile
    // (then both stay: theirs at the name, the other at the temporary).
    let _ = rename(&parent, &name, &leaf);
    parent.sync_all()?;
    Err(Error::RecoveryPending)
}

/// Replay: a file left at a deletion's temporary name by an interrupted
/// `remove` is unlinked only if it holds `before` and those bytes are
/// stored; otherwise it goes back to its name if that is free.
pub(crate) fn settle(
    store: &Store,
    plan: &Materialization,
    path: &str,
    before: Option<&ManifestEntry>,
    temp: &str,
) -> Result<()> {
    let metadata = match std::fs::symlink_metadata(plan.root.join(temp)) {
        Ok(m) => m,
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT) | Some(libc::ENOTDIR)) => {
            return Ok(());
        }
        Err(_) => return Err(Error::RecoveryPending),
    };
    if let Some(image) = before
        && metadata.is_file()
        && store.verified_blob_size(&image.blob)? == image.size
        && crate::materialization_temps::holds(&plan.root, Path::new(temp), metadata, image)?
    {
        return crate::fsutil::secure_remove_relative(&plan.root, Path::new(temp));
    }
    let (parent, leaf) = crate::fsunix::open_parent_dir(&plan.root, Path::new(path), false)?;
    rename(&parent, &name_of(temp)?, &leaf).map_err(|_| Error::RecoveryPending)?;
    parent.sync_all()?;
    Err(Error::RecoveryPending)
}
