use super::*;

fn map(m: &Manifest) -> BTreeMap<String, ManifestEntry> {
    m.entries
        .iter()
        .map(|e| {
            (e.path.clone(), {
                let mut entry = e.clone();
                entry.executable = Some(entry.executable.unwrap_or(false));
                entry
            })
        })
        .collect()
}

/// Same file (or both absent); a missing mode is older history and matches.
fn same(a: Option<&ManifestEntry>, b: Option<&ManifestEntry>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.path == b.path && crate::modes::same_image(a, b),
        (None, None) => true,
        _ => false,
    }
}

#[path = "merge_permissions.rs"]
mod permissions;
use permissions::conflict_reason;
pub(super) use permissions::same_permissions;

fn conflict(
    path: &str,
    base: Vec<ManifestEntry>,
    project: Vec<ManifestEntry>,
    work: Vec<ManifestEntry>,
    reason: &str,
    intents: (&str, &str),
) -> Conflict {
    Conflict {
        path: path.into(),
        base_blob: base.first().map(|e| e.blob.clone()),
        project_blob: project.first().map(|e| e.blob.clone()),
        work_blob: work.first().map(|e| e.blob.clone()),
        project_intent: intents.0.into(),
        work_intent: intents.1.into(),
        resolution: None,
        reason: reason.into(),
        base_entries: base,
        project_entries: project,
        work_entries: work,
    }
}

fn select(c: &Conflict, resolutions: Option<&[Conflict]>) -> Result<Option<Vec<ManifestEntry>>> {
    let Some(saved) = resolutions.and_then(|v| v.iter().find(|r| r.path == c.path)) else {
        return Ok(None);
    };
    if saved.base_entries != c.base_entries
        || saved.project_entries != c.project_entries
        || saved.work_entries != c.work_entries
    {
        return Ok(None);
    }
    Ok(match &saved.resolution {
        None => None,
        Some(ConflictResolution::Project) => Some(c.project_entries.clone()),
        Some(ConflictResolution::Work) => Some(c.work_entries.clone()),
        Some(ConflictResolution::Delete) => Some(Vec::new()),
        Some(ConflictResolution::Content {
            blob,
            size,
            executable,
        }) => {
            if c.reason == "namespace" {
                return Err(Error::Message(
                    "choose a complete side for this namespace conflict".into(),
                ));
            }
            Some(vec![ManifestEntry {
                path: c.path.clone(),
                blob: blob.clone(),
                size: *size,
                executable: Some(*executable),
                mode: None,
            }])
        }
    })
}

pub(super) fn merge_manifests(
    store: &Store,
    base: &Manifest,
    project: &Manifest,
    work: &Manifest,
    resolved: Option<&[Conflict]>,
    project_intent: &str,
    work_intent: &str,
) -> Result<(Manifest, Vec<Conflict>)> {
    for m in [base, project, work] {
        crate::path::validate_manifest(m)?;
    }
    let (base, project, work) = (map(base), map(project), map(work));
    let paths: BTreeSet<_> = base
        .keys()
        .chain(project.keys())
        .chain(work.keys())
        .cloned()
        .collect();
    let mut merged = BTreeMap::new();
    let mut conflicts = Vec::new();
    for path in paths {
        let (b, p, w) = (base.get(&path), project.get(&path), work.get(&path));
        let chosen = if same(p, b) {
            Some(w.cloned().into_iter().collect())
        } else if same(w, b) || same(p, w) {
            Some(p.cloned().into_iter().collect())
        } else {
            let (automatic, reason) = merge_entry(store, b, p, w)?;
            if let Some(entry) = automatic {
                Some(vec![entry])
            } else {
                let c = conflict(
                    &path,
                    b.cloned().into_iter().collect(),
                    p.cloned().into_iter().collect(),
                    w.cloned().into_iter().collect(),
                    reason,
                    (project_intent, work_intent),
                );
                match select(&c, resolved)? {
                    Some(entries) => Some(entries),
                    None => {
                        conflicts.push(c);
                        None
                    }
                }
            }
        };
        if let Some(entries) = chosen {
            for e in entries {
                merged.insert(e.path.clone(), e);
            }
        }
    }
    let mut candidates = merged.clone();
    for c in &conflicts {
        for e in c.project_entries.iter().chain(&c.work_entries) {
            candidates.insert(e.path.clone(), {
                let mut entry = e.clone();
                entry.executable = Some(entry.executable.unwrap_or(false));
                entry
            });
        }
    }
    let groups = namespace_groups(candidates.keys());
    for root in groups {
        let covers = |p: &str| crate::path::rule_covers(&root.to_lowercase(), &p.to_lowercase());
        merged.retain(|p, _| !covers(p));
        conflicts.retain(|c| !covers(&c.path));
        let scope = |m: &BTreeMap<String, ManifestEntry>| {
            m.values().filter(|e| covers(&e.path)).cloned().collect()
        };
        let c = conflict(
            &root,
            scope(&base),
            scope(&project),
            scope(&work),
            "namespace",
            (project_intent, work_intent),
        );
        match select(&c, resolved)? {
            Some(entries) => {
                for e in entries {
                    merged.insert(e.path.clone(), e);
                }
            }
            None => conflicts.push(c),
        }
    }
    let manifest = Manifest {
        format: crate::model::MANIFEST_FORMAT_VERSION,
        entries: merged.into_values().collect(),
    };
    crate::path::validate_manifest(&manifest)?;
    conflicts.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((manifest, conflicts))
}

fn namespace_groups<'a>(paths: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut names = BTreeMap::<String, String>::new();
    let mut files = BTreeSet::new();
    let mut groups = BTreeSet::new();
    for path in paths {
        let components: Vec<_> = path.split('/').collect();
        for index in 0..components.len() {
            let name = components[..=index].join("/");
            let key = name.to_lowercase();
            if let Some(previous) = names.get(&key) {
                if previous != &name {
                    groups.insert(previous.clone());
                }
            } else {
                names.insert(key.clone(), name.clone());
            }
            if index + 1 < components.len() && files.contains(&key) {
                groups.insert(name);
            }
        }
        files.insert(path.to_lowercase());
    }
    // A later shorter name can be a file above an earlier subtree.
    for file in &files {
        let prefix = format!("{file}/");
        if names
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(p, _)| p.starts_with(&prefix))
        {
            groups.insert(names[file].clone());
        }
    }
    let mut result: Vec<String> = Vec::new();
    for root in groups {
        if !result
            .iter()
            .any(|r| crate::path::rule_covers(&r.to_lowercase(), &root.to_lowercase()))
        {
            result.push(root);
        }
    }
    result
}

/// Longest file compared line by line; anything longer is not even read.
pub(super) const TEXT_LIMIT: u64 = 1024 * 1024;

/// The changes between two contents as a text patch, or why there is none.
/// `sizes` are theirs, and `read` returns the first or the second one.
pub(super) fn text_patch(
    sizes: [u64; 2],
    read: impl Fn(usize) -> Result<Vec<u8>>,
) -> Result<(Option<String>, Option<String>)> {
    let none = || Ok((None, Some("binary_or_text_limit".into())));
    if sizes.iter().any(|size| *size > TEXT_LIMIT) {
        return none();
    }
    let (a, b) = (read(0)?, read(1)?);
    if !text_eligible(&a) || !text_eligible(&b) {
        return none();
    }
    let text =
        |bytes| std::str::from_utf8(bytes).map_err(|_| Error::Integrity("invalid text".into()));
    Ok((
        Some(diffy::create_patch(text(&a)?, text(&b)?).to_string()),
        None,
    ))
}

pub(super) fn text_eligible(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= TEXT_LIMIT
        && !bytes.contains(&0)
        && std::str::from_utf8(bytes).is_ok()
        && bytes.split_inclusive(|b| *b == b'\n').count() <= 20_000
}

fn merge_entry(
    store: &Store,
    b: Option<&ManifestEntry>,
    p: Option<&ManifestEntry>,
    w: Option<&ManifestEntry>,
) -> Result<(Option<ManifestEntry>, &'static str)> {
    let (Some(b), Some(p), Some(w)) = (b, p, w) else {
        return Ok((None, "add_delete_overlap"));
    };
    let (executable, mode) = if same_permissions(p, b) {
        (w.executable, w.mode)
    } else if same_permissions(w, b) || same_permissions(p, w) {
        (p.executable, p.mode)
    } else {
        return Ok((None, conflict_reason(p, w)));
    };
    let blob = if p.blob == b.blob {
        Some((w.blob.clone(), w.size))
    } else if w.blob == b.blob || p.blob == w.blob {
        Some((p.blob.clone(), p.size))
    } else if [b, p, w].iter().any(|e| e.size > TEXT_LIMIT) {
        return Ok((None, "binary_or_text_limit"));
    } else {
        let (bb, pp, ww) = (
            store.blob(&b.blob)?,
            store.blob(&p.blob)?,
            store.blob(&w.blob)?,
        );
        if ![&bb, &pp, &ww].iter().all(|v| text_eligible(v)) {
            return Ok((None, "binary_or_text_limit"));
        }
        match diffy::merge_bytes(&bb, &pp, &ww) {
            Ok(bytes) => {
                let digest = blake3::hash(&bytes).to_hex().to_string();
                if !store.plan_only.get() {
                    store.install_blob(&digest, &bytes)?;
                }
                Some((digest, bytes.len() as u64))
            }
            Err(_) => None,
        }
    };
    Ok((
        blob.map(|(blob, size)| ManifestEntry {
            path: p.path.clone(),
            blob,
            size,
            executable,
            mode,
        }),
        "content",
    ))
}

#[cfg(test)]
#[path = "merge_mode_tests.rs"]
mod mode_tests;
