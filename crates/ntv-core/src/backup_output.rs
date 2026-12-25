//! Native bundle publication must never replace an existing directory entry.
use crate::{Error, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

pub(crate) fn require_absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(Error::DestinationNotEmpty(path.to_path_buf())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Refuses before writing when `folder` has less than `needed` bytes free.
pub(crate) fn require_space(folder: &Path, needed: u64) -> Result<()> {
    let folder = File::open(folder)?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatvfs(folder.as_raw_fd(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let free = stat.f_bavail.saturating_mul(stat.f_frsize);
    // Some network file systems do not say how large they are.
    if stat.f_blocks != 0 && free < needed {
        return Err(Error::DiskFull(needed, free));
    }
    Ok(())
}

pub(crate) fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    create_with(path, bytes.len() as u64, |out| Ok(out.write_all(bytes)?))
}

/// Writes a new private file of about `size` bytes with `write` and makes it
/// appear at `path` only when it is complete and on disk.
pub(crate) fn create_with(
    path: &Path,
    size: u64,
    write: impl FnOnce(&mut BufWriter<&File>) -> Result<()>,
) -> Result<()> {
    require_absent(path)?;
    let parent = path.parent().ok_or(Error::Unavailable)?;
    crate::fsutil::ensure_dir(parent, 0o700)?;
    require_space(parent, size)?;
    let (file, named) = unpublished(parent)?;
    let result = (|| {
        let mut out = BufWriter::with_capacity(256 * 1024, &file);
        write(&mut out)?;
        out.flush()?;
        drop(out);
        file.sync_all()?;
        crate::fault::point("backup_output_ready")?;
        // Atomic create-if-absent, including across different store locks.
        publish(&file, named.as_deref(), path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::DestinationNotEmpty(path.to_path_buf())
            } else {
                Error::Io(error)
            }
        })
    })();
    if let Some(named) = &named {
        // Only our private unpublished temporary; never the destination.
        let removed = fs::remove_file(named);
        if result.is_ok() {
            removed?;
        }
    }
    result?;
    crate::fsutil::sync_dir(parent)
}

/// A new file in `parent` without a name, so that nothing is left behind if
/// NTV is stopped; with a name where the file system needs one.
fn unpublished(parent: &Path) -> Result<(File, Option<PathBuf>)> {
    let mut options = OpenOptions::new();
    options.write(true).mode(0o600);
    match options.clone().custom_flags(libc::O_TMPFILE).open(parent) {
        Ok(file) => return Ok((file, None)),
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL)
            ) => {}
        Err(e) => return Err(e.into()),
    }
    let path = parent.join(format!(".ntv-backup-{}", uuid::Uuid::new_v4()));
    Ok((options.create_new(true).open(&path)?, Some(path)))
}

fn publish(file: &File, named: Option<&Path>, path: &Path) -> std::io::Result<()> {
    if let Some(named) = named {
        return fs::hard_link(named, path);
    }
    let from = std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let to = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let (at, follow) = (libc::AT_FDCWD, libc::AT_SYMLINK_FOLLOW);
    match unsafe { libc::linkat(at, from.as_ptr(), at, to.as_ptr(), follow) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}
