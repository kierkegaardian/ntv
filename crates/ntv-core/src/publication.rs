use crate::model::Publication;
use crate::{Error, Result};
use std::{fs, path::Path};

pub(crate) fn fingerprint(path: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    if path.is_file() {
        let name = path.file_name().ok_or(Error::Unavailable)?;
        add_file(
            &mut hasher,
            path.parent().ok_or(Error::Unavailable)?,
            Path::new(name),
            false,
        )?;
    } else {
        for entry in walkdir::WalkDir::new(path)
            .follow_links(false)
            .sort_by_file_name()
        {
            let entry = entry.map_err(|_| Error::RecoveryPending)?;
            if entry.file_type().is_symlink() {
                return Err(Error::RecoveryPending);
            }
            let relative = entry
                .path()
                .strip_prefix(path)
                .map_err(|_| Error::RecoveryPending)?;
            hasher.update(relative.to_str().ok_or(Error::RecoveryPending)?.as_bytes());
            hasher.update(if entry.file_type().is_dir() {
                b"dir"
            } else {
                b"file"
            });
            if entry.file_type().is_file() {
                hasher.update(&[u8::from(crate::fsutil::is_executable(entry.path())?)]);
                add_file(&mut hasher, path, relative, true)?;
            } else if !entry.file_type().is_dir() {
                return Err(Error::RecoveryPending);
            }
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Adds a file's content (after its length, if asked) without holding it all.
fn add_file(hasher: &mut blake3::Hasher, root: &Path, relative: &Path, length: bool) -> Result<()> {
    let file = crate::streaming::open(root, relative)?;
    let before = file.metadata()?;
    if length {
        hasher.update(&before.len().to_le_bytes());
    }
    let mut read = std::io::Read::take(&file, before.len());
    let copied = std::io::copy(&mut read, hasher)?;
    if copied != before.len()
        || crate::streaming::stamp(&file.metadata()?) != crate::streaming::stamp(&before)
    {
        return Err(Error::StaleView);
    }
    Ok(())
}

pub(crate) fn apply(plan: &Publication) -> Result<()> {
    if plan.destination.exists() {
        if !plan.staging.exists() && fingerprint(&plan.destination)? == plan.digest {
            return Ok(());
        }
        if plan.destination.is_dir() && fs::read_dir(&plan.destination)?.next().is_none() {
            fs::remove_dir(&plan.destination)?;
        } else {
            return Err(Error::RecoveryPending);
        }
    }
    if !plan.staging.exists() || fingerprint(&plan.staging)? != plan.digest {
        return Err(Error::RecoveryPending);
    }
    crate::fault::point("output_ready")?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let from = std::ffi::CString::new(plan.staging.as_os_str().as_bytes())
            .map_err(|_| Error::RecoveryPending)?;
        let to = std::ffi::CString::new(plan.destination.as_os_str().as_bytes())
            .map_err(|_| Error::RecoveryPending)?;
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } < 0
        {
            return Err(Error::RecoveryPending);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        return Err(Error::Message(
            "recoverable output publication currently requires Linux".into(),
        ));
    }
    crate::fault::point("output_published")?;
    crate::fsutil::sync_dir(plan.destination.parent().ok_or(Error::RecoveryPending)?)?;
    Ok(())
}
