//! Fixed-buffer no-follow ingestion and object integrity.
use crate::{Error, Result};
use std::{
    fs::{self, File, Metadata},
    io::{Read, Write},
    os::unix::fs::{FileExt, MetadataExt},
    path::{Path, PathBuf},
};

pub(crate) fn stamp(m: &Metadata) -> (u64, u64, u64, u32, i64, i64, i64, i64) {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mode(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}
pub(crate) fn open(root: &Path, relative: &Path) -> Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let (parent, leaf) = crate::fsunix::open_parent_dir(root, relative, false)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            leaf.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        let e = std::io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(libc::ELOOP) {
            Error::Symlink(relative.display().to_string())
        } else {
            e.into()
        });
    }
    let f = unsafe { File::from_raw_fd(fd) };
    if !f.metadata()?.is_file() {
        return Err(Error::NonRegular(relative.display().to_string()));
    }
    Ok(f)
}
pub(crate) struct Fence {
    pub file: File,
    pub root: PathBuf,
    pub relative: PathBuf,
    pub before: Metadata,
}
impl Fence {
    pub fn check(&self) -> Result<()> {
        if stamp(&self.before) != stamp(&self.file.metadata()?)
            || stamp(&self.before) != stamp(&fs::symlink_metadata(self.root.join(&self.relative))?)
        {
            return Err(Error::StaleView);
        }
        Ok(())
    }
}
pub(crate) fn copy(
    source: &mut dyn Read,
    mut sink: Option<&mut dyn Write>,
) -> Result<(String, u64)> {
    let mut buffer = [0u8; 65536];
    let mut h = blake3::Hasher::new();
    let mut size = 0u64;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        h.update(&buffer[..n]);
        size = size.checked_add(n as u64).ok_or(Error::Unavailable)?;
        if let Some(out) = sink.as_mut() {
            out.write_all(&buffer[..n])?;
        }
    }
    Ok((h.finalize().to_hex().to_string(), size))
}

/// `left` bytes of a file from `at` on. The file's own position is not used,
/// so several can read one file at once.
pub(crate) struct Section<F> {
    file: F,
    at: u64,
    left: u64,
}
impl<F: std::ops::Deref<Target = File>> Section<F> {
    pub fn new(file: F, at: u64, left: u64) -> Self {
        Self { file, at, left }
    }
}
impl<F: std::ops::Deref<Target = File>> Read for Section<F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let wanted = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let read = self.file.read_at(&mut buffer[..wanted], self.at)?;
        self.at += read as u64;
        self.left -= read as u64;
        Ok(read)
    }
}
