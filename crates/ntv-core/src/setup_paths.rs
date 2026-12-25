//! Descriptor-anchored Linux setup paths. Existing directory permissions stay intact.
use crate::{Error, Result};
use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
};

pub struct SafeDir {
    file: File,
    pub path: PathBuf,
}

fn child_name(name: &str) -> Result<CString> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(Error::UnsafePath(name.into()));
    }
    CString::new(name).map_err(|_| Error::UnsafePath(name.into()))
}

pub fn absolute(path: &Path) -> Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    if path
        .components()
        .any(|c| !matches!(c, Component::RootDir | Component::Normal(_)))
    {
        return Err(Error::UnsafePath(path.display().to_string()));
    }
    Ok(path)
}

/// `base` joined with `path`, with `.` and `..` resolved lexically.
pub(crate) fn lexical(base: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in base.join(path).components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// `path` from `base` as the file system reads it, part by part: `..` after
/// a link leaves the folder it points to. Parts that are not there yet are
/// taken as written.
pub(crate) fn resolved(base: &Path, path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in base.join(path).components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => {
                out.push(other);
                if let Ok(real) = std::fs::canonicalize(&out) {
                    out = real;
                }
            }
        }
    }
    out
}

impl SafeDir {
    pub fn open(path: &Path, create: bool) -> Result<Self> {
        let path = absolute(path)?;
        let mut current = Self {
            file: OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open("/")?,
            path: PathBuf::from("/"),
        };
        for part in path.components() {
            if let Component::Normal(name) = part {
                current = current.child(
                    name.to_str()
                        .ok_or_else(|| Error::UnsafePath("non-UTF8 directory".into()))?,
                    create,
                )?;
            }
        }
        Ok(current)
    }
    pub fn child(&self, name: &str, create: bool) -> Result<Self> {
        let c = child_name(name)?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let mut fd = unsafe { libc::openat(self.file.as_raw_fd(), c.as_ptr(), flags) };
        let mut created = false;
        if fd < 0
            && create
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound
        {
            let made = unsafe { libc::mkdirat(self.file.as_raw_fd(), c.as_ptr(), 0o700) };
            if made < 0
                && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(std::io::Error::last_os_error().into());
            }
            created = made == 0;
            self.file.sync_all()?;
            fd = unsafe { libc::openat(self.file.as_raw_fd(), c.as_ptr(), flags) };
        }
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        if created && unsafe { libc::fchmod(file.as_raw_fd(), 0o700) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let m = file.metadata()?;
        let uid = unsafe { libc::geteuid() };
        if (m.uid() != uid && m.uid() != 0)
            || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
        {
            return Err(Error::UnsafePath(
                "directory ownership or permissions are unsupported".into(),
            ));
        }
        Ok(Self {
            file,
            path: self.path.join(name),
        })
    }
    pub fn require_owned(&self) -> Result<()> {
        let m = self.file.metadata()?;
        if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o022 != 0 {
            return Err(Error::UnsafePath(
                "target must be owned by this user and not writable by others".into(),
            ));
        }
        Ok(())
    }
    pub(crate) fn file(&self) -> &File {
        &self.file
    }
    pub fn anchored(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.file.as_raw_fd()))
    }
    pub fn identity(&self) -> Result<(u64, u64)> {
        let m = self.file.metadata()?;
        Ok((m.dev(), m.ino()))
    }
    pub fn revalidate(&self) -> Result<()> {
        let other = Self::open(&self.path, false)?;
        if self.identity()? != other.identity()? {
            return Err(Error::StaleView);
        }
        Ok(())
    }
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let mut f = self.open_file(name, false, false)?;
        let before = f.metadata()?;
        if !before.is_file() {
            return Err(Error::NonRegular(name.into()));
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        let after = f.metadata()?;
        if (
            before.len(),
            before.mtime(),
            before.mtime_nsec(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (
            after.len(),
            after.mtime(),
            after.mtime_nsec(),
            after.ctime(),
            after.ctime_nsec(),
        ) {
            return Err(Error::StaleView);
        }
        Ok(bytes)
    }
    pub fn open_file(&self, name: &str, write: bool, create: bool) -> Result<File> {
        let c = child_name(name)?;
        let flags = libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | libc::O_NONBLOCK
            | if write { libc::O_RDWR } else { libc::O_RDONLY }
            | if create { libc::O_CREAT } else { 0 };
        let fd = unsafe { libc::openat(self.file.as_raw_fd(), c.as_ptr(), flags, 0o600) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        let m = file.metadata()?;
        if !m.is_file()
            || m.nlink() != 1
            || m.uid() != unsafe { libc::geteuid() }
            || m.mode() & 0o022 != 0
        {
            return Err(Error::UnsafePath(name.into()));
        }
        Ok(file)
    }
    /// Creates `name` exclusively (no-follow, mode 0600 before umask) and
    /// returns it open for reading and writing; nothing else is done, so a
    /// caller can take custody of the new file before anything can fail.
    pub fn create_new(&self, name: &str) -> Result<File> {
        let c = child_name(name)?;
        let fd = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                c.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }
    pub fn write_new(&self, name: &str, bytes: &[u8], executable: bool) -> Result<()> {
        let c = child_name(name)?;
        let fd = unsafe {
            libc::openat(
                self.file.as_raw_fd(),
                c.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                if executable { 0o700 } else { 0o600 },
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut f = unsafe { File::from_raw_fd(fd) };
        f.write_all(bytes)?;
        f.set_permissions(fs::Permissions::from_mode(if executable {
            0o700
        } else {
            0o600
        }))?;
        f.sync_all()?;
        self.sync()
    }
    pub fn replace(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let temporary = format!(".ntv-write-{}", uuid::Uuid::new_v4());
        self.write_new(&temporary, bytes, false)?;
        self.publish(&temporary, name, true)
    }
    pub fn sync(&self) -> Result<()> {
        self.file.sync_all()?;
        Ok(())
    }
    pub fn publish(&self, temporary: &str, name: &str, replace: bool) -> Result<()> {
        let old = child_name(temporary)?;
        let new = child_name(name)?;
        let rc = unsafe {
            libc::renameat2(
                self.file.as_raw_fd(),
                old.as_ptr(),
                self.file.as_raw_fd(),
                new.as_ptr(),
                if replace { 0 } else { libc::RENAME_NOREPLACE },
            )
        };
        if rc < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        self.sync()
    }
}
