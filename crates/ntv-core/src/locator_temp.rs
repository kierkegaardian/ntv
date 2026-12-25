//! `.ntv` locator writes whose interrupted temporaries can be cleaned up.
//!
//! A locator is written to a temporary in the view root and renamed over
//! `.ntv`. A kill before the rename leaves the temporary behind, and scans
//! refuse reserved names, so `status` and `save` used to fail `UNSAFE_PATH`
//! (review finding #5). The temporary name is derived from the journal (or the
//! start record) that writes it, so replay knows exactly which name it owns.
//! Only that name is ever removed, and only when it can be nothing but an
//! interrupted write of these bytes.
use crate::{Error, Result, streaming::stamp};
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;

/// Largest locator considered; real locators are a few hundred bytes.
const LIMIT: u64 = 64 * 1024;

/// The temporary owned by the operation identified by `tag`.
pub(crate) fn temporary_name(tag: &str) -> String {
    format!(".ntv-tmp-locator-{tag}")
}

/// Writes `bytes` as `.ntv` in `dir` through `temporary`, first removing an
/// interrupted earlier attempt. A failure after the temporary exists leaves it
/// for the next replay, which removes it the same way.
pub(crate) fn write(dir: &File, temporary: &str, bytes: &[u8]) -> Result<()> {
    remove_interrupted(dir, temporary, bytes)?;
    let name = c_name(temporary)?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.set_permissions(
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600),
    )?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    crate::fault::point("locator_temp_written")?;
    let target = c_name(".ntv")?;
    if unsafe {
        libc::renameat(
            dir.as_raw_fd(),
            name.as_ptr(),
            dir.as_raw_fd(),
            target.as_ptr(),
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    dir.sync_all()?;
    Ok(())
}

/// Removes `temporary` from `dir` if it is an owner regular file with one
/// link holding a prefix (possibly empty) of `bytes`. Absent: nothing to do.
/// Anything else at that name is preserved and fails `RecoveryPending`. The
/// file is first renamed to its fixed quarantine name and removed only if the
/// quarantined inode is the one verified, so a file swapped in meanwhile is
/// put back rather than deleted. A quarantine left by an interrupted earlier
/// cleanup is verified and removed the same way.
pub(crate) fn remove_interrupted(dir: &File, temporary: &str, bytes: &[u8]) -> Result<bool> {
    remove_checked(dir, temporary, bytes, &mut |_| {})
}

/// Test hook points around the quarantine rename.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    BeforeQuarantine,
    AfterQuarantine,
}

fn remove_checked(
    dir: &File,
    temporary: &str,
    bytes: &[u8],
    hook: &mut dyn FnMut(Stage),
) -> Result<bool> {
    let name = c_name(temporary)?;
    let quarantine = c_name(&format!("{temporary}-q"))?;
    let mut removed = false;
    if let Some((mut file, seen, held)) = candidate(dir, &quarantine, bytes)? {
        if !quarantined(dir, &quarantine, &mut file, &seen, &held)? {
            return Err(Error::RecoveryPending);
        }
        unlink(dir, &quarantine)?;
        removed = true;
    }
    let Some((mut file, seen, held)) = candidate(dir, &name, bytes)? else {
        return Ok(removed);
    };
    hook(Stage::BeforeQuarantine);
    let rename = |from: &CString, to: &CString| unsafe {
        libc::renameat2(
            dir.as_raw_fd(),
            from.as_ptr(),
            dir.as_raw_fd(),
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rename(&name, &quarantine) < 0 {
        return Err(Error::RecoveryPending);
    }
    crate::fault::point("locator_quarantined")?;
    hook(Stage::AfterQuarantine);
    // Re-verify through the descriptor: still the same single-link inode with
    // the same bytes, and the quarantine name refers to it unchanged since.
    if !quarantined(dir, &quarantine, &mut file, &seen, &held)? {
        // Not the file that was verified: put whatever is there back.
        if rename(&quarantine, &name) < 0 {
            crate::fsutil::warn(format_args!(
                "NTV kept an unexpected locator temporary under its quarantine name"
            ));
        }
        dir.sync_all()?;
        return Err(Error::RecoveryPending);
    }
    unlink(dir, &quarantine)?;
    Ok(true)
}

/// Opens `name` if present and checks it can only be an interrupted write of
/// `bytes`; anything else at that name fails `RecoveryPending`.
fn candidate(
    dir: &File,
    name: &CString,
    bytes: &[u8],
) -> Result<Option<(File, std::fs::Metadata, Vec<u8>)>> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let error = std::io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENOENT) => Ok(None),
            _ => Err(Error::RecoveryPending),
        };
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let seen = file.metadata()?;
    if !seen.is_file()
        || seen.nlink() != 1
        || seen.uid() != unsafe { libc::geteuid() }
        || seen.len() > LIMIT.min(bytes.len() as u64)
    {
        return Err(Error::RecoveryPending);
    }
    let mut held = Vec::new();
    (&mut file).take(LIMIT + 1).read_to_end(&mut held)?;
    if stamp(&file.metadata()?) != stamp(&seen) || !bytes.starts_with(&held) {
        return Err(Error::RecoveryPending);
    }
    Ok(Some((file, seen, held)))
}

fn unlink(dir: &File, name: &CString) -> Result<()> {
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    dir.sync_all()?;
    Ok(())
}

fn quarantined(
    dir: &File,
    quarantine: &CString,
    file: &mut File,
    seen: &std::fs::Metadata,
    held: &[u8],
) -> Result<bool> {
    use std::io::{Seek, SeekFrom};
    let now = file.metadata()?;
    let identity = |m: &std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if identity(&now) != identity(seen) || now.nlink() != 1 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut again = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut again)?;
    if again != held || stamp(&file.metadata()?) != stamp(&now) {
        return Ok(false);
    }
    Ok(named(dir, quarantine).is_ok_and(|m| stamp(&m) == stamp(&now)))
}

fn named(dir: &File, name: &CString) -> Result<std::fs::Metadata> {
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { File::from_raw_fd(fd) }.metadata()?)
}

fn c_name(name: &str) -> Result<CString> {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return Err(Error::UnsafePath(name.into()));
    }
    CString::new(name).map_err(|_| Error::UnsafePath(name.into()))
}

/// Opens a view root for locator writes. Like the path-based write it
/// replaces, the root path itself is resolved; names inside it never are.
pub(crate) fn open_root(root: &std::path::Path) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    Ok(std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(root)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const LOCATOR: &[u8] = b"{\n  \"format\": 1,\n  \"view_id\": \"x\"\n}";

    #[test]
    fn removes_only_its_own_interrupted_prefix() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("abc");
        assert!(!remove_interrupted(&dir, &name, LOCATOR).unwrap());
        for held in [&b""[..], &LOCATOR[..9], LOCATOR] {
            fs::write(d.path().join(&name), held).unwrap();
            assert!(remove_interrupted(&dir, &name, LOCATOR).unwrap());
            assert!(!d.path().join(&name).exists());
        }
        // Other bytes, an extra byte, a second link or a symlink are preserved.
        fs::write(d.path().join(&name), b"{\n  \"user\"").unwrap();
        assert!(matches!(
            remove_interrupted(&dir, &name, LOCATOR),
            Err(Error::RecoveryPending)
        ));
        fs::write(d.path().join(&name), [LOCATOR, b"x"].concat()).unwrap();
        assert!(remove_interrupted(&dir, &name, LOCATOR).is_err());
        fs::write(d.path().join(&name), b"").unwrap();
        fs::hard_link(d.path().join(&name), d.path().join("other")).unwrap();
        assert!(remove_interrupted(&dir, &name, LOCATOR).is_err());
        fs::remove_file(d.path().join(&name)).unwrap();
        std::os::unix::fs::symlink(d.path().join("other"), d.path().join(&name)).unwrap();
        assert!(remove_interrupted(&dir, &name, LOCATOR).is_err());
        assert!(fs::symlink_metadata(d.path().join(&name)).is_ok());
        assert!(d.path().join("other").exists());
    }

    #[test]
    fn a_file_swapped_in_after_the_check_is_put_back() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("swap");
        fs::write(d.path().join(&name), b"").unwrap();
        let path = d.path().join(&name);
        let swapped = remove_checked(&dir, &name, LOCATOR, &mut |stage| {
            if stage == Stage::BeforeQuarantine {
                fs::remove_file(&path).unwrap();
                fs::write(&path, b"user bytes").unwrap();
            }
        });
        assert!(matches!(swapped, Err(Error::RecoveryPending)));
        assert_eq!(fs::read(&path).unwrap(), b"user bytes");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn same_length_rewrite_with_restored_mtime_is_put_back() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("mtime");
        let path = d.path().join(&name);
        fs::write(&path, &LOCATOR[..4]).unwrap();
        let result = remove_checked(&dir, &name, LOCATOR, &mut |stage| {
            if stage == Stage::BeforeQuarantine {
                let old = fs::metadata(&path).unwrap().modified().unwrap();
                fs::write(&path, b"USER").unwrap();
                let f = fs::File::options().write(true).open(&path).unwrap();
                f.set_modified(old).unwrap();
            }
        });
        assert!(matches!(result, Err(Error::RecoveryPending)));
        assert_eq!(fs::read(&path).unwrap(), b"USER");
    }

    #[test]
    fn a_file_swapped_into_quarantine_is_preserved() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("late");
        fs::write(d.path().join(&name), b"").unwrap();
        let root = d.path().to_path_buf();
        let result = remove_checked(&dir, &name, LOCATOR, &mut |stage| {
            if stage == Stage::AfterQuarantine {
                let q = fs::read_dir(&root)
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.to_string_lossy().ends_with("-q"))
                    .unwrap();
                fs::rename(&q, root.join("moved-away")).unwrap();
                fs::write(&q, b"user").unwrap();
            }
        });
        assert!(matches!(result, Err(Error::RecoveryPending)));
        assert_eq!(fs::read(d.path().join(&name)).unwrap(), b"user");
        assert!(d.path().join("moved-away").exists());
    }

    #[test]
    fn an_interrupted_quarantine_is_finished_or_preserved() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("q");
        let quarantine = d.path().join(format!("{name}-q"));
        fs::write(&quarantine, &LOCATOR[..3]).unwrap();
        fs::write(d.path().join(&name), b"").unwrap();
        assert!(remove_interrupted(&dir, &name, LOCATOR).unwrap());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
        fs::write(&quarantine, b"user").unwrap();
        assert!(remove_interrupted(&dir, &name, LOCATOR).is_err());
        assert_eq!(fs::read(&quarantine).unwrap(), b"user");
    }

    #[test]
    fn write_replaces_a_leftover_and_publishes() {
        let d = tempfile::tempdir().unwrap();
        let dir = open_root(d.path()).unwrap();
        let name = temporary_name("w");
        fs::write(d.path().join(&name), &LOCATOR[..5]).unwrap();
        write(&dir, &name, LOCATOR).unwrap();
        assert_eq!(fs::read(d.path().join(".ntv")).unwrap(), LOCATOR);
        assert!(!d.path().join(&name).exists());
    }
}
