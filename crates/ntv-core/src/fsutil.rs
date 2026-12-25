use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use crate::fsunix::{open_parent_dir, read_regular_no_follow_unix};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use uuid::Uuid;

use crate::error::{Error, Result};

pub fn set_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    let _ = mode;
    Ok(())
}

pub fn ensure_dir(path: &Path, mode: u32) -> Result<()> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(Error::UnsafePath(path.display().to_string()));
        }
        return sync_if_empty(path);
    }
    // Create one level at a time so each new entry is synced in its parent.
    let mut missing = vec![path];
    while let Some(parent) = missing.last().and_then(|p| p.parent()) {
        if parent.as_os_str().is_empty() || fs::symlink_metadata(parent).is_ok() {
            break;
        }
        missing.push(parent);
    }
    for directory in missing.into_iter().rev() {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(mode);
        }
        match builder.create(directory) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(directory)?;
                if !metadata.is_dir() {
                    return Err(Error::UnsafePath(directory.display().to_string()));
                }
                sync_if_empty(directory)?;
                continue;
            }
            Err(e) => return Err(e.into()),
        }
        set_mode(directory, mode)?;
        sync_dir(directory)?;
        if let Some(parent) = directory.parent().filter(|p| !p.as_os_str().is_empty()) {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

/// An empty directory may be the remnant of a creation interrupted before its
/// mode was set or its parent was synced; repair owner access and sync both.
fn sync_if_empty(path: &Path) -> Result<()> {
    repair_empty_remnant(path)?;
    if fs::read_dir(path)?.next().transpose()?.is_none() {
        repair_owner_access(&File::open(path)?)?;
        sync_dir(path)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            sync_dir(parent)?;
        }
    }
    Ok(())
}

/// An owned directory lacking owner `rwx` (an interrupted `mkdir` under a
/// restrictive umask can even leave mode `000`) gets owner `rwx` added. The
/// change is kept only if the directory is empty, the remnant case; otherwise
/// its original mode is put back. Returns whether it is now an accessible,
/// empty owned directory or already had owner access.
#[cfg(unix)]
pub(crate) fn repair_empty_remnant(path: &Path) -> Result<bool> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let (Some(parent), Some(leaf)) = (parent, path.file_name()) else {
        return Ok(false);
    };
    let Ok(parent) = open_path_dir(None, parent.as_os_str()) else {
        return Ok(false);
    };
    repair_empty_remnant_at(&parent, leaf)
}

/// `O_PATH` directory handle for `name`, relative to `parent` when given;
/// the final component is never followed.
#[cfg(unix)]
pub(crate) fn open_path_dir(parent: Option<&File>, name: &std::ffi::OsStr) -> Result<File> {
    use std::os::fd::FromRawFd;
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(name.as_bytes())
        .map_err(|_| Error::UnsafePath(name.to_string_lossy().into_owned()))?;
    let base = parent.map_or(libc::AT_FDCWD, |p| p.as_raw_fd());
    let fd = unsafe {
        libc::openat(
            base,
            c.as_ptr(),
            libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// [`repair_empty_remnant`] for `name` looked up (no-follow) in a held parent.
#[cfg(unix)]
pub(crate) fn repair_empty_remnant_at(parent: &File, name: &std::ffi::OsStr) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    // Every step goes through one no-follow handle on the inode checked here,
    // so a name swapped meanwhile is never chmodded or listed instead.
    let Ok(handle) = open_path_dir(Some(parent), name) else {
        return Ok(false);
    };
    let m = handle.metadata()?;
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } {
        return Ok(false);
    }
    let original = m.mode() & 0o7777;
    if original & 0o700 == 0o700 {
        return Ok(true);
    }
    let anchored = PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()));
    set_mode(&anchored, original | 0o700)?;
    let first = fs::read_dir(&anchored).map(|mut d| d.next());
    match first {
        Ok(None) => Ok(true),
        Ok(Some(Ok(_))) => {
            set_mode(&anchored, original)?;
            Ok(false)
        }
        Ok(Some(Err(e))) | Err(e) => {
            set_mode(&anchored, original)?;
            Err(e.into())
        }
    }
}

/// Gives an owned directory back owner read/write/search (`mkdir` under a
/// restrictive umask can leave it without search). Other bits are kept.
#[cfg(unix)]
pub(crate) fn repair_owner_access(directory: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let m = directory.metadata()?;
    if m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o700 != 0o700 {
        let mode = (m.mode() & 0o7777) | 0o700;
        if unsafe { libc::fchmod(directory.as_raw_fd(), mode) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}

/// Whether an open directory has no entries.
#[cfg(unix)]
pub(crate) fn is_empty_dir(directory: &File) -> Result<bool> {
    let path = format!("/proc/self/fd/{}", directory.as_raw_fd());
    Ok(fs::read_dir(path)?.next().transpose()?.is_none())
}

pub fn sync_dir(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::UnsafePath(path.display().to_string()))?;
    ensure_dir(parent, 0o700)?;
    let tmp = parent.join(format!(".ntv-tmp-{}", Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(mode);
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        set_mode(&tmp, mode)?;
        fs::rename(&tmp, path)?;
        sync_dir(parent)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn install_verified(path: &Path, bytes: &[u8], expected: &str) -> Result<()> {
    if blake3::hash(bytes).to_hex().as_str() != expected {
        return Err(Error::Integrity("prepared content digest mismatch".into()));
    }
    if fs::symlink_metadata(path).is_ok() {
        return verify_existing(path, bytes.len() as u64, expected);
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::UnsafePath(path.display().to_string()))?;
    ensure_dir(parent, 0o700)?;
    let tmp = parent.join(format!(".ntv-tmp-{}", Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        verify_file(&tmp, expected)?;
        match fs::hard_link(&tmp, path) {
            Ok(()) => {
                fs::remove_file(&tmp)?;
                sync_dir(parent)?;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                fs::remove_file(&tmp)?;
                verify_existing(path, bytes.len() as u64, expected)
            }
            Err(error) => Err(error.into()),
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// An immutable file already at `path` is exactly the expected bytes: a
/// regular file (never followed through a link, never a pipe or device) of
/// the expected length, hashed while streaming (review round 9).
fn verify_existing(path: &Path, size: u64, expected: &str) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mismatch = || Error::Integrity(path.display().to_string());
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| mismatch())?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != size {
        return Err(mismatch());
    }
    let (digest, length) = crate::streaming::copy(&mut std::io::Read::take(&file, size + 1), None)?;
    if digest != expected || length != size {
        return Err(mismatch());
    }
    #[cfg(test)]
    crate::trees_verify::AFTER_READ.with(|hook| hook.borrow().as_ref().map(|f| f()));
    // Fenced: the descriptor unchanged and the name still that file (round 10).
    let stamp = crate::streaming::stamp;
    if stamp(&file.metadata()?) != stamp(&metadata)
        || stamp(&fs::symlink_metadata(path)?) != stamp(&metadata)
    {
        return Err(mismatch());
    }
    Ok(())
}

pub fn verify_file(path: &Path, expected: &str) -> Result<()> {
    let bytes = fs::read(path)?;
    if blake3::hash(&bytes).to_hex().as_str() != expected {
        return Err(Error::Integrity(path.display().to_string()));
    }
    Ok(())
}

pub fn read_regular_no_follow(root: &Path, relative: &Path) -> Result<Vec<u8>> {
    #[cfg(unix)]
    return read_regular_no_follow_unix(root, relative);

    #[cfg(not(unix))]
    {
        let path = root.join(relative);
        let before = fs::symlink_metadata(&path)?;
        if before.file_type().is_symlink() {
            return Err(Error::Symlink(relative.display().to_string()));
        }
        if !before.is_file() {
            return Err(Error::NonRegular(relative.display().to_string()));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let mut file = options.open(&path)?;
        let opened = file.metadata()?;
        if !opened.is_file() {
            return Err(Error::NonRegular(relative.display().to_string()));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let after = fs::symlink_metadata(&path)?;
        if after.file_type().is_symlink() || !after.is_file() {
            return Err(Error::UnsafePath(format!(
                "{} changed during ingestion",
                relative.display()
            )));
        }
        Ok(bytes)
    }
}

pub fn is_executable(path: &Path) -> Result<bool> {
    #[cfg(unix)]
    return Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o111 != 0);
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(false)
    }
}

pub fn secure_remove_relative(root: &Path, relative: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let (parent, leaf) = open_parent_dir(root, relative, false)?;
        let removed = unsafe { libc::unlinkat(parent.as_raw_fd(), leaf.as_ptr(), 0) };
        if removed < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        parent.sync_all()?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        fs::remove_file(root.join(relative))?;
        Ok(())
    }
}

pub fn empty_destination(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        if !path.is_dir() || fs::read_dir(path)?.next().is_some() {
            return Err(Error::DestinationNotEmpty(path.to_path_buf()));
        }
    } else {
        crate::setup_paths::SafeDir::open(path, true)?;
    }
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(Error::Symlink(path.display().to_string()));
    }
    set_mode(path, 0o700)?;
    // Output trees never receive the digest sidecar.
    crate::hash_cache::protect(path);
    Ok(fs::canonicalize(path)?)
}

/// A recoverable transaction supplies the exact temporary path before I/O.
pub(crate) use crate::fsinstall::secure_install_stream;
/// A best-effort warning on standard error: one that cannot be written must
/// not panic or change the command's outcome.
pub(crate) fn warn(message: std::fmt::Arguments<'_>) {
    use std::io::Write;
    // Delivery failure is deliberately ignored (see above).
    let _ = writeln!(std::io::stderr(), "{message}");
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    #[cfg(unix)]
    fn inaccessible_empty_remnants_are_repaired_and_others_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        // Mode 000, as an interrupted mkdir under umask 0777 leaves it.
        let remnant = temp.path().join("remnant");
        fs::create_dir(&remnant).unwrap();
        set_mode(&remnant, 0o000).unwrap();
        let (parent, leaf) = open_parent_dir(temp.path(), Path::new("remnant/f"), true).unwrap();
        assert_eq!(leaf.to_str().unwrap(), "f");
        drop(parent);
        assert_eq!(mode(&remnant), 0o700);
        // A non-empty locked directory is the user's: its mode is restored.
        let locked = temp.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("x"), b"x").unwrap();
        set_mode(&locked, 0o000).unwrap();
        assert!(!repair_empty_remnant(&locked).unwrap());
        assert_eq!(mode(&locked), 0o000);
        assert!(open_parent_dir(temp.path(), Path::new("locked/f"), true).is_err());
        assert_eq!(mode(&locked), 0o000);
        set_mode(&locked, 0o700).unwrap();
        // A symlink at the name is never followed or chmodded.
        let target = temp.path().join("target");
        fs::create_dir(&target).unwrap();
        set_mode(&target, 0o500).unwrap();
        std::os::unix::fs::symlink(&target, temp.path().join("link")).unwrap();
        assert!(!repair_empty_remnant(&temp.path().join("link")).unwrap());
        assert_eq!(mode(&target), 0o500);
        set_mode(&target, 0o700).unwrap();
        // A held ancestor handle is not redirected by a later symlink swap.
        let tree = temp.path().join("tree");
        let outside = temp.path().join("outside");
        for d in [tree.join("a/b"), outside.join("b")] {
            fs::create_dir_all(&d).unwrap();
            set_mode(&d, 0o000).unwrap();
        }
        let root = open_path_dir(None, tree.as_os_str()).unwrap();
        let a = open_path_dir(Some(&root), std::ffi::OsStr::new("a")).unwrap();
        fs::rename(tree.join("a"), tree.join("a-old")).unwrap();
        std::os::unix::fs::symlink(&outside, tree.join("a")).unwrap();
        assert!(open_path_dir(Some(&root), std::ffi::OsStr::new("a")).is_err());
        assert!(repair_empty_remnant_at(&a, std::ffi::OsStr::new("b")).unwrap());
        assert_eq!(mode(&tree.join("a-old/b")), 0o700);
        assert_eq!(mode(&outside.join("b")), 0o000);
        set_mode(&outside.join("b"), 0o700).unwrap();
        // ensure_dir repairs a remnant too.
        let other = temp.path().join("other");
        fs::create_dir(&other).unwrap();
        set_mode(&other, 0o000).unwrap();
        ensure_dir(&other, 0o700).unwrap();
        assert_eq!(mode(&other), 0o700);
    }

    #[test]
    #[cfg(unix)]
    fn ingest_refuses_leaf_symlink() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("outside"), b"not for ingestion").unwrap();
        std::os::unix::fs::symlink(temp.path().join("outside"), temp.path().join("link")).unwrap();
        assert!(matches!(
            read_regular_no_follow(temp.path(), Path::new("link")),
            Err(Error::Symlink(_))
        ));
    }
}
