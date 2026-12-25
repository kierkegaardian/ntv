use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use walkdir::{DirEntry, WalkDir};

use crate::captured_blob::CapturedBlob;
use crate::error::{Error, Result};
use crate::model::{Manifest, ManifestEntry};
use crate::path::{is_exact_metadata_component, normalize_relative, validate_portable_collisions};

#[derive(Debug)]
pub struct ScanResult {
    pub manifest: Manifest,
    pub blobs: BTreeMap<String, CapturedBlob>,
}

fn include_entry(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    entry
        .file_name()
        .to_str()
        .is_none_or(|name| !is_exact_metadata_component(name))
}

/// `exact` names paths (and their subtrees) to skip by set lookup, so a plan
/// with many private temporaries is not checked rule by rule per entry.
pub(crate) fn scan_tree_materialization(
    root: &Path,
    ignores: &[String],
    exact: &BTreeSet<String>,
) -> Result<ScanResult> {
    let first = scan_once(root, ignores, exact, false, None, true, None)?;
    let second = scan_once(root, ignores, exact, false, None, true, Some(&first))?;
    if first.0.manifest != second.0.manifest {
        return Err(Error::StaleView);
    }
    Ok(second.0)
}
/// Format 4 stores record no modes; drop them from a scan headed there.
pub(crate) fn for_format(mut scan: ScanResult, format: u32) -> ScanResult {
    if !crate::model::records_modes(format) {
        for entry in &mut scan.manifest.entries {
            entry.mode = None;
        }
    }
    scan
}
pub fn scan_tree_filtered(root: &Path, ignores: &[String]) -> Result<ScanResult> {
    scan(root, ignores, true, None)
}
pub(crate) fn scan_tree_readonly(root: &Path, ignores: &[String]) -> Result<ScanResult> {
    scan(root, ignores, false, None)
}
pub(crate) fn scan_tree_scoped(
    root: &Path,
    ignores: &[String],
    capture: bool,
    scope: &crate::scan_scope::Scope<'_>,
) -> Result<ScanResult> {
    scan(root, ignores, capture, Some(scope))
}
fn scan(
    root: &Path,
    ignores: &[String],
    capture: bool,
    scope: Option<&crate::scan_scope::Scope<'_>>,
) -> Result<ScanResult> {
    let none = BTreeSet::new();
    let first = scan_once(root, ignores, &none, false, scope, false, None)?;
    let second = scan_once(root, ignores, &none, capture, scope, false, Some(&first))?;
    if first.0.manifest != second.0.manifest {
        return Err(Error::StaleView);
    }
    Ok(second.0)
}
/// The second pass (`prior`) takes settled, unchanged files over from the
/// first by stat comparison (`scan_reuse`); everything else is read again.
/// Reads run in bounded parallel batches with sequential results
/// (`scan_batch`).
type Pass = (ScanResult, crate::scan_reuse::Known);
fn scan_once(
    root: &Path,
    ignores: &[String],
    exact: &BTreeSet<String>,
    capture: bool,
    scope: Option<&crate::scan_scope::Scope<'_>>,
    historical: bool,
    prior: Option<&Pass>,
) -> Result<Pass> {
    let mut batch = crate::scan_batch::Batch::new(root, capture, prior.is_none())?;
    let walked = walk(root, ignores, exact, scope, historical, prior, &mut batch);
    let batch = batch.finish(walked)?;
    let (mut entries, blobs, mut known) = (batch.entries, batch.blobs, batch.known);
    crate::scan_reuse::sort_entries(&mut entries, &mut known);
    validate_portable_collisions(entries.iter().map(|entry| entry.path.as_str()))?;
    let result = ScanResult {
        manifest: Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries,
        },
        blobs,
    };
    Ok((result, known))
}

/// Walks in order and hands each file to `batch`, which reads in parallel
/// batches and folds the results back in walk order.
fn walk(
    root: &Path,
    ignores: &[String],
    exact: &BTreeSet<String>,
    scope: Option<&crate::scan_scope::Scope<'_>>,
    historical: bool,
    prior: Option<&Pass>,
    batch: &mut crate::scan_batch::Batch<'_>,
) -> Result<()> {
    use crate::scan_batch::Item;
    for result in WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            include_entry(entry)
                && scope.is_none_or(|s| {
                    s.include(
                        crate::path::below(root, entry.path()).unwrap_or(entry.path()),
                        entry.file_type().is_dir(),
                    )
                })
                && !crate::path::below(root, entry.path())
                    .and_then(|p| p.to_str())
                    .is_some_and(|p| {
                        exact.contains(p)
                            || ignores.iter().any(|rule| crate::path::rule_covers(rule, p))
                    })
        })
    {
        let entry =
            result.map_err(|error| Error::Message(format!("directory scan failed: {error}")))?;
        if entry.depth() == 0 {
            continue;
        }
        let relative = crate::path::below(root, entry.path())
            .ok_or_else(|| Error::UnsafePath(entry.path().display().to_string()))?;
        if let Some((earlier, first)) = prior
            && entry.file_type().is_file()
            && let Ok(listed) = entry.metadata()
            && let Some(reused) = first.reuse(&earlier.manifest.entries, relative, &listed)
        {
            batch.push(Item::Reused {
                entry: reused.clone(),
                relative: relative.to_owned(),
                listed,
            })?;
            continue;
        }
        let normalized = normalize_relative(relative, false)?;
        if !historical {
            crate::path::validate_capture_path(&normalized)?;
        }
        if entry.file_type().is_symlink() {
            return Err(Error::Symlink(normalized));
        }
        if entry.file_type().is_dir() {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(Error::NonRegular(normalized));
        }
        // A settled file whose stamp is cached is neither opened nor re-read,
        // in either pass: the stability check then compares stat data only.
        // Its bytes are read (and verified) later only if the store lacks them.
        let listed = entry
            .metadata()
            .map_err(|error| Error::Message(format!("directory scan failed: {error}")))?;
        let cached = crate::hash_cache::peek(root, &listed);
        batch.push(Item::File {
            normalized,
            relative: relative.to_owned(),
            listed,
            cached,
        })?;
    }
    Ok(())
}

pub fn changed_paths(before: &Manifest, after: &Manifest) -> Vec<String> {
    classify_changes(before, after)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

pub fn classify_changes(before: &Manifest, after: &Manifest) -> Vec<(String, &'static str)> {
    let sorted = |m: &Manifest| m.entries.is_sorted_by(|a, b| a.path < b.path);
    if sorted(before) && sorted(after) {
        return merge_changes(&before.entries, &after.entries);
    }
    let before: BTreeMap<_, _> = before
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();
    let after: BTreeMap<_, _> = after.entries.iter().map(|e| (e.path.as_str(), e)).collect();
    before
        .keys()
        .chain(after.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|path| match (before.get(path), after.get(path)) {
            (None, Some(_)) => Some((path.to_owned(), "added")),
            (Some(_), None) => Some((path.to_owned(), "removed")),
            (Some(left), Some(right)) if !same(left, right) => Some((path.to_owned(), "changed")),
            _ => None,
        })
        .collect()
}

/// Same bytes, executable flag, and mode where both record one (sizes follow
/// the content identity, as before).
fn same(a: &ManifestEntry, b: &ManifestEntry) -> bool {
    a.blob == b.blob
        && a.executable.unwrap_or(false) == b.executable.unwrap_or(false)
        && crate::modes::same_mode(a.mode, b.mode)
}

/// The same classification for manifests already in strict path order, in
/// one linear pass.
fn merge_changes(before: &[ManifestEntry], after: &[ManifestEntry]) -> Vec<(String, &'static str)> {
    let (mut left, mut right) = (before.iter().peekable(), after.iter().peekable());
    let mut changes = Vec::new();
    loop {
        match (left.peek(), right.peek()) {
            (Some(a), Some(b)) if a.path == b.path => {
                if !same(a, b) {
                    changes.push((a.path.clone(), "changed"));
                }
                left.next();
                right.next();
            }
            (Some(a), Some(b)) if a.path < b.path => {
                changes.push((a.path.clone(), "removed"));
                left.next();
            }
            (Some(a), None) => {
                changes.push((a.path.clone(), "removed"));
                left.next();
            }
            (_, Some(b)) => {
                changes.push((b.path.clone(), "added"));
                right.next();
            }
            (None, None) => return changes,
        }
    }
}

pub fn relative_path(path: &str) -> PathBuf {
    path.split('/').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_skips_prune_like_rules_without_scanning_each_rule() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join("a/.ntv-tmp-dir")).unwrap();
        for p in ["a/keep", "a/.ntv-tmp-x", "a/.ntv-tmp-dir/inner", "b"] {
            std::fs::write(root.join(p), p).unwrap();
        }
        let exact: BTreeSet<String> = ["a/.ntv-tmp-x", "a/.ntv-tmp-dir"]
            .into_iter()
            .map(String::from)
            .collect();
        let by_set = scan_tree_materialization(root, &[], &exact).unwrap();
        let rules: Vec<String> = exact.iter().cloned().collect();
        let by_rule = scan_tree_materialization(root, &rules, &BTreeSet::new()).unwrap();
        let paths: Vec<&str> = by_set
            .manifest
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(paths, ["a/keep", "b"]);
        assert_eq!(by_set.manifest, by_rule.manifest);
    }
}
