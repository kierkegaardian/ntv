//! Read-only scan references or private captured bytes with exact cleanup custody.
use crate::{
    Error, Result,
    setup_paths::SafeDir,
    streaming::{self, Fence},
};
use std::{
    fs::{self, Metadata},
    io::{Cursor, Read},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug)]
pub(crate) enum CapturedBlob {
    Inline(Vec<u8>),
    Source {
        root: PathBuf,
        path: PathBuf,
        before: Metadata,
    },
    Captured(Arc<Temporary>),
}
pub(crate) struct Temporary {
    /// The spool directory, shared by every capture of the process.
    dir: Arc<SafeDir>,
    name: String,
    device: u64,
    inode: u64,
    installed: AtomicBool,
}
impl std::fmt::Debug for Temporary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("private capture")
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.installed.load(Ordering::Relaxed) {
            return;
        }
        let path = self.dir.anchored().join(&self.name);
        match fs::symlink_metadata(&path) {
            Ok(m)
                if m.dev() == self.device
                    && m.ino() == self.inode
                    && m.is_file()
                    && m.nlink() == 1 =>
            {
                if let Err(e) = fs::remove_file(path) {
                    crate::fsutil::warn(format_args!("NTV capture staging retained: {e}"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => crate::fsutil::warn(format_args!(
                "NTV capture staging identity changed; retained for inspection"
            )),
        }
    }
}
/// A capture's spool file while the capture may still fail.
pub(crate) enum Partial {
    /// Created, identity not yet read: released only if the name still holds
    /// an empty, single-link regular file owned by this account.
    Created {
        dir: Arc<SafeDir>,
        name: String,
    },
    Captured(CapturedBlob),
}
impl Partial {
    /// Gives up custody of a capture a sequential scan would never have made.
    pub fn release(self) {
        match self {
            Self::Captured(blob) => blob.installed(),
            Self::Created { dir, name } => {
                let path = dir.anchored().join(&name);
                let ours = fs::symlink_metadata(&path).is_ok_and(|m| {
                    m.is_file()
                        && m.nlink() == 1
                        && m.len() == 0
                        && m.uid() == unsafe { libc::geteuid() }
                });
                if ours && let Err(e) = fs::remove_file(path) {
                    crate::fsutil::warn(format_args!("NTV capture staging retained: {e}"));
                }
            }
        }
    }
}
/// One open spool directory per process, so captures held until
/// installation do not each keep a descriptor. Parallel scan workers capture
/// at once: one of them at a time opens (creating and fixing the mode of) the
/// spool. Every capture still checks that the spool path names this directory.
fn spool_dir(spool: &Path) -> Result<Arc<SafeDir>> {
    static SPOOL: std::sync::Mutex<Option<Arc<SafeDir>>> = std::sync::Mutex::new(None);
    let shared = {
        let mut held = SPOOL.lock().map_err(|_| Error::Unavailable)?;
        match held.as_ref().filter(|dir| dir.path == spool) {
            Some(dir) => dir.clone(),
            None => {
                let dir = Arc::new(SafeDir::open(spool, true)?);
                *held = Some(dir.clone());
                return Ok(dir);
            }
        }
    };
    shared.revalidate()?;
    Ok(shared)
}
impl CapturedBlob {
    pub fn from_source(root: &Path, path: &Path, before: Metadata) -> Self {
        Self::Source {
            root: root.into(),
            path: path.into(),
            before,
        }
    }
    /// Copies the file to a private spool temporary. Once that file exists,
    /// `partial` holds it too, so a caller can release a capture that failed
    /// afterwards (one a sequential scan would never have started). Also
    /// returns whether `before` was settled when the source fence passed.
    pub fn capture(
        root: &Path,
        path: &Path,
        before: Metadata,
        partial: &mut Option<Partial>,
    ) -> Result<(Self, String, u64, bool)> {
        let data = crate::data_location::default_data_root()?;
        Self::capture_into(&data.join("capture-spool"), root, path, before, partial)
            .map_err(|e| crate::data_location::real_path(&data).err().unwrap_or(e))
    }
    /// As `capture`, into the given spool directory.
    pub fn capture_into(
        spool: &Path,
        root: &Path,
        path: &Path,
        before: Metadata,
        partial: &mut Option<Partial>,
    ) -> Result<(Self, String, u64, bool)> {
        let spool = crate::setup_paths::absolute(spool)?;
        if spool.starts_with(root) {
            return Err(Error::StoreInsideView);
        }
        let dir = spool_dir(&spool)?;
        if fs::metadata(dir.anchored())?.mode() & 0o077 != 0 {
            return Err(Error::UnsafePath("capture staging must be private".into()));
        }
        let name = uuid::Uuid::new_v4().to_string();
        let mut output = dir.create_new(&name)?;
        // From here on the new file is in custody, whatever fails next.
        *partial = Some(Partial::Created {
            dir: dir.clone(),
            name: name.clone(),
        });
        crate::fault::point("capture_file_created")?;
        let m = output.metadata()?;
        let temporary = Arc::new(Temporary {
            dir: dir.clone(),
            name,
            device: m.dev(),
            inode: m.ino(),
            installed: AtomicBool::new(false),
        });
        *partial = Some(Partial::Captured(Self::Captured(temporary.clone())));
        crate::fault::point("capture_temporary_created")?;
        if !m.is_file() || m.nlink() != 1 || m.uid() != unsafe { libc::geteuid() } {
            return Err(Error::UnsafePath("capture staging file".into()));
        }
        output.set_permissions(fs::Permissions::from_mode(0o600))?;
        output.sync_all()?;
        dir.sync()?;
        let source = Self::from_source(root, path, before.clone());
        let (mut input, fence) = source.reader()?;
        let (digest, size) = streaming::copy(input.as_mut(), Some(&mut output))?;
        if let Some(f) = fence {
            f.check()?;
        }
        // Decided now: the spool sync below may take long enough for the
        // stamp to age past the window while a same-stamp rewrite goes unseen.
        let settled = crate::hash_cache::settled(&before);
        #[cfg(test)]
        tests::after_fence(root);
        output.sync_all()?;
        Ok((Self::Captured(temporary), digest, size, settled))
    }
    pub fn reader(&self) -> Result<(Box<dyn Read + Send>, Option<Fence>)> {
        match self {
            Self::Inline(b) => Ok((Box::new(Cursor::new(b.clone())), None)),
            Self::Captured(t) => {
                let f = t.dir.open_file(&t.name, false, false)?;
                let m = f.metadata()?;
                if m.dev() != t.device || m.ino() != t.inode {
                    return Err(Error::StaleView);
                }
                Ok((Box::new(f), None))
            }
            Self::Source { root, path, before } => {
                let f = streaming::open(root, path)?;
                if streaming::stamp(before) != streaming::stamp(&f.metadata()?) {
                    return Err(Error::StaleView);
                }
                let fence = Fence {
                    file: f.try_clone()?,
                    root: root.clone(),
                    relative: path.clone(),
                    before: before.clone(),
                };
                Ok((Box::new(f), Some(fence)))
            }
        }
    }
    pub fn bytes(&self, digest: &str) -> Result<Vec<u8>> {
        let (mut reader, fence) = self.reader()?;
        let mut result = Vec::new();
        reader.read_to_end(&mut result)?;
        if let Some(f) = fence {
            f.check()?;
        }
        if blake3::hash(&result).to_hex().as_str() != digest {
            return Err(Error::StaleView);
        }
        Ok(result)
    }
    pub fn installed(&self) {
        if let Self::Captured(t) = self {
            t.installed.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    static DELAY: Mutex<Option<PathBuf>> = Mutex::new(None);

    /// Stands in for a slow spool sync, for the test's own root only.
    pub(super) fn after_fence(root: &Path) {
        if DELAY.lock().unwrap().as_deref() == Some(root) {
            std::thread::sleep(Duration::from_millis(2200));
        }
    }

    #[test]
    fn settlement_is_decided_at_the_source_fence() {
        let dir = tempfile::tempdir().unwrap();
        let (root, spool) = (dir.path().join("project"), dir.path().join("spool"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(&spool).unwrap();
        fs::set_permissions(&spool, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(root.join("f"), b"fresh").unwrap();
        let before = fs::metadata(root.join("f")).unwrap();
        *DELAY.lock().unwrap() = Some(root.clone());
        let captured =
            CapturedBlob::capture_into(&spool, &root, Path::new("f"), before.clone(), &mut None);
        *DELAY.lock().unwrap() = None;
        let (_, _, _, settled) = captured.unwrap();
        assert!(crate::hash_cache::settled(&before), "aged past the window");
        assert!(
            !settled,
            "decided when the fence passed, not after the sync"
        );
    }
}
