use super::*;

pub(super) struct InitialState {
    pub locator: Locator,
    pub snapshot_id: Uuid,
    pub manifest_digest: String,
}

pub(super) fn write(
    root: &Path,
    store_path: &Path,
    temp_store: &Store,
    project_id: Uuid,
    scan: &crate::scan::ScanResult,
    ignores: &[String],
    private: &[String],
) -> Result<InitialState> {
    let owner = owner_name();
    let view_id = Uuid::new_v4();
    let snapshot_id = Uuid::new_v4();
    let created_at = Store::now();
    temp_store.install_all(&scan.blobs)?;
    let (manifest_digest, _) = temp_store.install_manifest(&scan.manifest)?;
    let snapshot = Snapshot {
        navigation: None,
        recovery_record: None,
        format: FORMAT_VERSION,
        id: snapshot_id,
        sequence: 1,
        manifest: manifest_digest.clone(),
        parent: None,
        actor: owner.clone(),
        intent: "automatic starting point".into(),
        created_at: created_at.clone(),
    };
    temp_store.install_snapshot(&snapshot)?;
    let operation = Operation {
        combined: None,
        message: None,
        navigation: None,
        evidence: None,
        attribution: None,
        format: FORMAT_VERSION,
        sequence: 1,
        actor: owner.clone(),
        action: "start".into(),
        intent: "protect this directory".into(),
        time: created_at.clone(),
        affected_paths: scan
            .manifest
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect(),
        base_state: None,
        resulting_state: Some(snapshot_id),
    };
    temp_store.install_operation(&operation)?;
    let project = Project {
        historical_work_roots: false,
        shared_owner: None,
        instance_id: Some(Uuid::new_v4()),
        format: crate::model::STORE_FORMAT_VERSION,
        id: project_id,
        owner: owner.clone(),
        created_at,
    };
    let mut principals = BTreeMap::new();
    principals.insert(
        owner.clone(),
        Principal {
            name: owner.clone(),
            kind: PrincipalKind::Human,
        },
    );
    let policy = Policy {
        capabilities: BTreeMap::new(),
        revisions: BTreeMap::new(),
        ignores: ignores.to_vec(),
        stopped: Vec::new(),
        private: private.to_vec(),
        not_private: Vec::new(),
        format: FORMAT_VERSION,
        principals,
        rules: Vec::new(),
    };
    let view = ViewRecord {
        execution_session: None,
        format: FORMAT_VERSION,
        id: view_id,
        project_id,
        kind: ViewKind::Owner,
        principal: owner,
        root: root.to_owned(),
        work_name: None,
        version: 1,
    };
    let state = State {
        format: FORMAT_VERSION,
        transaction_version: 1,
        head_version: 1,
        head: snapshot_id,
        next_operation: 2,
    };
    temp_store.write_json("project.json", &project)?;
    temp_store.write_json("policies/current.json", &policy)?;
    temp_store.write_json(format!("views/{view_id}.json"), &view)?;
    temp_store.write_json("state.json", &state)?;
    let locator = Locator {
        format: FORMAT_VERSION,
        project_id,
        view_id,
        view_version: 1,
        store_path: Some(store_path.to_owned()),
    };
    Ok(InitialState {
        locator,
        snapshot_id,
        manifest_digest,
    })
}
