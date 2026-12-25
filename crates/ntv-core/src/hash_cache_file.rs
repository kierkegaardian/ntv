//! The rebuildable digest sidecar: `<data dir>/stat-cache/<scope id>.v1`.
//!
//! One private file per scope root, replaced atomically. It is never part of
//! a store, a backup or an export, and older clients do not read it. Any file
//! that is unreadable, truncated, for another root, or fails its checksum is
//! treated as empty and overwritten by the next write.
use std::path::{Path, PathBuf};

use crate::setup_paths::SafeDir;

pub(crate) type Stamp = (u64, u64, u64, u32, i64, i64, i64, i64);

const MAGIC: &[u8; 8] = b"NTVSTAT\x01";
const ENTRY: usize = 8 * 3 + 4 + 8 * 4 + 32 + 8 + 8;
const MAX_ENTRIES: u64 = 1 << 21;

pub(crate) struct Loaded {
    pub generation: u64,
    pub entries: Vec<(Stamp, [u8; 32], u64, u64)>,
}

fn directory() -> Option<PathBuf> {
    let root = crate::data_location::default_data_root().ok()?;
    let root = std::fs::canonicalize(root).ok()?;
    Some(root.join("stat-cache"))
}

/// Where this scope's sidecar lives. `None` (nothing is kept) when the cache
/// directory would sit inside `excluded` (the scope itself, or any store or
/// view this process opened) or inside any recognizable NTV view or store. Paths are compared
/// after resolving links; a tree that cannot be resolved is not cached.
pub(crate) fn location(root: &Path, excluded: &[PathBuf]) -> Option<(PathBuf, String)> {
    let directory = directory()?;
    for tree in excluded.iter().map(PathBuf::as_path).chain([root]) {
        let tree = std::fs::canonicalize(tree).ok()?;
        if directory.starts_with(&tree) {
            return None;
        }
    }
    if directory.ancestors().any(is_ntv_tree) {
        return None;
    }
    let id = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
    Some((directory, format!("{}.v1", &id[..32])))
}

/// A directory that is recognizably an NTV view (has a `.ntv` locator) or
/// store (has `project.json` and `objects/`), whether or not this process
/// opened it: the sidecar would show up there as a change or travel in backups.
fn is_ntv_tree(directory: &Path) -> bool {
    let exists = |name: &str| std::fs::symlink_metadata(directory.join(name)).is_ok();
    exists(".ntv") || (exists("project.json") && exists("objects"))
}

pub(crate) fn load(root: &Path, excluded: &[PathBuf]) -> Option<Loaded> {
    use std::io::Read;
    let (directory, name) = location(root, excluded)?;
    let dir = SafeDir::open(&directory, false).ok()?;
    // Owned, private, single-link regular file only; size bounded before any
    // allocation, and unchanged while read.
    let file = dir.open_file(&name, false, false).ok()?;
    let before = file.metadata().ok()?;
    // Magic, generation, path length, count and checksum, plus path and rows.
    let limit = 8 * 4 + 32 + root.as_os_str().len() as u64 + MAX_ENTRIES * ENTRY as u64;
    if before.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&file).take(limit + 1).read_to_end(&mut bytes).ok()?;
    let after = file.metadata().ok()?;
    if crate::streaming::stamp(&before) != crate::streaming::stamp(&after) {
        return None;
    }
    decode(root, &bytes)
}

fn decode(root: &Path, bytes: &[u8]) -> Option<Loaded> {
    let (body, checksum) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
    if blake3::hash(body).as_bytes() != checksum {
        return None;
    }
    let mut r = Reader(body);
    if r.take(8)? != MAGIC {
        return None;
    }
    let generation = r.u64()?;
    let path_len = usize::try_from(r.u64()?).ok()?;
    if r.take(path_len)? != root.as_os_str().as_encoded_bytes() {
        return None;
    }
    let count = r.u64()?;
    if count > MAX_ENTRIES || r.0.len() != usize::try_from(count).ok()? * ENTRY {
        return None;
    }
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let stamp = (
            r.u64()?,
            r.u64()?,
            r.u64()?,
            u32::from_le_bytes(r.take(4)?.try_into().ok()?),
            r.i64()?,
            r.i64()?,
            r.i64()?,
            r.i64()?,
        );
        let digest: [u8; 32] = r.take(32)?.try_into().ok()?;
        entries.push((stamp, digest, r.u64()?, r.u64()?));
    }
    Some(Loaded {
        generation,
        entries,
    })
}

pub(crate) fn store(
    root: &Path,
    excluded: &[PathBuf],
    generation: u64,
    entries: &[(&Stamp, &crate::hash_cache::Entry)],
) -> crate::Result<()> {
    let Some((directory, name)) = location(root, excluded) else {
        return Ok(());
    };
    let dir = SafeDir::open(&directory, true)?;
    // Refuse a non-file destination before writing anything.
    match std::fs::symlink_metadata(dir.anchored().join(&name)) {
        Ok(existing) if !existing.file_type().is_file() => {
            return Err(crate::Error::UnsafePath(format!(
                "speed cache entry {name} is not a regular file"
            )));
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let rows: Vec<_> = entries
        .iter()
        .map(|(stamp, e)| (**stamp, e.digest, e.size, e.generation))
        .collect();
    let bytes = encode(root, generation, &rows);
    let temporary = format!(".ntv-write-{}", uuid::Uuid::new_v4());
    let written = dir
        .write_new(&temporary, &bytes, false)
        .and_then(|()| crate::fault::point("stat_cache_written"))
        .and_then(|()| dir.publish(&temporary, &name, true));
    if written.is_err() {
        remove(&dir, &temporary);
    }
    written
}

/// Removes this command's own uniquely named temporary (created exclusively
/// in the private cache directory) after a failed write.
fn remove(dir: &SafeDir, name: &str) {
    use std::os::fd::AsRawFd;
    let Ok(c) = std::ffi::CString::new(name) else {
        return;
    };
    if unsafe { libc::unlinkat(dir.file().as_raw_fd(), c.as_ptr(), 0) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::NotFound {
            // Best effort: a warning that cannot be written changes nothing.
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!("ntv: speed cache temporary {name} retained: {error}\n"),
            );
        }
    }
}

fn encode(root: &Path, generation: u64, entries: &[(Stamp, [u8; 32], u64, u64)]) -> Vec<u8> {
    let path = root.as_os_str().as_encoded_bytes();
    let mut out = Vec::with_capacity(64 + path.len() + entries.len() * ENTRY);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&generation.to_le_bytes());
    out.extend_from_slice(&(path.len() as u64).to_le_bytes());
    out.extend_from_slice(path);
    out.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    for (stamp, digest, size, entry_generation) in entries {
        let (dev, ino, len, mode, mtime, mtime_ns, ctime, ctime_ns) = *stamp;
        for v in [dev, ino, len] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&mode.to_le_bytes());
        for v in [mtime, mtime_ns, ctime, ctime_ns] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(digest);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&entry_generation.to_le_bytes());
    }
    let checksum = blake3::hash(&out);
    out.extend_from_slice(checksum.as_bytes());
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<(Stamp, [u8; 32], u64, u64)> {
        vec![
            ((1, 2, 3, 0o100644, 4, 5, 6, 7), [9; 32], 3, 11),
            ((8, 9, 10, 0o100755, -1, 0, 12, 13), [7; 32], 10, 12),
        ]
    }

    #[test]
    fn round_trips_for_the_same_root_only() {
        let root = Path::new("/projects/a");
        let bytes = encode(root, 12, &rows());
        let loaded = decode(root, &bytes).unwrap();
        assert_eq!(loaded.generation, 12);
        assert_eq!(loaded.entries, rows());
        assert!(decode(Path::new("/projects/b"), &bytes).is_none());
    }

    #[test]
    fn damaged_or_foreign_files_are_treated_as_empty() {
        let root = Path::new("/projects/a");
        let bytes = encode(root, 1, &rows());
        for cut in [0, 1, 31, 32, bytes.len() - 1] {
            assert!(decode(root, &bytes[..cut]).is_none(), "truncated at {cut}");
        }
        for index in [0, 9, 60, bytes.len() - 40, bytes.len() - 1] {
            let mut flipped = bytes.clone();
            flipped[index] ^= 1;
            assert!(decode(root, &flipped).is_none(), "bit flip at {index}");
        }
        // A well-formed file with a wrong magic (another format) is ignored.
        let mut other = bytes[..bytes.len() - 32].to_vec();
        other[7] = 2;
        let checksum = blake3::hash(&other);
        other.extend_from_slice(checksum.as_bytes());
        assert!(decode(root, &other).is_none());
        // An entry count that does not match the body is ignored.
        let mut miscounted = encode(root, 1, &rows());
        miscounted.truncate(miscounted.len() - 32 - ENTRY);
        let checksum = blake3::hash(&miscounted);
        miscounted.extend_from_slice(checksum.as_bytes());
        assert!(decode(root, &miscounted).is_none());
    }

    #[test]
    fn the_cache_never_lives_inside_its_own_scope() {
        // Read-only use of the configured data directory; nothing is created.
        let Some(directory) = directory() else {
            return;
        };
        assert!(location(&directory, &[]).is_none());
        assert!(location(directory.parent().unwrap(), &[]).is_none());
        let other = tempfile::tempdir().unwrap();
        assert!(location(other.path(), &[]).is_some());
        assert!(location(other.path(), &[directory.parent().unwrap().to_owned()]).is_none());
        // A tree that is itself a view, or itself a store, is refused too.
        let view = tempfile::tempdir().unwrap();
        std::fs::write(view.path().join(".ntv"), b"{}").unwrap();
        assert!(is_ntv_tree(view.path()));
        let store = tempfile::tempdir().unwrap();
        std::fs::write(store.path().join("project.json"), b"{}").unwrap();
        std::fs::create_dir(store.path().join("objects")).unwrap();
        assert!(is_ntv_tree(store.path()));
        assert!(!is_ntv_tree(other.path()));
    }
}
