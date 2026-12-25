use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::error::{Error, Result};
use crate::model::{Manifest, ManifestEntry, Materialization};
use crate::path::{rule_covers, validate_manifest};
use crate::store::Store;

use crate::materialization_planned::{holds, same};

fn entries(manifest: &Manifest) -> BTreeMap<&str, &ManifestEntry> {
    manifest
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect()
}

fn temporary(plan: &Materialization, path: &str) -> String {
    let basename = format!(
        ".ntv-tmp-{}-{}",
        plan.id,
        &blake3::hash(path.as_bytes()).to_hex()[..12]
    );
    Path::new(path)
        .parent()
        .unwrap_or(Path::new(""))
        .join(basename)
        .to_string_lossy()
        .into_owned()
}

/// Paths this plan cannot settle without touching an unexpected file: ones that
/// match neither image, and planned files obstructed by unsaved entries.
struct Survey<'a> {
    before: BTreeMap<&'a str, &'a ManifestEntry>,
    after: BTreeMap<&'a str, &'a ManifestEntry>,
    changed: Vec<&'a str>,
    present: BTreeMap<String, ManifestEntry>,
    divergent: BTreeSet<String>,
    /// Only the changed paths were observed (`materialization_planned`).
    planned: bool,
}

/// `verify` re-checks every stored image first; read-only reporting skips it.
/// `planned` (the command that planned it, under the same lock) observes only
/// the changed paths when `materialization_planned` can; replay never does.
fn survey<'a>(
    store: &Store,
    plan: &'a Materialization,
    verify: bool,
    planned: bool,
) -> Result<Survey<'a>> {
    validate_manifest(&plan.expected)?;
    validate_manifest(&plan.desired)?;
    match plan.namespace_protocol {
        Some(1) => crate::path::validate_live_manifest(&plan.desired)?,
        Some(2) | None => {}
        _ => return Err(Error::RecoveryPending),
    }
    let (changed, before, after) = crate::materialization_planned::changes(plan, same);
    if verify {
        // Only images at changed paths are ever compared or written; content
        // the plan leaves alone is not re-hashed.
        for path in &changed {
            for entry in [before.get(path), after.get(path)].into_iter().flatten() {
                if store.checked_blob_size(&entry.blob)? != entry.size {
                    return Err(Error::Integrity(
                        "materialization content size mismatch".into(),
                    ));
                }
            }
        }
    }
    let observed = if planned {
        crate::materialization_planned::observe(plan, &changed)?
    } else {
        None
    };
    if let Some(present) = observed {
        // Only the changed paths are observed, so their images suffice.
        let divergent = changed
            .iter()
            .filter(|p| {
                let value = present.get(**p);
                !holds(value, before.get(*p).copied()) && !holds(value, after.get(*p).copied())
            })
            .map(|p| p.to_string())
            .collect();
        return Ok(Survey {
            before,
            after,
            changed,
            present,
            divergent,
            planned: true,
        });
    }
    // The whole tree is compared against every expected and desired image.
    let (before, after) = (entries(&plan.expected), entries(&plan.desired));
    // Only this journal's exact named temporaries are omitted and cleaned up.
    let temporaries: BTreeSet<String> = changed.iter().map(|p| temporary(plan, p)).collect();
    let current = crate::scan::scan_tree_materialization(&plan.root, &plan.ignores, &temporaries)
        .map_err(|_| Error::RecoveryPending)?;
    let present: BTreeMap<_, _> = current
        .manifest
        .entries
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let divergent = before
        .keys()
        .chain(after.keys())
        .map(|p| p.to_string())
        .chain(present.keys().cloned())
        .filter(|path| {
            let value = present.get(path);
            !holds(value, before.get(path.as_str()).copied())
                && !holds(value, after.get(path.as_str()).copied())
        })
        .collect();
    Ok(Survey {
        before,
        after,
        changed,
        present,
        divergent,
        planned: false,
    })
}

impl Survey<'_> {
    fn obstructed(&self, plan: &Materialization, held: &BTreeSet<String>) -> Result<Vec<String>> {
        obstructed(plan, &self.changed, &self.after, held)
    }
}

/// Planned files whose destination holds something this plan will not
/// remove: an ignored path, or a directory with unsaved entries such as a
/// nested `.git`. Checked before any change so nothing is half-pruned.
fn obstructed(
    plan: &Materialization,
    changed: &[&str],
    after: &BTreeMap<&str, &ManifestEntry>,
    held: &BTreeSet<String>,
) -> Result<Vec<String>> {
    let removed: BTreeSet<&str> = changed
        .iter()
        .copied()
        .filter(|p| !after.contains_key(p) && !held.contains(*p))
        .collect();
    let mut found = Vec::new();
    for path in changed {
        if !after.contains_key(path) || held.contains(*path) {
            continue;
        }
        let ignored = plan.ignores.iter().any(|rule| {
            (rule_covers(rule, path) || rule_covers(path, rule)) && plan.root.join(rule).exists()
        });
        if ignored || unremovable(&plan.root, Path::new(path), &removed)? {
            found.push(path.to_string());
        }
    }
    Ok(found)
}

/// Cheap pre-journal refusal (metadata only, no hashing): an obstructed plan
/// fails `IgnoredCollision` before any journal exists, so nothing is left pending.
pub(crate) fn precheck(plan: &Materialization) -> Result<()> {
    validate_manifest(&plan.expected)?;
    validate_manifest(&plan.desired)?;
    let (changed, before, after) = crate::materialization_planned::changes(plan, same);
    crate::materialization_planned::refuse_hidden(plan, &before, &after)?;
    if obstructed(plan, &changed, &after, &BTreeSet::new())?.is_empty() {
        Ok(())
    } else {
        Err(Error::IgnoredCollision)
    }
}

/// True if `relative` is a directory holding any entry other than empty
/// directories and files this plan removes.
/// Anything that cannot be inspected counts as an obstruction.
fn unremovable(root: &Path, relative: &Path, removed: &BTreeSet<&str>) -> Result<bool> {
    match fs::symlink_metadata(root.join(relative)) {
        Ok(meta) if meta.is_dir() => {}
        _ => return Ok(false),
    }
    let Ok(children) = fs::read_dir(root.join(relative)) else {
        return Ok(true);
    };
    for child in children {
        let Ok(child) = child else { return Ok(true) };
        let child = relative.join(child.file_name());
        let Ok(meta) = fs::symlink_metadata(root.join(&child)) else {
            return Ok(true);
        };
        if meta.is_dir() {
            if unremovable(root, &child, removed)? {
                return Ok(true);
            }
        } else if !child.to_str().is_some_and(|c| removed.contains(c)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn covers(held: &BTreeSet<String>, path: &str) -> bool {
    held.iter()
        .any(|k| k == path || rule_covers(k, path) || rule_covers(path, k))
}

/// Paths that block this plan, relative to its root. Read-only.
pub(crate) fn blockers(store: &Store, plan: &Materialization) -> Result<Vec<String>> {
    let survey = survey(store, plan, false, false)?;
    let mut found: BTreeSet<String> = survey.divergent.clone();
    found.extend(survey.obstructed(plan, &survey.divergent)?);
    Ok(found.into_iter().collect())
}

/// Applies the plan. When `keep` is set (owner views only), blocking paths and
/// everything above or below them are left exactly as found and returned; they
/// then appear as unsaved changes against the new saved state.
pub(crate) fn apply(store: &Store, plan: &Materialization, keep: bool) -> Result<Vec<String>> {
    let keep = keep && plan.locator.store_path.is_some();
    let planned = store.planned_materialization.get();
    if planned {
        // Interrupted folders belong to earlier journals, recovered before
        // this one was planned; only the planned paths are created now.
        let (changed, _, _) = crate::materialization_planned::changes(plan, same);
        repair_interrupted_dirs(plan, changed.into_iter())?;
    } else {
        repair_interrupted_dirs(plan, plan.desired.entries.iter().map(|e| e.path.as_str()))?;
    }
    let survey = survey(store, plan, true, planned)?;
    let Survey {
        before,
        after,
        changed,
        present,
        divergent,
        planned,
    } = &survey;
    if !divergent.is_empty() && !keep {
        return Err(Error::RecoveryPending);
    }
    let mut held = divergent.clone();
    for path in changed {
        if let Some(entry) = after.get(path) {
            crate::materialization_temps::cleanup(
                store,
                plan,
                Path::new(&temporary(plan, path)),
                entry,
                before.get(path).copied(),
            )?;
        } else {
            crate::materialization_remove::settle(
                store,
                plan,
                path,
                before.get(path).copied(),
                &temporary(plan, path),
            )?;
        }
    }
    let obstructed = survey.obstructed(plan, &held)?;
    if !obstructed.is_empty() && !keep {
        return Err(Error::IgnoredCollision);
    }
    held.extend(obstructed);
    let changed: Vec<&str> = changed
        .iter()
        .copied()
        .filter(|p| !covers(&held, p))
        .collect();
    for path in &changed {
        if !after.contains_key(path) && plan.root.join(path).is_file() {
            let fence = recheck(
                plan,
                path,
                before.get(path).copied(),
                after.get(path).copied(),
            )?;
            crate::materialization_remove::remove(
                plan,
                path,
                before.get(path).copied(),
                fence,
                &temporary(plan, path),
            )?;
            crate::fault::point("materialize_removed")?;
        }
    }
    for path in &changed {
        let Some(entry) = after.get(path) else {
            continue;
        };
        // Replacing a directory is permitted only after its planned files have
        // been removed; recursively prune empty directories, never their files
        // (anchored, never following a link).
        crate::materialization_prune::prune_folder(&plan.root, path)?;
        if holds(present.get(*path), Some(entry)) {
            continue;
        }
        let present = recheck(plan, path, before.get(path).copied(), Some(entry))?;
        write_named(
            store,
            plan,
            entry,
            before.get(path).copied(),
            present,
            &temporary(plan, path),
        )?;
        crate::fault::point("materialize_written")?;
    }
    if *planned && let Some(now) = crate::materialization_planned::observe(plan, &changed)? {
        // The planned paths now hold exactly their desired images.
        if changed
            .iter()
            .any(|p| !holds(now.get(*p), after.get(p).copied()))
        {
            return Err(Error::RecoveryPending);
        }
        return Ok(held.into_iter().collect());
    }
    let final_scan =
        crate::scan::scan_tree_materialization(&plan.root, &plan.ignores, &BTreeSet::new())?;
    let final_entries: BTreeMap<_, _> = entries(&final_scan.manifest)
        .into_iter()
        .filter(|(p, _)| !covers(&held, p))
        .collect();
    let expected: BTreeMap<_, _> = after.iter().filter(|(p, _)| !covers(&held, p)).collect();
    if final_entries.len() != expected.len()
        || expected
            .iter()
            .any(|(p, e)| !holds(final_entries.get(**p).copied(), Some(e)))
    {
        return Err(Error::RecoveryPending);
    }
    Ok(held.into_iter().collect())
}

/// An earlier attempt killed right after `mkdir` can leave an empty directory
/// without owner search (restrictive umask), which would make every scan of
/// the tree fail. Repair only owned, empty directories on planned paths.
fn repair_interrupted_dirs<'a>(
    plan: &Materialization,
    paths: impl Iterator<Item = &'a str>,
) -> Result<()> {
    use crate::fsutil::{open_path_dir, repair_empty_remnant_at};
    // Lookups are anchored on held no-follow handles from the root down, so
    // a component swapped for a symlink is never followed out of the tree.
    let Ok(root) = open_path_dir(None, plan.root.as_os_str()) else {
        return Ok(());
    };
    let mut handles: BTreeMap<std::path::PathBuf, fs::File> = BTreeMap::new();
    for path in paths {
        let mut prefix = std::path::PathBuf::new();
        for component in Path::new(path)
            .parent()
            .into_iter()
            .flat_map(Path::components)
        {
            let name = component.as_os_str();
            let child = prefix.join(name);
            if !handles.contains_key(&child) {
                let parent = handles.get(&prefix).unwrap_or(&root);
                repair_empty_remnant_at(parent, name)?;
                let Ok(handle) = open_path_dir(Some(parent), name) else {
                    break;
                };
                handles.insert(child.clone(), handle);
            }
            prefix = child;
        }
    }
    Ok(())
}

/// `present` is the full mode of the file being replaced (as `recheck` saw
/// it), or `None` when the destination is absent.
fn write_named(
    store: &Store,
    plan: &Materialization,
    entry: &ManifestEntry,
    before: Option<&ManifestEntry>,
    present: Option<u32>,
    temp: &str,
) -> Result<()> {
    let (mut reader, size) = store.verified_reader(&entry.blob)?;
    if size != entry.size {
        return Err(Error::Integrity("materialization size mismatch".into()));
    }
    // The destination may change while content streams in. Replacement
    // re-verifies the displaced file, and creation never overwrites one. A
    // permission change since `recheck` is a divergence too: the file is put
    // back as the user left it.
    let accept = |file: &mut fs::File, metadata: &fs::Metadata| -> Result<bool> {
        let actual = observed(&entry.path, file, metadata)?;
        Ok(
            (holds(Some(&actual), before) || holds(Some(&actual), Some(entry)))
                && actual.mode == present,
        )
    };
    let replace = if present.is_some() {
        crate::fsinstall::Replace::Verified(&accept)
    } else {
        crate::fsinstall::Replace::Never
    };
    crate::fsutil::secure_install_stream(
        &plan.root,
        Path::new(&entry.path),
        Path::new(temp),
        reader.as_mut(),
        crate::fsinstall::InstallOptions {
            custody: Some(crate::temporary_custody::Binding {
                store,
                plan,
                path: temp,
            }),
            digest: &entry.blob,
            size: Some(entry.size),
            fence: None,
            replace,
            mode: crate::modes::install_mode(entry),
        },
    )
    .map_err(|error| match error {
        Error::Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Error::RecoveryPending,
        other => other,
    })
}

fn observed(path: &str, file: &mut fs::File, metadata: &fs::Metadata) -> Result<ManifestEntry> {
    use std::os::unix::fs::PermissionsExt;
    let (blob, size) = crate::streaming::copy(file, None)?;
    Ok(ManifestEntry {
        path: path.into(),
        blob,
        size,
        executable: Some(metadata.permissions().mode() & 0o111 != 0),
        mode: Some(crate::modes::captured(metadata)),
    })
}

/// The file at `path` is still `before` or `after`; returns its mode, or
/// `None` when the path is absent.
fn recheck(
    plan: &Materialization,
    path: &str,
    before: Option<&ManifestEntry>,
    after: Option<&ManifestEntry>,
) -> Result<Option<u32>> {
    crate::fault::point("before_file_change")?;
    let file = plan.root.join(path);
    let actual = match fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => {
            let mut reader = crate::streaming::open(&plan.root, Path::new(path))?;
            let before = reader.metadata()?;
            let fence = crate::streaming::Fence {
                file: reader.try_clone()?,
                root: plan.root.clone(),
                relative: path.into(),
                before: before.clone(),
            };
            let actual = observed(path, &mut reader, &before)?;
            fence.check()?;
            Some(actual)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => return Err(Error::RecoveryPending),
    };
    if !holds(actual.as_ref(), before) && !holds(actual.as_ref(), after) {
        return Err(Error::RecoveryPending);
    }
    Ok(actual.and_then(|a| a.mode))
}
