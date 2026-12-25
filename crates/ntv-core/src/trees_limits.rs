//! Size limits for format 5 trees, applied identically when a list is saved
//! and when a stored tree is read: a reader never refuses what a writer
//! published, and a crafted tree reusing one folder under many names cannot
//! expand without bound.
use std::collections::HashSet;

use crate::model::Manifest;
use crate::{Error, Result};

/// Folder levels a format 5 list may have (reading and building recurse once
/// per level).
pub(crate) const MAX_DEPTH: usize = 256;
/// The most files a format 5 saved list may hold, and the most entries
/// (files and folders, counted along every path) and path bytes reading one
/// may produce: a crafted tree reusing one folder under many names cannot
/// expand without bound.
pub(crate) const MAX_FILES: usize = 1 << 20;
pub(crate) const MAX_VISITS: usize = 1 << 21;
pub(crate) const MAX_PATH_BYTES: usize = 256 << 20;
/// The largest encoded folder node: within native backup's per-file limit
/// (128 MiB) and adoption's metadata reader (32 MiB). About 250,000 entries
/// in one folder.
pub(crate) const MAX_NODE_BYTES: usize = 32 << 20;
/// The largest stored record read whole (a manifest, a JSON record, an
/// archive pack): native backup's per-file limit.
pub(crate) const MAX_RECORD_BYTES: u64 = 128 << 20;
/// Work done reading one tree (see `MAX_VISITS`).
#[derive(Default)]
pub(crate) struct Budget {
    visits: usize,
    bytes: usize,
    /// Comparing two trees may visit both (each within the limits).
    pair: bool,
}

impl Budget {
    pub(crate) fn for_pair() -> Self {
        Self {
            pair: true,
            ..Self::default()
        }
    }

    pub(crate) fn spend(&mut self, path: &str) -> Result<()> {
        self.visits += 1;
        self.bytes += path.len();
        let scale = if self.pair { 2 } else { 1 };
        if self.visits > scale * MAX_VISITS || self.bytes > scale * MAX_PATH_BYTES {
            return Err(Error::Integrity(
                "saved file list exceeds NTV's size limit".into(),
            ));
        }
        Ok(())
    }
}

/// Refuses, before any node is written, a list whose reading would exceed
/// the limits: every file and every distinct folder path is charged exactly
/// as `trees::expand_with` charges them.
pub(crate) fn within_limits(manifest: &Manifest) -> Result<()> {
    let too_large = || {
        Error::Message(format!(
            "too many files or folders for one save: format 5 saves at most {MAX_FILES} files, \
             {MAX_DEPTH} folder levels and {} MiB of path names",
            MAX_PATH_BYTES >> 20
        ))
    };
    if manifest.entries.len() > MAX_FILES {
        return Err(too_large());
    }
    let mut budget = Budget::default();
    let mut folders = HashSet::new();
    for entry in &manifest.entries {
        if entry.path.matches('/').count() > MAX_DEPTH {
            return Err(too_large());
        }
        for (end, _) in entry.path.match_indices('/') {
            let folder = &entry.path[..end];
            if folders.insert(folder) {
                budget.spend(folder).map_err(|_| too_large())?;
            }
        }
        budget.spend(&entry.path).map_err(|_| too_large())?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "trees_limit_tests.rs"]
mod tests;
