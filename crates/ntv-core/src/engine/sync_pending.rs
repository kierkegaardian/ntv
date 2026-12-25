//! The record of an unfinished `ntv sync get`. It is kept beside the ones of
//! `ntv start` and adoption for the same folder and under the same lock, but
//! only the same `sync get` finishes it, and none starts while another one is
//! unfinished.
use super::bootstrap::{Bootstrap, bootstrap_path, is_folder};
use super::*;
use crate::fsutil::warn;
use crate::setup_paths::SafeDir;
use crate::sync::SyncPlace;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PendingGet {
    /// Where the project comes from.
    pub place: SyncPlace,
    /// The finished folder, to be moved to the record's `root`, an empty
    /// folder until then. `root_identity` is this one's, before and after.
    pub output: PathBuf,
    /// What was got, to be told however late this is finished: the project
    /// can be in use by then.
    pub result: SyncGetResult,
}

pub(super) fn record_path(root: &Path) -> Result<PathBuf> {
    Ok(bootstrap_path(root, None)?.with_file_name("sync-get.json"))
}

/// Whether an unfinished run can never be finished: the folder it made is
/// gone, or the project came to this computer another way since.
pub(super) fn abandoned(record: &Bootstrap) -> Result<bool> {
    let get = record.get.as_ref().ok_or(Error::InvalidLocator)?;
    let own = |store: &Path| is_folder(store, record.store_identity);
    if fs::symlink_metadata(&record.store).is_ok() && !own(&record.store)? {
        return Ok(true);
    }
    if let Some(used) = read_registry()?.projects.get(&record.locator.project_id)
        && !own(used)?
    {
        return Ok(true);
    }
    Ok(!is_folder(&record.root, record.root_identity)?
        && !is_folder(&get.output, record.root_identity)?)
}

/// Whether the history this run put in place holds only what it got, and no
/// project here uses it.
fn unused(record: &Bootstrap) -> Result<bool> {
    let got = record.get.as_ref().and_then(|g| g.result.newest.as_ref());
    let project = record.locator.project_id;
    if read_registry()?.projects.contains_key(&project)
        || !is_folder(&record.store, record.store_identity)?
    {
        return Ok(false);
    }
    let next = Store::new(record.store.clone()).state()?.next_operation;
    Ok(got.is_some_and(|newest| next == newest.number + 1))
}

/// The earlier run for the same folder and place that this one finishes.
/// One that can never be finished is forgotten.
pub(super) fn pending(path: &Path, place: &SyncPlace) -> Result<Option<Bootstrap>> {
    let records = SafeDir::open(path.parent().ok_or(Error::InvalidLocator)?, false)?;
    refuse_unfinished(&records, "sync-get.json")?;
    let record: Bootstrap = match records.read("sync-get.json") {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let get = record.get.as_ref().ok_or(Error::InvalidLocator)?;
    if record.complete {
        return Ok(None);
    }
    if abandoned(&record)? {
        forget(path, &record)?;
        // Its history may be in use here all the same.
        refuse_known(record.locator.project_id, None)?;
        return Ok(None);
    }
    if get.place != *place {
        return Err(interrupted(&get.place));
    }
    Ok(Some(record))
}

/// Removes what an unfinished run made. A folder already in place may have
/// been worked in: it stays, as an ordinary one.
fn forget(path: &Path, record: &Bootstrap) -> Result<()> {
    let output = record.get.as_ref().map(|g| &g.output);
    let output = output.ok_or(Error::InvalidLocator)?;
    if is_folder(&record.root, record.root_identity)? {
        warn(format_args!(
            "{} has files from an interrupted ntv sync get; they were left alone, and are not part of a project",
            record.root.display()
        ));
    }
    let store = unused(record)?.then_some(&record.store);
    for (made, identity) in [
        (Some(output), record.root_identity),
        (Some(&record.temporary), record.store_identity),
        (store, record.store_identity),
    ] {
        if let Some(made) = made
            && is_folder(made, identity)?
        {
            fs::remove_dir_all(made)?;
        }
    }
    Ok(fs::remove_file(path)?)
}

/// After a run that stops before its folder is in place.
pub(super) fn give_up(path: &Path, record: &Bootstrap) {
    let left = is_folder(&record.root, record.root_identity)
        .and_then(|there| if there { Ok(()) } else { forget(path, record) });
    if let Err(e) = left {
        warn(format_args!("an unfinished ntv sync get was left: {e}"));
    }
}

/// Forgets the unfinished runs for other folders that `project`, here now,
/// leaves with nothing to finish.
pub(super) fn forget_others(project: Uuid) -> Result<()> {
    for (path, record) in unfinished_gets(project)? {
        if abandoned(&record)? {
            forget(&path, &record)?;
        }
    }
    Ok(())
}

/// Before `project` is got into a new folder: one that got as far as its
/// history is finished first, one that never can be is out of the way.
pub(super) fn settle_others(project: Uuid) -> Result<()> {
    forget_others(project)?;
    for (_, record) in unfinished_gets(project)? {
        if is_folder(&record.store, record.store_identity)? {
            return Err(Error::Message(format!(
                "an ntv sync get of that project into {} was interrupted; repeat that command to finish it",
                record.root.display()
            )));
        }
    }
    Ok(())
}

fn unfinished_gets(project: Uuid) -> Result<Vec<(PathBuf, Bootstrap)>> {
    let mut found = super::setup_overlap::unfinished()?;
    found.retain(|(_, record)| record.get.is_some() && record.locator.project_id == project);
    Ok(found)
}

/// Refuses a project this computer already has, unless its history is the
/// one an interrupted run put there.
pub(super) fn refuse_known(project: Uuid, own: Option<(u64, u64)>) -> Result<()> {
    if let Some(store) = read_registry()?.projects.get(&project)
        && (own.is_none() || !is_folder(store, own)?)
    {
        return Err(Error::Message(format!(
            "this computer already has that project; its history is in {}. Run ntv sync in its folder (ntv admin projects lists it), or, if that folder is gone, ntv admin recover {project} --to NEW_DIR first",
            store.display()
        )));
    }
    Ok(())
}

fn interrupted(place: &SyncPlace) -> Error {
    Error::Message(format!(
        "an ntv sync get from {} into this folder was interrupted; repeat that command to finish it, or choose another folder",
        place.label()
    ))
}

/// Refuses when a command other than the one that keeps `own` has begun to
/// set up this folder and has not finished.
pub(super) fn refuse_unfinished(records: &SafeDir, own: &str) -> Result<()> {
    for entry in fs::read_dir(records.anchored())? {
        let name = entry?.file_name();
        let name = name.to_str().ok_or(Error::InvalidLocator)?;
        if name == own || !name.ends_with(".json") {
            continue;
        }
        let record: Bootstrap = serde_json::from_slice(&records.read(name)?)?;
        match &record.get {
            _ if record.complete => {}
            Some(_) if abandoned(&record)? => {}
            Some(get) => return Err(interrupted(&get.place)),
            None if own == "sync-get.json" => {
                return Err(Error::Message(
                    "ntv start or an adoption was interrupted in that folder; repeat that command to finish it, or choose another folder"
                        .into(),
                ));
            }
            None => return Err(Error::RecoveryPending),
        }
    }
    Ok(())
}
