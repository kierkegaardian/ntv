//! Removing the empty folders that stand where a plan puts a file, through
//! no-follow descriptors anchored at the project root (review round 6): a
//! folder swapped for a link is never followed, so nothing outside the
//! project is touched. Any non-folder entry inside stops the change.
use std::ffi::{CStr, CString};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::Path;

use crate::{Error, Result};

fn kind(parent: &File, name: &CStr) -> Result<Option<libc::mode_t>> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        let error = std::io::Error::last_os_error();
        return match error.kind() {
            std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(error.into()),
        };
    }
    Ok(Some(st.st_mode & libc::S_IFMT))
}

/// Prunes `path` if it is a real folder holding only empty folders.
pub(crate) fn prune_folder(root: &Path, path: &str) -> Result<()> {
    let (parent, leaf) = match crate::fsunix::open_parent_dir(root, Path::new(path), false) {
        Ok(found) => found,
        // No parent folder yet (a new tree): nothing stands there.
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    crate::fault::point("before_prune")?;
    if kind(&parent, &leaf)? == Some(libc::S_IFDIR) {
        prune_at(&parent, &leaf)?;
    }
    Ok(())
}

fn names(folder: &File) -> Result<Vec<CString>> {
    let copy = unsafe { libc::dup(folder.as_raw_fd()) };
    if copy < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let stream = unsafe { libc::fdopendir(copy) };
    if stream.is_null() {
        unsafe { libc::close(copy) };
        return Err(std::io::Error::last_os_error().into());
    }
    let mut found = Vec::new();
    loop {
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if name.to_bytes() != b"." && name.to_bytes() != b".." {
            found.push(name.to_owned());
        }
    }
    unsafe { libc::closedir(stream) };
    Ok(found)
}

fn prune_at(parent: &File, name: &CStr) -> Result<()> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(Error::RecoveryPending);
    }
    let folder = unsafe { File::from_raw_fd(fd) };
    for child in names(&folder)? {
        if kind(&folder, &child)? != Some(libc::S_IFDIR) {
            return Err(Error::IgnoredCollision);
        }
        prune_at(&folder, &child)?;
    }
    if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    parent.sync_all()?;
    Ok(())
}
