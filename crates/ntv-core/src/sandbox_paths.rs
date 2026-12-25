//! The sandbox allowlist and its core safety check: no allowed path may be,
//! contain, or lie inside NTV data, a store, the owner's directory or another
//! work directory. Paths are compared both by resolved name and by the
//! (device, inode) identity of each path and its ancestors, so symbolic
//! links, `..`, other spellings and bind-mounted aliases of a protected
//! directory itself are caught.
use crate::landlock;
use crate::sandbox_system::{inside_ntv, outside_ntv_except};
use crate::{Error, Result};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

pub(crate) type Identity = (u64, u64);

struct Entry {
    path: PathBuf,
    identity: Option<Identity>,
    chain: Vec<Identity>,
    /// A data location: the work directory itself may lie inside it.
    data: bool,
}

/// Locations the sandboxed command must not reach.
#[derive(Default)]
pub struct Protected {
    entries: Vec<Entry>,
}

/// `path` without `.`/`..`/repeated separators, resolved through the
/// filesystem where it exists.
fn resolved(path: &Path) -> PathBuf {
    if let Ok(real) = std::fs::canonicalize(path) {
        return real;
    }
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
            _ => {}
        }
    }
    out
}

fn identity(path: &Path) -> Option<Identity> {
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

/// Identities of `path` and each of its ancestors (existing ones).
fn chain(path: &Path) -> Vec<Identity> {
    path.ancestors().filter_map(identity).collect()
}

impl Protected {
    fn add(&mut self, path: &Path, data: bool) {
        let path = resolved(path);
        self.entries.push(Entry {
            identity: identity(&path),
            chain: chain(&path),
            path,
            data,
        });
    }
    pub fn fixed(&mut self, path: &Path) {
        self.add(path, false);
    }
    pub fn data(&mut self, path: &Path) {
        self.add(path, true);
    }

    /// Whether an allowed object at `real` overlaps `entry` in either direction.
    fn overlaps(entry: &Entry, real: &Path, id: Identity, ids: &[Identity]) -> (bool, bool) {
        let above = real == entry.path || entry.path.starts_with(real) || entry.chain.contains(&id);
        let below =
            real.starts_with(&entry.path) || entry.identity.is_some_and(|e| ids.contains(&e));
        (above, below)
    }
}

/// One opened allowlist entry, checked through the object actually opened.
pub struct Grant {
    pub path: PathBuf,
    pub fd: OwnedFd,
    pub access: u64,
}

pub(crate) fn refusal(describe: &str) -> Error {
    Error::SandboxPath(format!(
        "{describe} would expose NTV history or another project directory; choose a narrower path"
    ))
}

/// Identities of `path` and each of its ancestors (existing ones).
pub(crate) fn identity_chain(path: &Path) -> Vec<Identity> {
    chain(path)
}

/// Open `path` (following links) without reading it, and report what was
/// really opened: its resolved name, identity chain and kind.
fn open_object(path: &Path) -> Result<(OwnedFd, PathBuf, Identity, Vec<Identity>, bool)> {
    let name = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| Error::SandboxPath(format!("{} is not a usable path", path.display())))?;
    // SAFETY: a NUL-terminated path; O_PATH opens nothing for reading.
    let fd = unsafe { libc::open(name.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(Error::SandboxPath(format!(
            "{} cannot be opened: {}",
            path.display(),
            std::io::Error::last_os_error()
        )));
    }
    // SAFETY: a new descriptor owned here.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let real = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))?;
    // Every grant is reported in JSON, which needs text paths.
    if real.to_str().is_none() {
        return Err(Error::SandboxPath(format!(
            "{} is not a UTF-8 path; NTV can only grant and report UTF-8 paths",
            path.display()
        )));
    }
    // SAFETY: fstat on an open descriptor into a zeroed struct.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let id = (st.st_dev, st.st_ino);
    let is_dir = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
    let mut ids = vec![id];
    ids.extend(real.parent().map(chain).unwrap_or_default());
    Ok((fd, real, id, ids, is_dir))
}

/// The allowlist under construction for one work directory.
pub struct Allowlist {
    pub(crate) protected: Protected,
    pub(crate) work: PathBuf,
    pub(crate) work_id: Identity,
    pub grants: Vec<Grant>,
    /// Caller-chosen grants to inventory: (index in `grants`, description).
    pub(crate) inventoried: Vec<(usize, String)>,
}

impl Allowlist {
    /// Opens the work directory for writing. It may lie inside a data
    /// location (that is where work lives) but must not be or contain any
    /// other protected location, nor lie inside the store or another view.
    pub fn new(protected: Protected, work: &Path) -> Result<Self> {
        let (fd, real, id, ids, is_dir) = open_object(work)?;
        if !is_dir {
            return Err(Error::SandboxPath(
                "the work directory is not a directory".into(),
            ));
        }
        // The caller removed only this work's own records; anything else
        // matching it (another work's directory, say) refuses the run.
        for entry in &protected.entries {
            let (above, below) = Protected::overlaps(entry, &real, id, &ids);
            if above || (below && !entry.data) {
                return Err(Error::SandboxPath(
                    "the work directory overlaps NTV history or another project directory".into(),
                ));
            }
        }
        let enclosing = protected.entries.iter().find(|e| {
            e.data
                && real != e.path
                && real.starts_with(&e.path)
                && e.identity.is_some_and(|d| ids[1..].contains(&d))
        });
        let Some(enclosing) = enclosing else {
            return Err(Error::SandboxPath(
                "the work directory is not inside NTV's data directory".into(),
            ));
        };
        // Above it, only its own data directory may look like NTV data.
        if outside_ntv_except(&real, &enclosing.path)? {
            return Err(Error::SandboxPath(
                "the work directory lies inside another NTV project".into(),
            ));
        }
        let grants = vec![Grant {
            path: real.clone(),
            fd,
            access: landlock::ALL_FS,
        }];
        Ok(Self {
            protected,
            work: real,
            work_id: id,
            grants,
            inventoried: Vec::new(),
        })
    }

    /// Add `path` with `access` (file rights only for non-directories).
    /// `describe` names the entry in a refusal without naming what it hit.
    /// An entry inside the work directory is already covered and skipped.
    pub fn allow(&mut self, path: &Path, access: u64, describe: &str) -> Result<()> {
        let (fd, real, id, ids, is_dir) = open_object(path)?;
        if real.starts_with(&self.work) && ids.contains(&self.work_id) {
            return Ok(());
        }
        if self.conflicts(&real, id, &ids)? {
            return Err(refusal(describe));
        }
        let access = if is_dir {
            access
        } else {
            access & landlock::FILE_RIGHTS
        };
        self.grants.push(Grant {
            path: real,
            fd,
            access,
        });
        Ok(())
    }

    /// Whether an object at `real` is, contains or lies inside a protected
    /// location, or lies inside another NTV project of any registry.
    pub(crate) fn conflicts(&self, real: &Path, id: Identity, ids: &[Identity]) -> Result<bool> {
        let overlap = self.protected.entries.iter().any(|entry| {
            let (above, below) = Protected::overlaps(entry, real, id, ids);
            above || below
        });
        Ok(overlap || inside_ntv(real)?)
    }

    /// Whether `real` lies inside (or is) a protected or NTV-managed location.
    pub(crate) fn inside_protected(
        &self,
        real: &Path,
        id: Identity,
        ids: &[Identity],
    ) -> Result<bool> {
        let below = self
            .protected
            .entries
            .iter()
            .any(|entry| Protected::overlaps(entry, real, id, ids).1);
        Ok(below || inside_ntv(real)?)
    }

    /// `allow`, and remember the grant for `inventory`.
    pub fn allow_caller(&mut self, path: &Path, access: u64, describe: &str) -> Result<()> {
        let before = self.grants.len();
        self.allow(path, access, describe)?;
        if self.grants.len() > before {
            self.inventoried.push((before, describe.to_owned()));
        }
        Ok(())
    }

    pub(crate) fn protected_identities(&self) -> impl Iterator<Item = Identity> + '_ {
        self.protected.entries.iter().filter_map(|e| e.identity)
    }

    pub(crate) fn protected_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.protected.entries.iter().map(|e| e.path.clone())
    }

    pub fn into_parts(self) -> Vec<Grant> {
        self.grants
    }
}

#[cfg(test)]
#[path = "sandbox_paths_tests.rs"]
mod tests;
