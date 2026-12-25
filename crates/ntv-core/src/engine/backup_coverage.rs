use super::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct CoveredState {
    pub state: u64,
    pub time: String,
    pub intent: String,
    pub coverage: &'static str,
    pub unavailable_paths: Vec<String>,
    pub archived_paths: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct BackupCoverage {
    pub coverage_version: u32,
    pub current_saved_covered: bool,
    pub states: Vec<CoveredState>,
    pub backup_only_states: Vec<u64>,
    pub unsaved: serde_json::Value,
    pub limits: &'static str,
}

pub(super) fn snapshots(store: &Store) -> Result<BTreeMap<Uuid, Snapshot>> {
    let published_before = store.state()?.next_operation;
    let mut result = BTreeMap::new();
    for path in store.data_files(&store.root.join("snapshots"), false)? {
        let snapshot: Snapshot = serde_json::from_slice(&store.read_bytes(path)?)?;
        if snapshot.sequence < published_before {
            result.insert(snapshot.id, snapshot);
        }
    }
    Ok(result)
}

pub(super) fn available_blobs(store: &Store) -> Result<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    let files = store.bundle_files.as_ref().ok_or(Error::Unavailable)?;
    for path in files.paths().filter(|p| p.starts_with("objects/")) {
        result.insert(files.digest(path)?.to_hex().to_string());
    }
    for path in store.data_files(&store.root.join("retention/packs"), true)? {
        let (pack, _) = crate::archive_pack::decode(&store.read_bytes(path)?)?;
        result.extend(pack.objects.into_keys());
    }
    Ok(result)
}

pub fn backup_coverage(
    from: &Path,
    file: &Path,
    inspect_unsaved: bool,
) -> Result<(BackupCoverage, InspectionGuard)> {
    bundle_validation::validate_input_path(file)?;
    let (store, guard) = owner_inspection::open(from)?;
    let bundle = bundle_validation::load(file, Some(store.project()?.id))?;
    store.verify_data()?;
    let live = snapshots(&store)?;
    let saved = snapshots(&bundle.store)?;
    let available = available_blobs(&bundle.store)?;
    let catalog = bundle.store.retention()?;
    let head = store.state()?.head;
    let mut current_saved_covered = false;
    let mut states = Vec::new();
    for (id, state) in &live {
        let mut unavailable_paths = Vec::new();
        let mut archived_paths = Vec::new();
        let coverage = if let Some(backup_state) = saved.get(id) {
            if serde_json::to_value(state)? != serde_json::to_value(backup_state)? {
                return Err(Error::Integrity(
                    "backup saved identity differs from live history".into(),
                ));
            }
            let manifest = bundle.store.manifest(&state.manifest)?;
            for entry in manifest.entries {
                if !available.contains(&entry.blob) {
                    unavailable_paths.push(entry.path);
                }
            }
            for record in catalog.archives.values() {
                for selected in &record.plan.entries {
                    if selected.state == *id && selected.sequence == state.sequence {
                        match record.disposition {
                            crate::retention::ArchiveDisposition::Archived => {
                                archived_paths.extend(selected.paths.clone())
                            }
                            crate::retention::ArchiveDisposition::Deleted => {
                                unavailable_paths.extend(selected.paths.clone())
                            }
                            crate::retention::ArchiveDisposition::Restored => {}
                        }
                    }
                }
            }
            unavailable_paths.sort();
            unavailable_paths.dedup();
            archived_paths.sort();
            archived_paths.dedup();
            if unavailable_paths.is_empty() {
                "covered"
            } else {
                "partial"
            }
        } else {
            "missing"
        };
        if *id == head {
            current_saved_covered = coverage == "covered";
        }
        states.push(CoveredState {
            state: state.sequence,
            time: state.created_at.clone(),
            intent: state.intent.clone(),
            coverage,
            unavailable_paths,
            archived_paths,
        });
    }
    states.sort_by_key(|s| s.state);
    let mut backup_only_states: Vec<_> = saved
        .iter()
        .filter(|(id, _)| !live.contains_key(id))
        .map(|(_, s)| s.sequence)
        .collect();
    backup_only_states.sort();
    let unsaved = if inspect_unsaved {
        let root = guard.owner_root();
        let policy = store.policy()?;
        let known = super::private::known(store.project()?.id, root, &policy)?;
        let left_out =
            super::private::left_out(root, &policy, &known, || store.snapshot_manifest(head))?;
        let scanned = crate::scan::scan_tree_readonly(root, &left_out)?;
        let changes = classify_changes(&store.snapshot_manifest(head)?, &scanned.manifest);
        serde_json::json!({"status":"inspected","covered":false,"changes": changes.into_iter().map(|(path,kind)|serde_json::json!({"path":path,"kind":kind})).collect::<Vec<_>>()})
    } else {
        serde_json::json!({"status":"not_inspected","covered":false})
    };
    guard.revalidate()?;
    Ok((
        BackupCoverage {
            coverage_version: 1,
            current_saved_covered,
            states,
            backup_only_states,
            unsaved,
            limits: "Exact saved identities and recoverable content in this supplied bundle, including embedded archives. This is not backup scheduling or off-device availability proof. Unsaved bytes are outside native backup coverage; optional scan is a point-in-time owner-directory observation, excludes configured ignores, and does not scan work directories.",
        },
        guard,
    ))
}
