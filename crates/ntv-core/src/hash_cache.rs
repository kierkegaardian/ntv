//! Content digests keyed by file metadata stamp, kept across commands.
//!
//! A file whose stamp (device, inode, size, mode, mtime and ctime with
//! nanoseconds) is unchanged is not re-read. Files changed within `SETTLE` of
//! now are never cached, because a second write inside one timestamp tick
//! would keep the stamp ("racily clean"); any later write moves ctime past the
//! cached value. Entries belong to a scope (a view root or a store root) and
//! are kept in a rebuildable sidecar under the data directory
//! (`hash_cache_file`). Deleting it only costs one full re-read.
use std::collections::HashMap;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::hash_cache_file::{self, Stamp};

const SETTLE: Duration = Duration::from_secs(2);
/// Entries unused for this many cache writes of their scope are dropped.
const KEEP_GENERATIONS: u64 = 32;
/// Above this many entries in one scope, only entries used now are kept, and
/// never more than this many (the reader's own limit is higher).
const MAX_SCOPE_ENTRIES: usize = 1 << 20;

pub(crate) struct Entry {
    pub digest: [u8; 32],
    pub size: u64,
    pub generation: u64,
    scope: usize,
}

struct Scope {
    root: PathBuf,
    /// Generation written by the previous command; entries used now get +1.
    generation: u64,
    dirty: bool,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Stamp, Entry>,
    scopes: Vec<Scope>,
    /// The root exactly as last given, and its scope (one lookup per file).
    last: Option<(std::ffi::OsString, usize)>,
    /// Stores opened by this process; no sidecar is ever kept inside one.
    protected: Vec<PathBuf>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

impl Cache {
    fn scope_for(&mut self, given: &Path) -> Option<usize> {
        if let Some((raw, index)) = &self.last
            && raw.as_os_str() == given.as_os_str()
        {
            return Some(*index);
        }
        let index = self.scope(&scope_root(given)?);
        self.last = Some((given.as_os_str().to_owned(), index));
        Some(index)
    }
    fn scope(&mut self, root: &Path) -> usize {
        if let Some(index) = self.scopes.iter().position(|s| s.root == root) {
            return index;
        }
        let index = self.scopes.len();
        self.scopes.push(Scope {
            root: root.to_owned(),
            generation: 0,
            dirty: false,
        });
        let loaded = hash_cache_file::load(root, &self.excluded());
        self.scopes[index].generation = loaded.as_ref().map_or(0, |l| l.generation);
        for (stamp, digest, size, entry_generation) in loaded.into_iter().flat_map(|l| l.entries) {
            self.entries.entry(stamp).or_insert(Entry {
                digest,
                size,
                generation: entry_generation,
                scope: index,
            });
        }
        index
    }
}

impl Cache {
    /// Every tree this process scanned or stored into.
    fn excluded(&self) -> Vec<PathBuf> {
        self.scopes
            .iter()
            .map(|s| s.root.clone())
            .chain(self.protected.iter().cloned())
            .collect()
    }
}

/// Marks a store root: the sidecar is never written inside it (it would then
/// travel with the store into backups).
pub(crate) fn protect(root: &Path) {
    let (Some(root), Ok(mut guard)) = (scope_root(root), CACHE.lock()) else {
        return;
    };
    let cache = guard.get_or_insert_with(Cache::default);
    if !cache.protected.contains(&root) {
        cache.protected.push(root);
    }
}

/// Scopes are named by absolute path; a root that cannot be named is not cached.
fn scope_root(root: &Path) -> Option<PathBuf> {
    crate::setup_paths::absolute(root).ok()
}

/// The cached digest and size for a file with exactly this stamp.
pub(crate) fn get(root: &Path, metadata: &Metadata) -> Option<(String, u64)> {
    if !metadata.is_file() {
        return None;
    }
    get_stamp(root, crate::streaming::stamp(metadata))
}

/// Whether `get` would hit, without marking the entry used. The scan looks
/// ahead of its in-order results with this and calls `get` when folding.
pub(crate) fn peek(root: &Path, metadata: &Metadata) -> bool {
    if !metadata.is_file() {
        return false;
    }
    let stamp = crate::streaming::stamp(metadata);
    let Ok(mut guard) = CACHE.lock() else {
        return false;
    };
    let cache = guard.get_or_insert_with(Cache::default);
    cache.scope_for(root).is_some() && cache.entries.get(&stamp).is_some_and(|e| e.size == stamp.2)
}

/// As `get`, for a regular file described only by its stamp.
pub(crate) fn get_stamp(root: &Path, stamp: Stamp) -> Option<(String, u64)> {
    let mut guard = CACHE.lock().ok()?;
    let cache = guard.get_or_insert_with(Cache::default);
    let scope = cache.scope_for(root)?;
    let current = cache.scopes[scope].generation + 1;
    let entry = cache.entries.get_mut(&stamp)?;
    if entry.size != stamp.2 {
        return None;
    }
    entry.generation = current;
    entry.scope = scope;
    Some((hex(&entry.digest), entry.size))
}

/// Records a digest read through a fence that saw `metadata` unchanged.
pub(crate) fn put(root: &Path, metadata: &Metadata, digest: &str, size: u64) {
    put_validated(root, metadata, digest, size, settled(metadata));
}

/// As `put`, with `settled` decided when the fence passed (a caller that
/// records later must not decide it again: the stamp may have aged past the
/// settle window while a same-stamp rewrite went unseen).
pub(crate) fn put_validated(
    root: &Path,
    metadata: &Metadata,
    digest: &str,
    size: u64,
    settled: bool,
) {
    if !metadata.is_file() || size != metadata.len() || !settled {
        return;
    }
    let Some(digest) = unhex(digest) else { return };
    let Ok(mut guard) = CACHE.lock() else { return };
    let cache = guard.get_or_insert_with(Cache::default);
    let Some(scope) = cache.scope_for(root) else {
        return;
    };
    let generation = cache.scopes[scope].generation + 1;
    cache.scopes[scope].dirty = true;
    cache.entries.insert(
        crate::streaming::stamp(metadata),
        Entry {
            digest,
            size,
            generation,
            scope,
        },
    );
}

/// Writes every scope that learned new digests during this command. Scopes
/// that only read the cache are left as they are.
pub fn persist() -> crate::Result<()> {
    let Ok(mut guard) = CACHE.lock() else {
        return Ok(());
    };
    let Some(cache) = guard.as_mut() else {
        return Ok(());
    };
    let excluded = cache.excluded();
    for (index, scope) in cache.scopes.iter_mut().enumerate() {
        if !scope.dirty {
            continue;
        }
        let current = scope.generation + 1;
        let mut kept: Vec<_> = cache
            .entries
            .iter()
            .filter(|(_, e)| e.scope == index && e.generation + KEEP_GENERATIONS >= current)
            .collect();
        if kept.len() > MAX_SCOPE_ENTRIES {
            kept.retain(|(_, e)| e.generation == current);
        }
        // Deterministic bytes for the same cache state.
        kept.sort_unstable_by_key(|(stamp, _)| **stamp);
        kept.truncate(MAX_SCOPE_ENTRIES);
        hash_cache_file::store(&scope.root, &excluded, current, &kept)?;
        scope.generation = current;
        scope.dirty = false;
    }
    Ok(())
}

/// True once a later write could no longer keep this stamp.
pub(crate) fn settled(metadata: &Metadata) -> bool {
    let changed = [
        (metadata.mtime(), metadata.mtime_nsec()),
        (metadata.ctime(), metadata.ctime_nsec()),
    ]
    .into_iter()
    .map(|(s, n)| {
        u64::try_from(s)
            .ok()
            .zip(u32::try_from(n).ok())
            .map(|(s, n)| UNIX_EPOCH + Duration::new(s, n))
    })
    .collect::<Option<Vec<_>>>();
    let Some(latest) = changed.and_then(|t| t.into_iter().max()) else {
        return false;
    };
    SystemTime::now()
        .duration_since(latest)
        .is_ok_and(|age| age >= SETTLE)
}

fn hex(digest: &[u8; 32]) -> String {
    blake3::Hash::from_bytes(*digest).to_hex().to_string()
}

fn unhex(digest: &str) -> Option<[u8; 32]> {
    blake3::Hash::from_hex(digest).ok().map(|h| *h.as_bytes())
}

/// Forgets everything in this process (the sidecar files are untouched), so
/// a long-running server starts each request as a new command would.
pub fn clear() {
    if let Ok(mut cache) = CACHE.lock() {
        *cache = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    static D1: LazyLock<String> = LazyLock::new(|| blake3::hash(b"1").to_hex().to_string());
    static D2: LazyLock<String> = LazyLock::new(|| blake3::hash(b"2").to_hex().to_string());

    #[test]
    #[serial_test::serial(hash_cache)]
    fn recent_files_are_not_cached_and_stamps_must_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"one").unwrap();
        let fresh = std::fs::metadata(&path).unwrap();
        put(dir.path(), &fresh, &D1, 3);
        assert!(
            get(dir.path(), &fresh).is_none(),
            "a just-written file must be re-read"
        );

        // A settled file (ctime cannot be moved back, so wait for it).
        std::thread::sleep(SETTLE + Duration::from_millis(100));
        let settled = std::fs::metadata(&path).unwrap();
        put(dir.path(), &settled, &D2, 3);
        assert_eq!(get(dir.path(), &settled), Some((D2.clone(), 3)));

        // Any change to the file moves its ctime, so the stamp no longer hits.
        std::fs::write(&path, b"two").unwrap();
        assert!(get(dir.path(), &std::fs::metadata(&path).unwrap()).is_none());
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(get(dir.path(), &std::fs::metadata(&path).unwrap()).is_none());
        clear();
    }
}
