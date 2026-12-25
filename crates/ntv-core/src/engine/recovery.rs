use super::*;

pub fn recover_project(project_id: Uuid, destination: &Path) -> Result<()> {
    recover_project_requested(project_id, destination, None)
}

pub fn recover_project_requested(
    project_id: Uuid,
    destination: &Path,
    request_id: Option<Uuid>,
) -> Result<()> {
    let destination = canonical_target(destination)?;
    let request_path = data_root()?
        .join("recover-requests")
        .join(project_id.to_string())
        .join(format!(
            "{}.json",
            request_id
                .map(|i| i.to_string())
                .unwrap_or_else(|| blake3::hash(destination.as_os_str().as_encoded_bytes())
                    .to_hex()
                    .to_string())
        ));
    let _request_lock = bootstrap::bootstrap_lock(&request_path)?;
    let registry = read_registry()?;
    let store_path = registry
        .projects
        .get(&project_id)
        .cloned()
        .ok_or(Error::InvalidLocator)?;
    let store = Store::new(store_path.clone());
    store.verify_permissions()?;
    let _lock = store.lock()?;
    store.recover()?;
    let project = store.project()?;
    if project.id != project_id {
        return Err(Error::InvalidLocator);
    }
    if !crate::model::writable_format(project.format) {
        return Err(Error::UpgradeRequired);
    }
    let view_id = if request_path.exists() {
        let (saved_root, id): (PathBuf, Uuid) = serde_json::from_slice(&fs::read(&request_path)?)?;
        if saved_root != destination {
            return Err(Error::RequestMismatch);
        }
        if store.root.join(format!("views/{id}.json")).exists() {
            if request_id.is_some() {
                return Ok(());
            } else {
                return Err(Error::AlreadyStarted);
            }
        }
        id
    } else {
        empty_destination(&destination)?;
        let id = Uuid::new_v4();
        atomic_write(
            &request_path,
            &serde_json::to_vec(&(destination.clone(), id))?,
            0o600,
        )?;
        id
    };
    let state = store.state()?;
    let manifest = store.snapshot_manifest(state.head)?;
    let root = fs::canonicalize(&destination)?;
    let view = ViewRecord {
        execution_session: None,
        format: FORMAT_VERSION,
        id: view_id,
        project_id,
        kind: ViewKind::Owner,
        principal: project.owner.clone(),
        root: root.clone(),
        work_name: None,
        version: state.head_version,
    };
    let operation = Operation {
        combined: None,
        message: None,
        navigation: None,
        evidence: None,
        attribution: None,
        format: FORMAT_VERSION,
        sequence: state.next_operation,
        actor: project.owner,
        action: "recover".into(),
        intent: "recover the project into a new directory".into(),
        time: Store::now(),
        affected_paths: manifest
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect(),
        base_state: Some(state.head),
        resulting_state: Some(state.head),
    };
    let required = vec![store.install_operation(&operation)?];
    let mut state_after = state.clone();
    state_after.transaction_version += 1;
    state_after.next_operation += 1;
    let locator = Locator {
        format: FORMAT_VERSION,
        project_id,
        view_id,
        view_version: state.head_version,
        store_path: Some(store_path),
    };
    store.apply_transaction(JournalPayload {
        publication: None,
        materialization: Some(crate::model::Materialization {
            namespace_protocol: Some(2),
            id: Uuid::new_v4(),
            root: root.clone(),
            expected: Manifest {
                format: crate::model::MANIFEST_FORMAT_VERSION,
                entries: Vec::new(),
            },
            desired: manifest,
            ignores: Vec::new(),
            locator: locator.clone(),
        }),
        locator_updates: vec![crate::model::LocatorUpdate {
            root: root.clone(),
            expected: None,
            desired: locator,
        }],
        format: FORMAT_VERSION,
        base_transaction_version: state.transaction_version,
        resulting_state: state_after,
        required_files: required,
        updates: vec![Store::mutable_update(
            format!("views/{view_id}.json"),
            &view,
        )?],
    })?;
    Ok(())
}
