//! Owner inspection must never enter Context::discover's recovery path.
use super::*;
use crate::setup_paths::SafeDir;

pub struct InspectionGuard {
    _lock: fs::File,
    root: SafeDir,
    store: SafeDir,
}

impl InspectionGuard {
    pub(super) fn owner_root(&self) -> &Path {
        &self.root.path
    }

    pub(super) fn store_identity(&self) -> Result<(u64, u64)> {
        self.store.identity()
    }
    pub(crate) fn revalidate(&self) -> Result<()> {
        self.root.revalidate()?;
        self.store.revalidate()
    }
}

pub(super) fn open(from: &Path) -> Result<(Store, InspectionGuard)> {
    open_mode(from, false, None)
}

pub(super) fn try_open_reusing(
    from: &Path,
    held: Option<&InspectionGuard>,
) -> Result<(Store, InspectionGuard)> {
    open_mode(from, true, held)
}

fn open_mode(
    from: &Path,
    nonblocking: bool,
    held: Option<&InspectionGuard>,
) -> Result<(Store, InspectionGuard)> {
    let from = SafeDir::open(from, false)?;
    let root = from
        .path
        .ancestors()
        .find(|p| fs::symlink_metadata(p.join(".ntv")).is_ok())
        .ok_or(Error::NotStarted)?;
    let root = SafeDir::open(root, false)?;
    let bytes =
        super::adopt_frozen::read(&root, ".ntv", 16384).map_err(|_| Error::InvalidLocator)?;
    let locator: Locator = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidLocator)?;
    if locator.format != FORMAT_VERSION {
        return Err(Error::InvalidLocator);
    }
    // No global store inventory or FILE existence probe for a work view, even
    // when revoked, stale or on a legacy format.
    let store_path = locator.store_path.as_ref().ok_or(Error::OwnerOnly)?;
    let refused = |e| data_directory::explain(&root.path, e);
    let registry = SafeDir::open(&data_root()?, false).map_err(refused)?;
    let registered: Registry = serde_json::from_slice(
        &super::adopt_frozen::read(
            &registry,
            "registry.json",
            super::adopt_frozen::METADATA_LIMIT,
        )
        .map_err(refused)?,
    )?;
    if registered.format != FORMAT_VERSION
        || registered.projects.get(&locator.project_id) != Some(store_path)
    {
        return Err(refused(Error::InvalidLocator));
    }
    let directory = SafeDir::open(store_path, false)?;
    let store = Store::new(directory.path.clone());
    store.verify_permissions()?;
    let reused = if let Some(g) = held
        && g.store_identity()? == directory.identity()?
    {
        Some(g)
    } else {
        None
    };
    let lock = if let Some(held) = reused {
        held.revalidate()?;
        held._lock.try_clone()?
    } else {
        directory.open_file("lock", false, false)?
    };
    if reused.is_some() {
        // Duplicate descriptors retain the same open-file description and lock.
    } else if nonblocking {
        lock.try_lock_exclusive().map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                Error::Busy
            } else {
                e.into()
            }
        })?;
    } else {
        lock.lock_exclusive()?;
    }
    let guard = InspectionGuard {
        _lock: lock,
        root,
        store: directory,
    };
    let project: Project = serde_json::from_slice(&super::adopt_frozen::read(
        &guard.store,
        "project.json",
        super::adopt_frozen::METADATA_LIMIT,
    )?)?;
    if !crate::model::readable_format(project.format) {
        return Err(Error::Integrity("unsupported project format".into()));
    }
    let view: ViewRecord = serde_json::from_slice(&super::adopt_frozen::read(
        &guard.store,
        &format!("views/{}.json", locator.view_id),
        super::adopt_frozen::METADATA_LIMIT,
    )?)?;
    if view.kind != ViewKind::Owner || view.principal != project.owner {
        return Err(Error::OwnerOnly);
    }
    // Re-read under the lock: a save that held it may have advanced the
    // view version (NTV-015). Only the version may differ from the binding
    // that chose this store and view.
    let current = super::adopt_frozen::read(&guard.root, ".ntv", 16384)?;
    let current: Locator = serde_json::from_slice(&current).map_err(|_| Error::InvalidLocator)?;
    if project.id != locator.project_id
        || view.project_id != project.id
        || view.root != guard.root.path
        || current.format != locator.format
        || current.project_id != locator.project_id
        || current.view_id != locator.view_id
        || current.store_path != locator.store_path
    {
        return Err(Error::InvalidLocator);
    }
    if store.has_path("transaction.json")? {
        return Err(Error::RecoveryPending);
    }
    if view.version != current.view_version {
        return Err(Error::StaleView);
    }
    guard.revalidate()?;
    Ok((store, guard))
}
