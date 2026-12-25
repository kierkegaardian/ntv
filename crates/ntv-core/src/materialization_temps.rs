//! Only exact journal names containing an accepted content prefix, or a
//! displaced file left by an interrupted exchange that is exactly a stored
//! before/after image, may be removed. Any other displaced file is put back.
use crate::{Error, Result, model::ManifestEntry, store::Store, streaming};
use std::{io::Read, os::unix::fs::MetadataExt, path::Path};
pub(crate) fn cleanup(
    store: &Store,
    plan: &crate::model::Materialization,
    temp: &Path,
    entry: &ManifestEntry,
    displaced: Option<&ManifestEntry>,
) -> Result<()> {
    let root = &plan.root;
    let metadata = match std::fs::symlink_metadata(root.join(temp)) {
        Ok(m) => m,
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT) | Some(libc::ENOTDIR)) => {
            return Ok(());
        }
        Err(_) => return Err(Error::RecoveryPending),
    };
    let temp_name = temp.to_str().ok_or(Error::RecoveryPending)?;
    let custody = crate::temporary_custody::check(
        &crate::temporary_custody::Binding {
            store,
            plan,
            path: temp_name,
        },
        &metadata,
    );
    if custody.is_err() {
        // An interruption after exchange leaves the displaced destination here.
        // Remove it only when its bytes are provably stored; otherwise put it
        // back at its destination so the edit is visible and blocks replay.
        if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } {
            return custody;
        }
        for image in [displaced, Some(entry)].into_iter().flatten() {
            if store.verified_blob_size(&image.blob)? == image.size
                && holds(root, temp, metadata.clone(), image)?
            {
                return crate::fsutil::secure_remove_relative(root, temp);
            }
        }
        // Exchange back only if the destination is the very file this journal
        // registered for `temp`, so a stray temporary is never published.
        let destination = Path::new(&entry.path);
        let installed = match std::fs::symlink_metadata(root.join(destination)) {
            Ok(m) => {
                m.is_file()
                    && crate::temporary_custody::check(
                        &crate::temporary_custody::Binding {
                            store,
                            plan,
                            path: temp_name,
                        },
                        &m,
                    )
                    .is_ok()
                    && holds(root, destination, m, entry)?
            }
            Err(_) => false,
        };
        if installed && temp.parent() == destination.parent() {
            use std::os::unix::ffi::OsStrExt;
            let (parent, leaf) = crate::fsunix::open_parent_dir(root, destination, false)?;
            let name =
                std::ffi::CString::new(temp.file_name().ok_or(Error::RecoveryPending)?.as_bytes())
                    .map_err(|_| Error::RecoveryPending)?;
            crate::fsinstall::restore_displaced(&parent, &name, &leaf)?;
            return Err(Error::RecoveryPending);
        }
        return custody;
    }
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || (metadata.mode() & 0o077 != 0
            // A complete temporary gets its final mode just before the rename.
            && !(metadata.len() == entry.size
                && entry.mode.is_some()
                && metadata.mode() & 0o7777 == crate::modes::install_mode(entry)))
        || metadata.len() > entry.size
    {
        return Err(Error::RecoveryPending);
    }
    let mut partial = streaming::open(root, temp)?;
    let fence = streaming::Fence {
        file: partial.try_clone()?,
        root: root.into(),
        relative: temp.into(),
        before: metadata,
    };
    let (mut expected, size) = store.verified_reader(&entry.blob)?;
    if size != entry.size {
        return Err(Error::RecoveryPending);
    }
    let mut a = [0u8; 65536];
    let mut b = [0u8; 65536];
    loop {
        let n = partial.read(&mut a)?;
        if n == 0 {
            break;
        }
        expected.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] {
            return Err(Error::RecoveryPending);
        }
    }
    fence.check()?;
    crate::fsutil::secure_remove_relative(root, temp)
}
/// Whether `relative` holds exactly `image` (bytes, size, and its mode as a
/// restore installs it: `modes::mode_holds`).
pub(crate) fn holds(
    root: &Path,
    relative: &Path,
    metadata: std::fs::Metadata,
    image: &ManifestEntry,
) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    if !metadata.is_file()
        || metadata.len() != image.size
        || !crate::modes::mode_holds(metadata.permissions().mode(), image)
    {
        return Ok(false);
    }
    let mut file = streaming::open(root, relative)?;
    let fence = streaming::Fence {
        file: file.try_clone()?,
        root: root.into(),
        relative: relative.into(),
        before: metadata,
    };
    let (digest, size) = streaming::copy(&mut file, None)?;
    fence.check()?;
    Ok(digest == image.blob && size == image.size)
}
