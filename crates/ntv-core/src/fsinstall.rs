use crate::fsunix::open_parent_dir;
use crate::{Error, Result};
use std::ffi::CString;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
/// How the installed temporary may take over its destination name.
pub(crate) enum Replace<'a> {
    /// Refuse an existing destination (`EEXIST`).
    Never,
    /// Atomically exchange with the existing destination, then accept the
    /// displaced file only if `accept` approves it. A rejected file is
    /// exchanged back and the install fails with `RecoveryPending`, so bytes
    /// written between an earlier check and the replacement are never lost.
    Verified(&'a dyn Fn(&mut File, &Metadata) -> Result<bool>),
}
pub(crate) struct InstallOptions<'a> {
    pub custody: Option<crate::temporary_custody::Binding<'a>>,
    pub digest: &'a str,
    pub size: Option<u64>,
    pub fence: Option<crate::streaming::Fence>,
    pub replace: Replace<'a>,
    /// Final permission bits, set on the private temporary after its content
    /// is verified and before the fsync and rename (`modes::install_mode`).
    pub mode: u32,
}
pub(crate) fn secure_install_stream(
    root: &Path,
    relative: &Path,
    temporary: &Path,
    input: &mut dyn Read,
    options: InstallOptions<'_>,
) -> Result<()> {
    let InstallOptions {
        digest,
        size,
        fence,
        replace,
        mode,
        custody,
    } = options;
    if mode & !crate::modes::RESTORABLE != 0 || mode & 0o400 == 0 {
        return Err(Error::Integrity("refusing an unsafe file mode".into()));
    }
    #[cfg(unix)]
    {
        let (parent, leaf) = open_parent_dir(root, relative, true)?;
        if temporary.parent() != relative.parent() {
            return Err(Error::RecoveryPending);
        }
        let name = CString::new(
            temporary
                .file_name()
                .ok_or(Error::RecoveryPending)?
                .as_bytes(),
        )
        .map_err(|_| Error::RecoveryPending)?;
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        crate::fault::point("temp_created_before_custody")?;
        if let Some(binding) = &custody {
            crate::temporary_custody::register(binding, &file)?;
        }
        crate::fault::point("temp_created")?;
        let (actual, length) = crate::streaming::copy(input, Some(&mut file))?;
        if actual != digest || size.is_some_and(|expected| expected != length) {
            return Err(Error::Integrity(
                "streamed content checksum/size mismatch".into(),
            ));
        }
        if let Some(fence) = fence {
            fence.check()?;
        }
        crate::fault::point("temp_written")?;
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        crate::fault::point("temp_mode_set")?;
        file.sync_all()?;
        crate::fault::point("temp_synced")?;
        drop(file);
        let rename = |flags| unsafe {
            libc::renameat2(
                parent.as_raw_fd(),
                name.as_ptr(),
                parent.as_raw_fd(),
                leaf.as_ptr(),
                flags,
            )
        };
        match replace {
            Replace::Never => {
                if rename(libc::RENAME_NOREPLACE) < 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
            Replace::Verified(accept) => {
                if rename(libc::RENAME_EXCHANGE) < 0 {
                    let error = std::io::Error::last_os_error();
                    // A destination removed after the earlier check is itself
                    // an unexpected change; never recreate over a deletion.
                    return Err(if error.raw_os_error() == Some(libc::ENOENT) {
                        Error::RecoveryPending
                    } else {
                        error.into()
                    });
                }
                crate::fault::point("file_exchanged")?;
                // The displaced file now sits at the private temporary name,
                // out of reach of path-based writers. Inspect it there.
                match displaced_accepted(&parent, &name, accept) {
                    Ok(true) => {}
                    verdict => {
                        restore_displaced(&parent, &name, &leaf)?;
                        verdict?;
                        return Err(Error::RecoveryPending);
                    }
                }
                crate::fault::point("displaced_verified")?;
                if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) } < 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        crate::fault::point("file_renamed")?;
        parent.sync_all()?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (
            root, relative, temporary, input, digest, size, fence, replace, mode,
        );
        Err(Error::Message(
            "recoverable materialization requires Unix".into(),
        ))
    }
}
/// Verifies the displaced file through one descriptor. It is accepted only if
/// `accept` approves its bytes, its metadata did not move while it was read,
/// and the private name still refers to that same file just before removal.
#[cfg(unix)]
pub(crate) fn displaced_accepted(
    parent: &File,
    name: &std::ffi::CStr,
    accept: &dyn Fn(&mut File, &Metadata) -> Result<bool>,
) -> Result<bool> {
    use crate::streaming::stamp;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Ok(false);
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let metadata = file.metadata()?;
    if !metadata.is_file() || !accept(&mut file, &metadata)? {
        return Ok(false);
    }
    let named = named_metadata(parent, name)?;
    Ok(stamp(&file.metadata()?) == stamp(&metadata) && stamp(&named) == stamp(&metadata))
}

#[cfg(unix)]
fn named_metadata(parent: &File, name: &std::ffi::CStr) -> Result<Metadata> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { File::from_raw_fd(fd) }.metadata()?)
}

/// Puts a displaced file back at its destination name: exchange with the
/// installed file, or plain no-replace rename if the destination vanished.
/// The installed temporary stays under custody for journal replay.
#[cfg(unix)]
pub(crate) fn restore_displaced(
    parent: &File,
    name: &std::ffi::CStr,
    leaf: &std::ffi::CStr,
) -> Result<()> {
    let rename = |flags| unsafe {
        libc::renameat2(
            parent.as_raw_fd(),
            name.as_ptr(),
            parent.as_raw_fd(),
            leaf.as_ptr(),
            flags,
        )
    };
    if rename(libc::RENAME_EXCHANGE) < 0
        && (std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT)
            || rename(libc::RENAME_NOREPLACE) < 0)
    {
        return Err(Error::RecoveryPending);
    }
    parent.sync_all()?;
    Ok(())
}
