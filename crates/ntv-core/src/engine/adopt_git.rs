use super::{
    adopt_git_parse as parse, adopt_git_process as process, adopt_git_snapshot as snapshot,
    adopt_preview::{AdoptionEntry, PREVIEW_TOTAL_LIMIT},
};
use crate::{Error, Result, setup_paths::SafeDir};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Debug, serde::Serialize)]
pub struct GitFileState {
    pub path: String,
    pub saved: bool,
    pub index_stages: Vec<u8>,
    pub index_differs_from_saved: bool,
    pub intent_to_add: bool,
    pub raw_working_state: &'static str,
    pub ignore_status: &'static str,
}

#[derive(Debug, serde::Serialize)]
pub struct GitInventory {
    pub profile: &'static str,
    pub metadata_blake3: String,
    pub has_saved_state: bool,
    pub files: Vec<GitFileState>,
    pub counts: BTreeMap<&'static str, u64>,
    pub limits: &'static str,
}

pub(super) fn inspect(
    root: &SafeDir,
    entries: &[AdoptionEntry],
    exclusions: &[String],
) -> Result<Option<GitInventory>> {
    if !entries
        .iter()
        .any(|e| e.path == ".git" && e.disposition == "external_metadata")
        || entries.iter().any(|e| e.disposition == "blocked")
    {
        return Ok(None);
    }
    let original = root.child(".git", false)?;
    original.require_owned()?;
    let scratch = snapshot::Scratch::new()?;
    let result = (|| {
        let output = scratch.root.child("metadata", false)?;
        let identity = snapshot::snapshot(&original, Some(&output))?;
        snapshot::configure(&scratch)?;
        ignore_inputs(root, &scratch.root.child("work", false)?, entries)?;
        let result = inventory(&scratch.root.path, entries, exclusions, identity.clone())?;
        if snapshot::snapshot(&original, None)? != identity {
            return Err(Error::StaleView);
        }
        Ok(Some(result))
    })();
    scratch.cleanup()?;
    result
}

fn ignore_inputs(root: &SafeDir, work: &SafeDir, entries: &[AdoptionEntry]) -> Result<()> {
    for e in entries.iter().filter(|e| {
        e.disposition == "capture"
            && Path::new(&e.path)
                .file_name()
                .is_some_and(|n| n == ".gitignore")
    }) {
        let parent = Path::new(&e.path).parent().ok_or(Error::Unavailable)?;
        let mut original = root.path.clone();
        let mut copied = work.path.clone();
        for part in parent.components() {
            original.push(part);
            let at = SafeDir::open(&copied, false)?;
            copied = at
                .child(part.as_os_str().to_str().ok_or(Error::Unavailable)?, true)?
                .path;
        }
        let source = SafeDir::open(&original, false)?;
        let bytes = snapshot::read(
            &source,
            ".gitignore",
            super::adopt_preview::PREVIEW_FILE_LIMIT,
        )?;
        if Some(blake3::hash(&bytes).to_hex().as_str()) != e.blake3.as_deref() {
            return Err(Error::StaleView);
        }
        SafeDir::open(&copied, false)?.write_new(".gitignore", &bytes, false)?;
    }
    Ok(())
}

fn inventory(
    root: &Path,
    entries: &[AdoptionEntry],
    exclusions: &[String],
    identity: String,
) -> Result<GitInventory> {
    let flags = process::run(root, &["ls-files", "-v", "-z"], vec![], &[0])?;
    if parse::records(&flags)?
        .iter()
        .any(|r| r.starts_with(['S', 's']))
    {
        return Err(Error::Integrity(
            "sparse/skip-worktree Git entries require separate planning".into(),
        ));
    }
    let (has_saved_state, saved) = parse::saved(root)?;
    let index = parse::items(
        &process::run(root, &["ls-files", "--stage", "-z"], vec![], &[0])?,
        true,
    )?;
    let intent = parse::intent_to_add(root)?;
    let current: BTreeMap<_, _> = entries.iter().map(|e| (e.path.clone(), e)).collect();
    let boundaries: Vec<_> = entries
        .iter()
        .filter(|e| matches!(e.disposition, "excluded" | "blocked" | "external_metadata"))
        .collect();
    let names: BTreeSet<_> = saved
        .keys()
        .chain(index.keys())
        .chain(current.keys())
        .filter(|p| {
            !exclusions.iter().any(|e| crate::path::rule_covers(e, p))
                && !boundaries
                    .iter()
                    .any(|e| crate::path::rule_covers(&e.path, p))
        })
        .filter(|p| {
            saved.contains_key(*p)
                || index.contains_key(*p)
                || current.get(*p).is_some_and(|e| e.disposition == "capture")
        })
        .cloned()
        .collect();
    if names.len() > 100_000 {
        return Err(Error::Message("Git inventory path limit exceeded".into()));
    }
    let mut untracked = Vec::new();
    for name in &names {
        if !index.contains_key(name)
            && current
                .get(name)
                .is_some_and(|e| e.disposition == "capture")
        {
            untracked.extend_from_slice(name.as_bytes());
            untracked.push(0);
        }
    }
    let ignored = process::run(root, &["check-ignore", "-z", "--stdin"], untracked, &[0, 1])?;
    let ignored: BTreeSet<_> = parse::records(&ignored)?
        .into_iter()
        .map(str::to_owned)
        .collect();
    let ids: BTreeSet<_> = names
        .iter()
        .filter(|n| current.get(*n).is_some_and(|e| e.disposition == "capture"))
        .filter_map(|n| saved.get(n).map(|v| v[0].object.clone()))
        .collect();
    let sizes = parse::sizes(root, &ids)?;
    let mut hashes = BTreeMap::new();
    let mut total = 0;
    let mut files = Vec::new();
    for name in names {
        let old = saved.get(&name);
        let stages = index.get(&name);
        let local = current.get(&name);
        let raw_working_state = match (old, local) {
            (Some(_), Some(e)) if e.disposition == "directory" => "type_changed",
            (None, Some(_)) => "new",
            (_, None) => "missing",
            (Some(old), Some(e)) => {
                let old = &old[0];
                let size = sizes[&old.object];
                let mode_matches = old.mode
                    == if e.executable == Some(true) {
                        "100755"
                    } else {
                        "100644"
                    };
                if e.bytes != Some(size) || !mode_matches {
                    "modified"
                } else {
                    if !hashes.contains_key(&old.object) {
                        total += size;
                        if total > PREVIEW_TOTAL_LIMIT {
                            return Err(Error::Message(
                                "Git saved-content total limit exceeded".into(),
                            ));
                        }
                        hashes.insert(
                            old.object.clone(),
                            process::blob_hash(root, &old.object, size)?,
                        );
                    }
                    if e.blake3.as_ref() == hashes.get(&old.object) {
                        "unchanged"
                    } else {
                        "modified"
                    }
                }
            }
        };
        let ignore_status = if stages.is_some() || local.is_none_or(|e| e.disposition != "capture")
        {
            "not_applicable"
        } else if entries.iter().any(|e| {
            e.disposition == "excluded"
                && Path::new(&e.path)
                    .file_name()
                    .is_some_and(|n| n == ".gitignore")
                && Path::new(&name)
                    .starts_with(Path::new(&e.path).parent().unwrap_or(Path::new("")))
        }) {
            "unknown"
        } else if ignored.contains(&name) {
            "ignored"
        } else {
            "not_ignored"
        };
        files.push(GitFileState {
            path: name.clone(),
            saved: old.is_some(),
            index_stages: stages
                .map(|s| s.iter().map(|e| e.stage).collect())
                .unwrap_or_default(),
            index_differs_from_saved: old != stages,
            intent_to_add: intent.contains(&name),
            raw_working_state,
            ignore_status,
        });
    }
    let mut counts = BTreeMap::new();
    for (key, n) in [
        ("saved", files.iter().filter(|f| f.saved).count()),
        (
            "raw_modified",
            files
                .iter()
                .filter(|f| matches!(f.raw_working_state, "modified" | "type_changed"))
                .count(),
        ),
        (
            "missing",
            files
                .iter()
                .filter(|f| f.raw_working_state == "missing")
                .count(),
        ),
        (
            "index_changed",
            files.iter().filter(|f| f.index_differs_from_saved).count(),
        ),
        (
            "untracked",
            files
                .iter()
                .filter(|f| f.index_stages.is_empty() && f.ignore_status == "not_ignored")
                .count(),
        ),
        (
            "ignored",
            files
                .iter()
                .filter(|f| f.ignore_status == "ignored")
                .count(),
        ),
        (
            "ignore_unknown",
            files
                .iter()
                .filter(|f| f.ignore_status == "unknown")
                .count(),
        ),
    ] {
        counts.insert(key, n as u64);
    }
    Ok(GitInventory {
        profile: "raw-local-v1",
        metadata_blake3: identity,
        has_saved_state,
        files,
        counts,
        limits: "Independent saved/index/raw-working/ignore dimensions, within inspected capture scope. Raw bytes/executable modes, not Git-clean equivalence; no filters, LFS, EOL transforms or user/global/include configuration. Repository-local inspected .gitignore and info/exclude only; excluded ignore inputs yield unknown. Metadata snapshot is inspected, not a full Git history integrity check or import. Excluded working subtrees remain opaque. Private scratch is removed after inspection; source/Git/NTV state is unchanged. Git metadata: 128 MiB/file, 256 MiB total, 100000 entries, depth64; saved content: 128 MiB/file,256 MiB total; buffered command input/output32 MiB, raw blob output streamed under saved-content limits, and per-process deadline30 seconds.",
    })
}
