//! Readiness is disclosed only after at least one complete owner binding proof.
use super::projects::{ProjectDirectory, ProjectOverview, ProjectSavedState};
use super::projects_binding::HeldStore;
use super::projects_guard::METADATA_LIMIT;
use super::*;

pub(super) fn inspect(
    store: &mut HeldStore,
    budget: &mut u64,
    remaining: usize,
) -> Result<ProjectOverview> {
    let views = store.watch.directory.child("views", false)?;
    let mut ids = BTreeSet::new();
    // Apply the bound during enumeration, before allocating an unbounded listing.
    for (index, entry) in fs::read_dir(views.anchored())?.enumerate() {
        if index >= 128 {
            return Err(Error::Unavailable);
        }
        let name = entry?.file_name();
        let name = name.to_str().ok_or(Error::Unavailable)?;
        let id = name
            .strip_suffix(".json")
            .and_then(|v| Uuid::parse_str(v).ok());
        if let Some(id) = id.filter(|id| name == format!("{id}.json")) {
            ids.insert(id);
        }
    }
    views.revalidate()?;
    for id in ids {
        if store.bindings.len() >= remaining {
            break;
        }
        if let Ok(binding) = store.binding(id, budget) {
            store.bindings.push(binding);
        }
    }
    if store.bindings.is_empty() {
        return Err(Error::Unavailable);
    }
    store
        .bindings
        .sort_by(|a, b| a.root.directory.path.cmp(&b.root.directory.path));
    let (saved, head, mut code, mut next_action) = if store.watch.present("transaction.json")? {
        (
            None,
            None,
            "RECOVERY_PENDING",
            "an operation was interrupted; run ntv doctor in the owner directory, then ntv admin resume",
        )
    } else {
        match saved(store, budget) {
            Ok((saved, head)) => (
                Some(saved),
                Some(head),
                "READY",
                "use ntv status in a current owner directory for working changes; ntv verify checks saved content",
            ),
            Err(_) => (
                None,
                None,
                "METADATA_UNAVAILABLE",
                "preserve the store and source directories; inspect with ntv doctor and use verified recovery material; never edit .ntv",
            ),
        }
    };
    let owner_directories = store.bindings.iter().map(|binding| {
        let (code, next_action) = if code != "READY" {
            (code, next_action)
        } else if binding.view_version != binding.locator_version || head != Some(binding.view_version) {
            ("STALE_STATE", "preserve unsaved files; use a current owner directory or separately recover into a fresh directory; never edit .ntv")
        } else { ("READY", "this owner directory matches its last save; unsaved files were not checked") };
        ProjectDirectory { directory: binding.root.directory.path.clone(), code, next_action }
    }).collect::<Vec<_>>();
    if code == "READY" && owner_directories.iter().all(|d| d.code == "STALE_STATE") {
        code = "STALE_STATE";
        next_action = "preserve unsaved files; separately recover into a fresh owner directory; never edit .ntv";
    }
    let directory = &owner_directories[0].directory;
    let name = directory
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Unavailable)?
        .to_owned();
    Ok(ProjectOverview {
        name,
        owner_directories,
        saved,
        store: store.watch.directory.path.clone(),
        store_format: store.project.format,
        compatibility: if crate::model::writable_format(store.project.format) {
            "CURRENT"
        } else {
            "UPGRADE_REQUIRED"
        },
        compatibility_next_action: if crate::model::writable_format(store.project.format) {
            "this program supports the history format; each command checks its own permission"
        } else {
            "verify a native backup before a separately chosen ntv upgrade"
        },
        code,
        next_action,
    })
}
pub(super) fn saved(store: &mut HeldStore, budget: &mut u64) -> Result<(ProjectSavedState, u64)> {
    let state: State = store.watch.read("state.json", METADATA_LIMIT, budget)?;
    if state.format != FORMAT_VERSION
        || state.next_operation < 2
        || state.head_version == 0
        || state.transaction_version < state.head_version
    {
        return Err(Error::Unavailable);
    }
    let snapshot: Snapshot = store.watch.read(
        &format!("snapshots/{}.json", state.head),
        METADATA_LIMIT,
        budget,
    )?;
    if snapshot.id != state.head
        || snapshot.format != FORMAT_VERSION
        || snapshot.sequence == 0
        || snapshot.sequence >= state.next_operation
    {
        return Err(Error::Unavailable);
    }
    Store::new(store.watch.directory.path.clone()).object_relative_path(&snapshot.manifest)?;
    Ok((
        ProjectSavedState {
            state: snapshot.sequence,
            time: snapshot.created_at,
            intent: snapshot.intent,
        },
        state.head_version,
    ))
}
