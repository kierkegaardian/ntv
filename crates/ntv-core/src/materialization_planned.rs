//! Change-proportional survey for a plan applied by the command that just
//! scanned and planned it under the store lock (undo and redo). Only the
//! planned paths are observed; anything unusual on or above them (a folder,
//! link or other non-file at a planned path, a non-folder ancestor, an
//! ignored path) returns `None` so the caller runs the full-tree survey.
//! Crash replay always uses the full survey.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::model::{ManifestEntry, Materialization};
use crate::path::rule_covers;
use crate::{Error, Result};

/// Files currently at `paths`, or `None` when the full survey must decide.
pub(crate) fn observe(
    plan: &Materialization,
    paths: &[&str],
) -> Result<Option<BTreeMap<String, ManifestEntry>>> {
    if paths.iter().any(|p| {
        plan.ignores
            .iter()
            .any(|r| rule_covers(r, p) || rule_covers(p, r))
    }) {
        return Ok(None);
    }
    let mut folders = BTreeSet::new();
    let mut present = BTreeMap::new();
    for path in paths {
        if !ancestors_are_folders(&plan.root, path, &mut folders)? {
            return Ok(None);
        }
        match file_at(&plan.root, path)? {
            Some(Some(entry)) => {
                present.insert((*path).to_owned(), entry);
            }
            Some(None) => {}
            None => return Ok(None),
        }
    }
    Ok(Some(present))
}

/// Every proper ancestor is a real folder (or the path's tree is absent).
fn ancestors_are_folders(root: &Path, path: &str, known: &mut BTreeSet<String>) -> Result<bool> {
    let mut prefix = String::new();
    let components: Vec<&str> = path.split('/').collect();
    for component in &components[..components.len().saturating_sub(1)] {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(component);
        if known.contains(&prefix) {
            continue;
        }
        match fs::symlink_metadata(root.join(&prefix)) {
            Ok(m) if m.file_type().is_dir() => {
                known.insert(prefix.clone());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// `Some(None)`: nothing there. `Some(Some(file))`: a regular file, read
/// through a no-follow descriptor and fenced. `None`: anything else.
fn file_at(root: &Path, path: &str) -> Result<Option<Option<ManifestEntry>>> {
    use std::os::unix::fs::PermissionsExt;
    let listed = match fs::symlink_metadata(root.join(path)) {
        Ok(m) if m.file_type().is_file() => m,
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(None)),
        Err(_) => return Ok(None),
    };
    crate::path::validate_capture_path(path)?;
    let entry = |blob: String, size: u64, metadata: &fs::Metadata| ManifestEntry {
        path: path.to_owned(),
        blob,
        size,
        executable: Some(metadata.permissions().mode() & 0o111 != 0),
        mode: Some(crate::modes::captured(metadata)),
    };
    if let Some((blob, size)) = crate::hash_cache::get(root, &listed) {
        return Ok(Some(Some(entry(blob, size, &listed))));
    }
    let mut reader =
        crate::streaming::open(root, Path::new(path)).map_err(|_| Error::RecoveryPending)?;
    let before = reader.metadata()?;
    let fence = crate::streaming::Fence {
        file: reader.try_clone()?,
        root: root.into(),
        relative: path.into(),
        before: before.clone(),
    };
    let (blob, size) = crate::streaming::copy(&mut reader, None)?;
    fence.check()?;
    crate::hash_cache::put(root, &before, &blob, size);
    Ok(Some(Some(entry(blob, size, &before))))
}

/// Entries by path.
pub(crate) type Images<'a> = BTreeMap<&'a str, &'a ManifestEntry>;

/// Paths whose image differs between the plan's expected and desired lists
/// (`same` decides), in path order, with each side's entries at those paths
/// only. One merge pass when both lists are in strict path order (as every
/// scan and saved list is), otherwise through maps.
pub(crate) fn changes<'a>(
    plan: &'a Materialization,
    same: fn(Option<&ManifestEntry>, Option<&ManifestEntry>) -> bool,
) -> (Vec<&'a str>, Images<'a>, Images<'a>) {
    let (b, a) = (&plan.expected.entries, &plan.desired.entries);
    let sorted = |v: &[ManifestEntry]| v.windows(2).all(|w| w[0].path < w[1].path);
    let mut changed = Vec::new();
    let (mut before, mut after) = (Images::new(), Images::new());
    if sorted(b) && sorted(a) {
        let (mut i, mut j) = (0, 0);
        while i < b.len() || j < a.len() {
            let (x, y) = match (b.get(i), a.get(j)) {
                (Some(x), Some(y)) if x.path == y.path => (Some(x), Some(y)),
                (Some(x), Some(y)) if x.path < y.path => (Some(x), None),
                (Some(x), None) => (Some(x), None),
                (_, y) => (None, y),
            };
            i += usize::from(x.is_some());
            j += usize::from(y.is_some());
            if !same(x, y) {
                let path = x.or(y).map(|e| e.path.as_str()).unwrap_or_default();
                changed.push(path);
                before.extend(x.map(|e| (path, e)));
                after.extend(y.map(|e| (path, e)));
            }
        }
        return (changed, before, after);
    }
    let all_before: Images<'_> = b.iter().map(|e| (e.path.as_str(), e)).collect();
    let all_after: Images<'_> = a.iter().map(|e| (e.path.as_str(), e)).collect();
    let paths: BTreeSet<&str> = all_before.keys().chain(all_after.keys()).copied().collect();
    for path in paths {
        let (x, y) = (all_before.get(path).copied(), all_after.get(path).copied());
        if !same(x, y) {
            changed.push(path);
            before.extend(x.map(|e| (path, e)));
            after.extend(y.map(|e| (path, e)));
        }
    }
    (changed, before, after)
}

/// A file that comes back (undo, redo) under a path ignored since would be
/// written and then not be seen: such a plan is never started.
pub(crate) fn refuse_hidden(
    plan: &Materialization,
    before: &Images<'_>,
    after: &Images<'_>,
) -> Result<()> {
    for path in after.keys().filter(|p| !before.contains_key(*p)) {
        if let Some(rule) = plan.ignores.iter().find(|r| rule_covers(r, path)) {
            return Err(Error::IgnoredReturns((*path).to_owned(), rule.clone()));
        }
    }
    Ok(())
}

/// Two planned images are the same file (`modes::same_image`).
pub(crate) fn same(a: Option<&ManifestEntry>, b: Option<&ManifestEntry>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => crate::modes::same_image(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// What is on disk (`actual`, observed with its mode) is `image`, with the
/// mode as a restore installs it (`modes::holds`).
pub(crate) fn holds(actual: Option<&ManifestEntry>, image: Option<&ManifestEntry>) -> bool {
    match (actual, image) {
        (Some(a), Some(i)) => crate::modes::holds(a, i),
        (None, None) => true,
        _ => false,
    }
}
