use crate::{Error, Result};
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
#[cfg(unix)]
fn path_components(relative: &Path) -> Result<Vec<CString>> {
    let mut values = Vec::new();
    for component in relative.components() {
        let std::path::Component::Normal(value) = component else {
            return Err(Error::UnsafePath(relative.display().to_string()));
        };
        values.push(
            CString::new(value.as_bytes())
                .map_err(|_| Error::UnsafePath(relative.display().to_string()))?,
        );
    }
    if values.is_empty() {
        return Err(Error::UnsafePath(relative.display().to_string()));
    }
    Ok(values)
}

#[cfg(unix)]
fn open_root_dir(root: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    Ok(options.open(root)?)
}

#[cfg(unix)]
fn open_child_dir(parent: &File, component: &CString, create: bool) -> Result<File> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let mut descriptor = unsafe { libc::openat(parent.as_raw_fd(), component.as_ptr(), flags) };
    let mut created = false;
    if descriptor < 0
        && create
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT)
    {
        let mkdir_result = unsafe { libc::mkdirat(parent.as_raw_fd(), component.as_ptr(), 0o700) };
        if mkdir_result < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST)
        {
            return Err(std::io::Error::last_os_error().into());
        }
        created = mkdir_result == 0;
        if created {
            crate::fault::point("directory_created")?;
        }
        descriptor = unsafe { libc::openat(parent.as_raw_fd(), component.as_ptr(), flags) };
    }
    if descriptor < 0
        && create
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::EACCES)
    {
        // Under umask 0777 a new (or interrupted) directory has no owner access
        // and cannot even be opened; repair it if it is an owned, empty remnant.
        let name = std::ffi::OsStr::from_bytes(component.as_bytes());
        if crate::fsutil::repair_empty_remnant_at(parent, name)? {
            descriptor = unsafe { libc::openat(parent.as_raw_fd(), component.as_ptr(), flags) };
        } else {
            return Err(std::io::Error::from_raw_os_error(libc::EACCES).into());
        }
    }
    if descriptor < 0 {
        let error = std::io::Error::last_os_error();
        return Err(
            if matches!(error.raw_os_error(), Some(code) if code == libc::ELOOP || code == libc::ENOTDIR)
            {
                Error::Symlink(component.to_string_lossy().into_owned())
            } else {
                error.into()
            },
        );
    }
    let directory = unsafe { File::from_raw_fd(descriptor) };
    if created {
        // mkdirat is also subject to umask; restore owner search permission
        // using the opened directory descriptor, without following symlinks.
        if unsafe { libc::fchmod(directory.as_raw_fd(), 0o700) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    // Make a new entry durable before anything is written inside it. A
    // directory that is still empty may come from an attempt interrupted
    // before this point (even before its chmod), so it is repaired and synced.
    if created || (create && crate::fsutil::is_empty_dir(&directory)?) {
        if !created {
            crate::fsutil::repair_owner_access(&directory)?;
        }
        directory.sync_all()?;
        parent.sync_all()?;
        crate::fault::point("directory_synced")?;
    }
    Ok(directory)
}

#[cfg(unix)]
pub(super) fn open_parent_dir(
    root: &Path,
    relative: &Path,
    create: bool,
) -> Result<(File, CString)> {
    let mut components = path_components(relative)?;
    let leaf = components
        .pop()
        .expect("path_components rejects empty paths");
    let mut directory = open_root_dir(root)?;
    for component in components {
        directory = open_child_dir(&directory, &component, create)?;
    }
    Ok((directory, leaf))
}

#[cfg(unix)]
pub(super) fn read_regular_no_follow_unix(root: &Path, relative: &Path) -> Result<Vec<u8>> {
    let (parent, leaf) = open_parent_dir(root, relative, false)?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    let descriptor = unsafe { libc::openat(parent.as_raw_fd(), leaf.as_ptr(), flags) };
    if descriptor < 0 {
        let error = std::io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(libc::ELOOP) {
            Error::Symlink(relative.display().to_string())
        } else {
            error.into()
        });
    }
    let mut file = unsafe { File::from_raw_fd(descriptor) };
    if !file.metadata()?.is_file() {
        return Err(Error::NonRegular(relative.display().to_string()));
    }
    let before = file.metadata()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    use std::os::unix::fs::MetadataExt;
    if (
        before.len(),
        before.mtime(),
        before.mtime_nsec(),
        before.ctime(),
        before.ctime_nsec(),
        before.mode(),
    ) != (
        after.len(),
        after.mtime(),
        after.mtime_nsec(),
        after.ctime(),
        after.ctime_nsec(),
        after.mode(),
    ) {
        return Err(Error::StaleView);
    }
    let at_path = fs::symlink_metadata(root.join(relative))?;
    if at_path.ino() != after.ino()
        || at_path.dev() != after.dev()
        || at_path.file_type().is_symlink()
    {
        return Err(Error::StaleView);
    }
    Ok(bytes)
}
