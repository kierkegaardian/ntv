use super::*;

pub fn start(directory: &Path, store_override: Option<&Path>) -> Result<StartResult> {
    start_requested(directory, store_override, None, None)
}

pub fn start_requested(
    directory: &Path,
    store_override: Option<&Path>,
    request_id: Option<Uuid>,
    initial_exclusions: Option<&[String]>,
) -> Result<StartResult> {
    start_bound(
        directory,
        store_override,
        request_id,
        initial_exclusions,
        None,
    )
}

pub fn start_bound(
    directory: &Path,
    store_override: Option<&Path>,
    request_id: Option<Uuid>,
    initial_exclusions: Option<&[String]>,
    expected_identity: Option<(u64, u64)>,
) -> Result<StartResult> {
    let root_guard = crate::setup_paths::SafeDir::open(directory, false)?;
    root_guard.require_owned()?;
    if expected_identity.is_some_and(|id| Some(id) != root_guard.identity().ok()) {
        return Err(Error::StaleView);
    }
    let root = root_guard.path.clone();
    let ignores = start_options::exclusions(&root, initial_exclusions)?;
    let bootstrap_path = bootstrap::bootstrap_path(&root, request_id)?;
    let _bootstrap_lock = bootstrap::bootstrap_lock(&bootstrap_path)?;
    let _setup_lock = setup_overlap::setup_lock()?;
    let data_guard = crate::setup_paths::SafeDir::open(&data_root()?, false)?;
    let records_guard = crate::setup_paths::SafeDir::open(
        bootstrap_path.parent().ok_or(Error::InvalidLocator)?,
        false,
    )?;
    let fingerprint_bytes = if initial_exclusions.is_none() {
        serde_json::to_vec(&(root.clone(), store_override))?
    } else {
        serde_json::to_vec(&(root.clone(), store_override, &ignores))?
    };
    let fingerprint = blake3::hash(&fingerprint_bytes).to_hex().to_string();
    if fs::symlink_metadata(&bootstrap_path).is_ok() {
        let name = bootstrap_path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or(Error::InvalidLocator)?;
        let mut record: bootstrap::Bootstrap = serde_json::from_slice(&records_guard.read(name)?)?;
        if record.adoption.is_some() {
            return Err(Error::RequestMismatch);
        }
        if request_id.is_some() && record.fingerprint != fingerprint {
            return Err(Error::RequestMismatch);
        }
        if record.root != root || (initial_exclusions.is_some() && record.exclusions != ignores) {
            return Err(Error::RequestMismatch);
        }
        if let Some(requested) = store_override {
            let requested = crate::setup_paths::absolute(&if requested.is_absolute() {
                requested.to_owned()
            } else {
                root.join(requested)
            })?;
            if requested != record.store {
                return Err(Error::AlreadyStarted);
            }
        }
        if record.complete {
            bootstrap::validate_identities(&record)?;
            start_check(&root, store_override, initial_exclusions)?;
        }
        if !record.complete {
            bootstrap::finish_bootstrap(&bootstrap_path, &mut record)?;
        }
        let locator: Locator = serde_json::from_slice(&root_guard.read(".ntv")?)?;
        if locator.project_id != record.locator.project_id
            || locator.view_id != record.locator.view_id
        {
            return Err(Error::InvalidLocator);
        }
        return Ok(StartResult {
            already_protected: request_id.is_none(),
            private: Store::new(record.store.clone()).policy()?.private,
            store: record.store,
        });
    }
    // One pending bootstrap per project, even across different request IDs.
    let own = bootstrap_path.file_name().and_then(|v| v.to_str());
    super::sync_pending::refuse_unfinished(&records_guard, own.ok_or(Error::InvalidLocator)?)?;
    if fs::symlink_metadata(root.join(".ntv")).is_err() {
        setup_overlap::refuse_overlap(&root)?;
    }
    let checked = start_check(&root, store_override, initial_exclusions)?;
    if checked.already_protected {
        return Ok(StartResult {
            already_protected: true,
            private: Vec::new(),
            store: checked.store.ok_or(Error::InvalidLocator)?,
        });
    }

    let project_id = Uuid::new_v4();
    let requested = match store_override {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(path) => root.join(path),
        None => data_root()?.join("stores").join(project_id.to_string()),
    };
    let requested_absolute = if requested.is_absolute() {
        requested.clone()
    } else {
        root.join(&requested)
    };
    if requested_absolute.starts_with(&root) {
        return Err(Error::StoreInsideView);
    }
    let store_path = crate::setup_paths::absolute(&requested)?;
    let parent = store_path.parent().ok_or(Error::InvalidLocator)?;
    let parent_guard = crate::setup_paths::SafeDir::open(parent, true)?;
    parent_guard.require_owned()?;
    if store_path.starts_with(&root) || root.starts_with(&store_path) {
        return Err(Error::StoreInsideView);
    }
    if fs::symlink_metadata(&store_path).is_ok() {
        return Err(Error::StoreNotEmpty(store_path));
    }

    let private = start_options::private(&root, &ignores)?;
    let left_out = [ignores.as_slice(), &private].concat();
    let scan = crate::scan::scan_tree_filtered(&root, &left_out)?;
    let parent = store_path
        .parent()
        .ok_or_else(|| Error::UnsafePath(store_path.display().to_string()))?;
    ensure_dir(parent, 0o700)?;
    let temporary = parent.join(format!(".ntv-init-{}", Uuid::new_v4()));
    let temp_store = Store::new(
        parent_guard
            .anchored()
            .join(temporary.file_name().ok_or(Error::InvalidLocator)?),
    );
    temp_store.create_layout()?;
    let initial = super::initial_state::write(
        &root,
        &store_path,
        &temp_store,
        project_id,
        &scan,
        &ignores,
        &private,
    )?;
    sync_dir(&temporary)?;
    let locator = initial.locator;
    root_guard.revalidate()?;
    parent_guard.revalidate()?;
    data_guard.revalidate()?;
    records_guard.revalidate()?;
    let mut record = bootstrap::Bootstrap {
        adoption: None,
        root_identity: Some(root_guard.identity()?),
        store_parent_identity: Some(parent_guard.identity()?),
        data_identity: Some(data_guard.identity()?),
        store_identity: Some(crate::setup_paths::SafeDir::open(&temporary, false)?.identity()?),
        exclusions: ignores,
        root,
        temporary,
        store: store_path.clone(),
        locator,
        fingerprint,
        get: None,
        complete: false,
    };
    records_guard.replace(
        bootstrap_path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or(Error::InvalidLocator)?,
        &serde_json::to_vec_pretty(&record)?,
    )?;
    super::private::remember(project_id, &record.root, &private)?;
    bootstrap::finish_bootstrap(&bootstrap_path, &mut record)?;
    Ok(StartResult {
        already_protected: false,
        private,
        store: store_path,
    })
}
