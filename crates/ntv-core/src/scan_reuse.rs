//! The stability pass of a scan compares stat data with the first pass.
//!
//! A settled file (see `hash_cache::settled`) whose stamp is unchanged since
//! the first pass cannot have been rewritten in between, so its validated
//! entry is taken over without re-validating the path or re-reading content.
//! Files changed within the settle window are inspected again in full.
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::Path;

use crate::hash_cache_file::Stamp;
use crate::model::ManifestEntry;

/// Settled files of one pass: relative path → (stamp, index into entries).
#[derive(Debug, Default)]
pub(crate) struct Known(HashMap<OsString, (Stamp, usize)>);

impl Known {
    /// Records `entries[index]` for `relative` when `metadata` is settled.
    pub fn record(&mut self, relative: &Path, metadata: &Metadata, index: usize) {
        self.record_validated(
            relative,
            metadata,
            crate::hash_cache::settled(metadata),
            index,
        );
    }

    /// As `record`, with settlement decided when the file was validated.
    pub fn record_validated(
        &mut self,
        relative: &Path,
        metadata: &Metadata,
        settled: bool,
        index: usize,
    ) {
        if settled {
            self.0.insert(
                relative.as_os_str().to_owned(),
                (crate::streaming::stamp(metadata), index),
            );
        }
    }

    /// The earlier entry for `relative`, if its stamp still matches.
    pub fn reuse<'a>(
        &self,
        entries: &'a [ManifestEntry],
        relative: &Path,
        metadata: &Metadata,
    ) -> Option<&'a ManifestEntry> {
        let (stamp, index) = self.0.get(relative.as_os_str())?;
        (crate::streaming::stamp(metadata) == *stamp)
            .then(|| entries.get(*index))
            .flatten()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Sorts entries by path (walk order differs, e.g. `a.b` against `a/x`) and
/// keeps the recorded indices pointing at the same entries.
pub(crate) fn sort_entries(entries: &mut Vec<ManifestEntry>, known: &mut Known) {
    let taken = std::mem::take(entries);
    let mut order: Vec<usize> = (0..taken.len()).collect();
    order.sort_by(|&a, &b| taken[a].path.cmp(&taken[b].path));
    let mut moved = vec![0; taken.len()];
    for (new, &old) in order.iter().enumerate() {
        moved[old] = new;
    }
    for (_, index) in known.0.values_mut() {
        *index = moved[*index];
    }
    let mut slots: Vec<Option<ManifestEntry>> = taken.into_iter().map(Some).collect();
    *entries = order.iter().filter_map(|&i| slots[i].take()).collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str) -> ManifestEntry {
        ManifestEntry {
            path: path.into(),
            blob: "0".repeat(64),
            size: 0,
            executable: Some(false),
            mode: None,
        }
    }

    #[test]
    fn indices_follow_entries_through_the_sort() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"x").unwrap();
        // ctime cannot be set back; wait out the settle window.
        std::thread::sleep(std::time::Duration::from_millis(2100));
        let meta = std::fs::metadata(&file).unwrap();
        // Walk order: `a/x` before `a.b`; path order puts `a.b` first.
        let mut entries = vec![entry("a/x"), entry("a.b")];
        let mut known = Known::default();
        known.record(Path::new("a/x"), &meta, 0);
        known.record(Path::new("a.b"), &meta, 1);
        sort_entries(&mut entries, &mut known);
        assert_eq!(entries[0].path, "a.b");
        let reused = known.reuse(&entries, Path::new("a/x"), &meta).unwrap();
        assert_eq!(reused.path, "a/x");
        assert_eq!(
            known.reuse(&entries, Path::new("a.b"), &meta).unwrap().path,
            "a.b"
        );
        // A different stamp is never reused.
        std::fs::write(&file, b"y").unwrap();
        let changed = std::fs::metadata(&file).unwrap();
        assert!(known.reuse(&entries, Path::new("a/x"), &changed).is_none());
    }

    #[test]
    fn unsettled_files_are_never_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, b"x").unwrap();
        let meta = std::fs::metadata(&file).unwrap();
        let mut known = Known::default();
        known.record(Path::new("f"), &meta, 0);
        assert!(known.reuse(&[entry("f")], Path::new("f"), &meta).is_none());
    }
}
