//! `ntv sync get`: a project from a sync folder, as a new folder and history
//! store on this computer.
use super::bootstrap::{Bootstrap, bootstrap_lock, finish_bootstrap, refuse_inside_project};
use super::setup_overlap::{refuse_overlap, setup_lock};
use super::sync::{position_after, read_new};
use super::sync_incoming::Incoming;
use super::sync_pending::{
    PendingGet, forget_others, give_up, pending, record_path, refuse_known, settle_others,
};
use super::*;
use crate::fsutil::warn;
use crate::setup_paths::SafeDir;
use crate::sync::{Pack, Settings, SyncFiles, SyncPlace};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyncGetResult {
    pub place: String,
    pub directory: PathBuf,
    pub saves: usize,
    pub files: usize,
    pub newest: Option<SyncedSave>,
    /// An interrupted earlier run was finished; the folder was not read again.
    pub resumed: bool,
}

/// Where the project goes, as the file system reads it, so every check is
/// about the folder that will really be written.
fn checked_destination(place: &SyncPlace, destination: &Path) -> Result<PathBuf> {
    let named = std::env::current_dir()?.join(destination);
    if fs::symlink_metadata(&named).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::Symlink(named.display().to_string()));
    }
    let from = Path::new("/");
    let root = crate::setup_paths::resolved(from, &named);
    // A shell in it would be left in the folder that was there before.
    if crate::setup_paths::resolved(from, &std::env::current_dir()?) == root {
        return Err(Error::Message(
            "you are in that folder, and it would be replaced; name a new one, or run this from another folder"
                .into(),
        ));
    }
    let mut histories = vec![data_root()?];
    histories.extend(read_registry()?.projects.into_values());
    if histories
        .iter()
        .map(|h| crate::setup_paths::resolved(from, h))
        .any(|h| root.starts_with(&h) || h.starts_with(&root))
    {
        return Err(Error::Message(
            "choose a new folder outside NTV's own data and history".into(),
        ));
    }
    place.require_outside(&[&root, &data_root()?])?;
    Ok(root)
}

pub fn sync_get(place: &SyncPlace, destination: &Path) -> Result<SyncGetResult> {
    sync_get_as(place, destination, None)
}

/// As `name` on the team, or else under this computer's user name.
pub fn sync_get_as(
    place: &SyncPlace,
    destination: &Path,
    name: Option<&str>,
) -> Result<SyncGetResult> {
    let name = match name {
        Some(name) if valid_principal(name) => name.to_owned(),
        Some(_) => {
            return Err(Error::Message(
                "a name has only letters, digits, - _ and ., and at most 64 of them".into(),
            ));
        }
        None => super::locations::owner_name(),
    };
    let root = checked_destination(place, destination)?;
    // Recorded before anything is published, as `ntv start` does: repeating
    // an interrupted run finishes it, even without the folder.
    let record_path = record_path(&root)?;
    let _bootstrap_lock = bootstrap_lock(&record_path)?;
    let (files, mut record, resumed) = match pending(&record_path, place)? {
        Some(record) => (SyncFiles::open(record.locator.project_id)?, record, true),
        None => {
            refuse_inside_project(&root)?;
            let (files, record) = fetch(place, (&root, &name), &record_path)?;
            (files, record, false)
        }
    };
    let project = record.locator.project_id;
    refuse_known(project, record.store_identity)?;
    // Files left beside it would be in the way of a project around it.
    let give_up = |_: &Error| give_up(&record_path, &record);
    // Nobody else sets up a folder from here on, so what is seen now holds.
    let _setup_lock = setup_lock().inspect_err(give_up)?;
    refuse_inside_project(&root)
        .and_then(|()| refuse_overlap(&root))
        .inspect_err(give_up)?;
    // Once it has its locator, the project may already sync elsewhere.
    if files.load()?.is_none() && fs::symlink_metadata(root.join(".ntv")).is_err() {
        files.save(&Settings::new(place.clone()))?;
    }
    finish_bootstrap(&record_path, &mut record)?;
    if let Err(e) = forget_others(project) {
        warn(format_args!(
            "another unfinished ntv sync get was left: {e}"
        ));
    }
    let got = record.get.ok_or(Error::InvalidLocator)?.result;
    Ok(SyncGetResult { resumed, ..got })
}

/// Reads the whole project and gets everything ready for `root`.
fn fetch(
    place: &SyncPlace,
    to: (&Path, &str),
    record_path: &Path,
) -> Result<(SyncFiles, Bootstrap)> {
    let latest = place.latest(None)?.ok_or_else(|| {
        Error::Message(format!(
            "nothing has been synced to {} yet; run ntv sync --to there from the project first",
            place.label()
        ))
    })?;
    let packs = read_new(place, None, latest.number, None)?;
    let project = packs.first().ok_or(Error::Unavailable)?.header.project.id;
    let files = SyncFiles::open(project)?;
    refuse_known(project, None)?;
    settle_others(project)?;
    let record = prepare(place, to, &packs, &files, record_path)?;
    Ok((files, record))
}

/// Writes the history beside the other ones and the files beside `root`,
/// then the record that says how to publish both.
fn prepare(
    place: &SyncPlace,
    (root, name): (&Path, &str),
    packs: &[Pack],
    files: &SyncFiles,
    record_path: &Path,
) -> Result<Bootstrap> {
    let project = packs.first().ok_or(Error::Unavailable)?.header.project.id;
    let stores = SafeDir::open(&data_root()?.join("stores"), true)?;
    stores.require_owned()?;
    let store = stores.path.join(project.to_string());
    if fs::symlink_metadata(&store).is_ok() {
        return Err(Error::StoreNotEmpty(store));
    }
    // Opened without following links: what was checked is what is used.
    let empty = SafeDir::open(root, true)?;
    empty.require_owned()?;
    if empty_destination(root)? != root {
        return Err(Error::StaleView);
    }
    let parent = root.parent().ok_or(Error::Unavailable)?;
    if SafeDir::open(parent, false)?.identity()?.0 != empty.identity()?.0 {
        return Err(Error::Message(
            "that folder is a disk of its own; choose a new folder inside it".into(),
        ));
    }
    // A name no save ever includes, should a project start around it now.
    let output = parent.join(format!(".ntv-tmp-{}", Uuid::new_v4()));
    let temporary = stores.path.join(format!(".ntv-sync-{}", Uuid::new_v4()));
    let staged = Store::new(temporary.clone());
    let write = || -> Result<Bootstrap> {
        let locator = build(&staged, &store, (root, name), packs)?;
        let head = staged.snapshot_manifest(staged.state()?.head)?;
        materialize_new(&staged, &head, &output, false)?;
        sync_dir(&temporary)?;
        let mut settings = Settings::new(place.clone());
        settings.position = position_after(None, packs);
        files.save(&settings)?;
        crate::fault::point("sync_get_built")?;
        let identity = |path: &Path| SafeDir::open(path, false)?.identity();
        let record = Bootstrap {
            adoption: None,
            root_identity: Some(identity(&output)?),
            store_parent_identity: Some(stores.identity()?),
            data_identity: Some(identity(&data_root()?)?),
            store_identity: Some(identity(&temporary)?),
            exclusions: staged.policy()?.ignores,
            root: root.to_owned(),
            get: Some(PendingGet {
                place: place.clone(),
                output: output.clone(),
                result: result(place, root, &staged)?,
            }),
            temporary: temporary.clone(),
            store: store.clone(),
            locator,
            fingerprint: blake3::hash(&serde_json::to_vec(&("sync-get", root, project))?)
                .to_hex()
                .to_string(),
            complete: false,
        };
        atomic_write(record_path, &serde_json::to_vec_pretty(&record)?, 0o600)?;
        crate::fault::point("sync_get_recorded")?;
        Ok(record)
    };
    write().inspect_err(|_| {
        // Not recorded, so nothing would ever use them.
        let record = fs::read(record_path).unwrap_or_default();
        let record = serde_json::from_slice::<Bootstrap>(&record);
        if !record.is_ok_and(|r| r.temporary == temporary) {
            for unfinished in [&temporary, &output] {
                if let Err(e) = fs::remove_dir_all(unfinished)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    warn(format_args!("{} was left: {e}", unfinished.display()));
                }
            }
        }
    })
}

fn result(place: &SyncPlace, directory: &Path, store: &Store) -> Result<SyncGetResult> {
    let head = store.snapshot(store.state()?.head)?;
    let manifest = store.manifest(&head.manifest)?;
    let operation: Operation = store.read_json(format!("operations/{:020}.json", head.sequence))?;
    Ok(SyncGetResult {
        place: place.label(),
        directory: directory.to_owned(),
        saves: store.main_lineage()?.len(),
        files: manifest.entries.len(),
        newest: Some(SyncedSave {
            number: head.sequence,
            time: head.created_at,
            intent: head.intent,
            by: head.actor,
            changed: operation.affected_paths.len(),
        }),
        resumed: false,
    })
}

/// A complete store in the new directory `store`, to be moved to
/// `store_path` and linked from `root`. Fully verified before it is used.
fn build(
    store: &Store,
    store_path: &Path,
    (root, name): (&Path, &str),
    packs: &[Pack],
) -> Result<Locator> {
    let first = &packs.first().ok_or(Error::Unavailable)?.header;
    let position = position_after(None, packs).ok_or(Error::Unavailable)?;
    // The newest format any of them was written with.
    let format = packs.iter().map(|p| p.header.store_format).max();
    let format = format.ok_or(Error::Unavailable)?;
    store.create_layout()?;
    let project = Project {
        historical_work_roots: false,
        instance_id: Some(Uuid::new_v4()),
        format,
        id: first.project.id,
        owner: name.to_owned(),
        shared_owner: Some(first.project.owner.clone()).filter(|owner| owner != name),
        created_at: first.project.created_at.clone(),
    };
    store.write_json("project.json", &project)?;
    let saves = packs.iter().flat_map(|p| &p.header.saves).collect();
    let incoming = Incoming::check(store, format, packs, saves)?;
    incoming.install(store)?;
    let (records, told) = incoming.records(store, 1, None)?;
    for (path, bytes) in records {
        atomic_write(&store.root.join(path), &bytes, 0o600)?;
    }
    // A rule in the folder never hides what the project saved.
    let mut ignores = position.ignores;
    if let Some(newest) = incoming.manifests.last() {
        ignores.retain(|rule| !super::sync_ignores::hides(rule, newest));
    }
    let count = told.len() as u64;
    let state = State {
        format: FORMAT_VERSION,
        transaction_version: count,
        head_version: count,
        head: position.head,
        next_operation: count + 1,
    };
    let owner = project.owner.clone();
    let policy = Policy {
        capabilities: BTreeMap::new(),
        format: FORMAT_VERSION,
        principals: BTreeMap::from([(
            owner.clone(),
            Principal {
                name: owner.clone(),
                kind: PrincipalKind::Human,
            },
        )]),
        rules: Vec::new(),
        revisions: BTreeMap::new(),
        ignores,
        stopped: Vec::new(),
        private: Vec::new(),
        not_private: Vec::new(),
    };
    let view = ViewRecord {
        execution_session: None,
        format: FORMAT_VERSION,
        id: Uuid::new_v4(),
        project_id: project.id,
        kind: ViewKind::Owner,
        principal: owner,
        root: root.to_owned(),
        work_name: None,
        version: state.head_version,
    };
    store.write_json("policies/current.json", &policy)?;
    store.write_json(format!("views/{}.json", view.id), &view)?;
    store.write_json("state.json", &state)?;
    store.verify_data()?;
    Ok(Locator {
        format: FORMAT_VERSION,
        project_id: project.id,
        view_id: view.id,
        view_version: view.version,
        store_path: Some(store_path.to_owned()),
    })
}
