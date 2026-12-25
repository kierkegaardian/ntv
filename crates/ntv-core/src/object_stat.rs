//! Anchored, no-follow metadata of stored objects for the routine cache
//! check (`Store::present_blob_size`). Shard directories (`objects/xx`) are
//! opened once per process through the same no-follow descriptor walk as
//! object reads, so a symlinked shard or `objects` directory is refused
//! rather than followed; each object is then one `fstatat` without following.
//! With a low limit on open files, fewer of them stay open.
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::rc::Rc;

use crate::hash_cache_file::Stamp;
use crate::{Error, Result, store::Store};

/// Opened shard handles. Absence is never remembered: a shard can be created
/// later in the same command (for example by an undo's safety snapshot).
#[derive(Default)]
pub(crate) struct Shards(std::cell::RefCell<HashMap<String, Rc<File>>>);

impl Store {
    /// The stamp of the object at `relative` (`objects/xx/rest`) and whether
    /// it is a regular file, or `None` if it does not exist.
    pub(crate) fn object_stamp(&self, relative: &str) -> Result<Option<(Stamp, bool)>> {
        let (shard, leaf) = relative
            .rsplit_once('/')
            .ok_or_else(|| Error::Integrity("invalid content path".into()))?;
        let Some(directory) = self.shard(shard)? else {
            return Ok(None);
        };
        let leaf = std::ffi::CString::new(leaf)
            .map_err(|_| Error::Integrity("invalid content path".into()))?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            libc::fstatat(
                directory.as_raw_fd(),
                leaf.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if rc != 0 {
            let error = std::io::Error::last_os_error();
            return match error.kind() {
                std::io::ErrorKind::NotFound => Ok(None),
                _ => Err(error.into()),
            };
        }
        let stamp = (
            st.st_dev as u64,
            st.st_ino as u64,
            st.st_size as u64,
            st.st_mode as u32,
            st.st_mtime as i64,
            st.st_mtime_nsec as i64,
            st.st_ctime as i64,
            st.st_ctime_nsec as i64,
        );
        Ok(Some((stamp, st.st_mode & libc::S_IFMT == libc::S_IFREG)))
    }

    pub(crate) fn shard(&self, shard: &str) -> Result<Option<Rc<File>>> {
        if let Some(known) = self.shards.0.borrow().get(shard) {
            return Ok(Some(known.clone()));
        }
        // `open_parent_dir` opens every component without following links.
        let opened = match crate::fsunix::open_parent_dir(
            &self.root,
            &Path::new(shard).join("probe"),
            false,
        ) {
            Ok((directory, _)) => Rc::new(directory),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut known = self.shards.0.borrow_mut();
        // They are a shortcut only: most of what may be open is for others.
        if known.len() >= open_file_limit() / 4 {
            known.clear();
        }
        known.insert(shard.to_owned(), opened.clone());
        Ok(Some(opened))
    }
}

/// How many files this process may have open.
fn open_file_limit() -> usize {
    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    match unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } {
        0 => usize::try_from(limit.rlim_cur).unwrap_or(usize::MAX),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use crate::store::Store;

    #[test]
    fn a_shard_created_later_in_the_same_process_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("store"));
        store.create_layout().unwrap();
        let digest = blake3::hash(b"mike\n").to_hex().to_string();
        let relative = store.object_relative_path(&digest).unwrap();
        assert!(store.object_stamp(&relative).unwrap().is_none());
        store.install_blob(&digest, b"mike\n").unwrap();
        let (stamp, regular) = store.object_stamp(&relative).unwrap().unwrap();
        assert!(regular);
        let metadata = std::fs::symlink_metadata(store.object_path(&digest).unwrap()).unwrap();
        assert_eq!(stamp, crate::streaming::stamp(&metadata));
        assert_eq!(store.present_blob_size(&digest).unwrap(), Some(5));
    }
}
