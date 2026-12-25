use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Bootstrap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adoption: Option<super::adopt_record::AdoptionProof>,
    #[serde(default)]
    pub root_identity: Option<(u64, u64)>,
    #[serde(default)]
    pub store_parent_identity: Option<(u64, u64)>,
    #[serde(default)]
    pub data_identity: Option<(u64, u64)>,
    #[serde(default)]
    pub store_identity: Option<(u64, u64)>,
    #[serde(default)]
    pub exclusions: Vec<String>,
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub get: Option<super::sync_pending::PendingGet>,
    pub temporary: PathBuf,
    pub store: PathBuf,
    pub locator: Locator,
    pub fingerprint: String,
    pub complete: bool,
}

pub(super) fn bootstrap_path(root: &Path, id: Option<Uuid>) -> Result<PathBuf> {
    Ok(data_root()?
        .join("bootstrap")
        .join(
            blake3::hash(root.as_os_str().as_encoded_bytes())
                .to_hex()
                .to_string(),
        )
        .join(format!(
            "{}.json",
            id.map(|i| i.to_string())
                .unwrap_or_else(|| "default".into())
        )))
}

pub(super) fn bootstrap_lock(path: &Path) -> Result<std::fs::File> {
    let parent = path.parent().ok_or(Error::InvalidLocator)?;
    let directory = crate::setup_paths::SafeDir::open(parent, true)?;
    directory.require_owned()?;
    let lock = directory.open_file("lock", true, true)?;
    lock.lock_exclusive()?;
    Ok(lock)
}

/// Whether the folder at `path` is there and is the one `identity` names.
pub(super) fn is_folder(path: &Path, identity: Option<(u64, u64)>) -> Result<bool> {
    match crate::setup_paths::SafeDir::open(path, false) {
        Ok(folder) => Ok(identity == Some(folder.identity()?)),
        Err(Error::Io(e))
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// A new project folder may not be inside another project.
pub(super) fn refuse_inside_project(root: &Path) -> Result<()> {
    for ancestor in root.ancestors().skip(1) {
        if fs::symlink_metadata(ancestor.join(".ntv")).is_ok() {
            return Err(Error::Message(
                "that folder would be inside another NTV project; choose one outside it".into(),
            ));
        }
    }
    Ok(())
}

/// Moves the folder `ntv sync get` made to `root`, once, however often this
/// runs.
fn publish_output(record: &Bootstrap) -> Result<()> {
    let Some(output) = record.get.as_ref().map(|g| &g.output) else {
        return Ok(());
    };
    let named = |path: &Path| {
        let name = path.file_name().and_then(|n| n.to_str());
        name.map(str::to_owned).ok_or(Error::InvalidLocator)
    };
    let parent = record.root.parent().ok_or(Error::InvalidLocator)?;
    let parent = crate::setup_paths::SafeDir::open(parent, false)?;
    if is_folder(&record.root, record.root_identity)? {
        return parent.sync();
    }
    // Replaces only an empty folder.
    parent
        .publish(&named(output)?, &named(&record.root)?, true)
        .map_err(|e| match e {
            Error::Io(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::DirectoryNotEmpty | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Error::DestinationNotEmpty(record.root.clone())
            }
            other => other,
        })?;
    crate::fault::point("sync_get_published")
}

pub(super) fn validate_identities(record: &Bootstrap) -> Result<()> {
    let root = match &record.get {
        Some(get) if is_folder(&get.output, record.root_identity)? => &get.output,
        _ => &record.root,
    };
    for (path, expected) in [
        (root.clone(), record.root_identity),
        (
            record
                .store
                .parent()
                .ok_or(Error::InvalidLocator)?
                .to_owned(),
            record.store_parent_identity,
        ),
        (data_root()?, record.data_identity),
    ] {
        let actual = crate::setup_paths::SafeDir::open(&path, false)?.identity()?;
        if expected.is_some_and(|v| v != actual) {
            return Err(Error::StaleView);
        }
    }
    let path = if fs::symlink_metadata(&record.store).is_ok() {
        &record.store
    } else {
        &record.temporary
    };
    let actual = crate::setup_paths::SafeDir::open(path, false)?.identity()?;
    if record.store_identity.is_some_and(|v| v != actual) {
        return Err(Error::StaleView);
    }
    Ok(())
}

pub(super) fn finish_bootstrap(path: &Path, record: &mut Bootstrap) -> Result<()> {
    validate_identities(record)?;
    publish_output(record)?;
    let records =
        crate::setup_paths::SafeDir::open(path.parent().ok_or(Error::InvalidLocator)?, false)?;
    let root = crate::setup_paths::SafeDir::open(&record.root, false)?;
    let parent = crate::setup_paths::SafeDir::open(
        record.store.parent().ok_or(Error::InvalidLocator)?,
        false,
    )?;
    let data = crate::setup_paths::SafeDir::open(&data_root()?, false)?;
    for (expected, actual) in [
        (record.root_identity, root.identity()?),
        (record.store_parent_identity, parent.identity()?),
        (record.data_identity, data.identity()?),
    ] {
        if expected.is_some_and(|v| v != actual) {
            return Err(Error::StaleView);
        }
    }
    root.require_owned()?;
    parent.require_owned()?;
    data.require_owned()?;
    if fs::symlink_metadata(&record.store).is_ok() {
        let stored = crate::setup_paths::SafeDir::open(&record.store, false)?;
        let bytes = if record.adoption.is_some() {
            super::adopt_frozen::read(&stored, "project.json", super::adopt_frozen::METADATA_LIMIT)?
        } else {
            stored.read("project.json")?
        };
        let project: Project = serde_json::from_slice(&bytes)?;
        if project.id != record.locator.project_id {
            return Err(Error::AlreadyStarted);
        }
    } else {
        let temporary = record
            .temporary
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Error::InvalidLocator)?;
        let selected = record
            .store
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Error::InvalidLocator)?;
        parent.publish(temporary, selected, false)?;
    }
    let stored = crate::setup_paths::SafeDir::open(&record.store, false)?;
    if record
        .store_identity
        .is_some_and(|v| Some(v) != stored.identity().ok())
    {
        return Err(Error::StaleView);
    }
    crate::fault::point("start_store_published")?;
    root.revalidate()?;
    parent.revalidate()?;
    data.revalidate()?;
    stored.revalidate()?;
    records.revalidate()?;
    locations::update_registry_limited(
        &data,
        record.locator.project_id,
        Some(&record.store),
        record
            .adoption
            .as_ref()
            .map(|_| super::adopt_frozen::METADATA_LIMIT),
    )?;
    crate::fault::point("start_registry_updated")?;
    root.revalidate()?;
    parent.revalidate()?;
    data.revalidate()?;
    stored.revalidate()?;
    records.revalidate()?;
    let locator_path = root.anchored().join(".ntv");
    if locator_path.exists() {
        let bytes = if record.adoption.is_some() {
            super::adopt_frozen::read(&root, ".ntv", 16384)?
        } else {
            root.read(".ntv")?
        };
        let locator: Locator = serde_json::from_slice(&bytes)?;
        if record.adoption.is_some() {
            super::adopt_record::validate_published_locator(record, &stored, &locator)?;
        }
        if locator.project_id != record.locator.project_id
            || locator.view_id != record.locator.view_id
        {
            return Err(Error::InvalidLocator);
        }
    } else if record.adoption.is_some() {
        super::adopt_record::publish_locator(&root, record)?;
    } else {
        // Named after this start's view so a retry can remove an interrupted write.
        let temporary =
            crate::locator_temp::temporary_name(&format!("start-{}", record.locator.view_id));
        let bytes = serde_json::to_vec_pretty(&record.locator)?;
        crate::locator_temp::remove_interrupted(root.file(), &temporary, &bytes)?;
        root.write_new(&temporary, &bytes, false)?;
        crate::fault::point("start_locator_temp_written")?;
        root.publish(&temporary, ".ntv", false)?;
    }
    crate::fault::point("start_locator_updated")?;
    root.revalidate()?;
    parent.revalidate()?;
    data.revalidate()?;
    stored.revalidate()?;
    records.revalidate()?;
    record.complete = true;
    records.replace(
        path.file_name()
            .and_then(|v| v.to_str())
            .ok_or(Error::InvalidLocator)?,
        &serde_json::to_vec_pretty(record)?,
    )?;
    if record.adoption.is_some() {
        crate::fault::point("adopt_completion_written")?;
    }
    Ok(())
}
