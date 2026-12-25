use super::*;

impl Context {
    pub(super) fn prepare_snapshot_transaction(
        &self,
        state: &State,
        request: SnapshotRequest<'_>,
    ) -> Result<(Snapshot, State, Vec<MutableUpdate>, Vec<String>)> {
        let mut required = Vec::new();
        for (digest, bytes) in &request.scan.blobs {
            required.push(self.store.install_captured(digest, bytes)?);
        }
        let (manifest, manifest_path) = self.store.install_manifest(&request.scan.manifest)?;
        required.push(manifest_path);
        let mut snapshot = Snapshot {
            navigation: None,
            recovery_record: request.recovery_record,
            format: FORMAT_VERSION,
            id: Uuid::new_v4(),
            sequence: state.next_operation,
            manifest,
            parent: Some(request.parent),
            actor: request.actor.to_owned(),
            intent: request.intent.to_owned(),
            created_at: Store::now(),
        };
        if let Some(nav) = self.store.navigation.borrow_mut().take() {
            required.push(self.store.install_navigation(&mut snapshot, nav)?);
        }
        crate::fault::point("navigation_record_installed")?;
        required.push(self.store.install_snapshot(&snapshot)?);
        let evidence = if matches!(request.action, "save" | "save_work") {
            self.store
                .take_evidence(state.next_operation, &mut required)?
        } else {
            None
        };
        let operation = Operation {
            combined: None,
            message: None,
            navigation: snapshot.navigation.clone(),
            evidence,
            attribution: self.store.operation_attribution()?,
            format: FORMAT_VERSION,
            sequence: state.next_operation,
            actor: request.actor.to_owned(),
            action: request.action.to_owned(),
            intent: request.intent.to_owned(),
            time: snapshot.created_at.clone(),
            affected_paths: request.paths,
            base_state: Some(request.parent),
            resulting_state: Some(snapshot.id),
        };
        required.push(self.store.install_operation(&operation)?);
        crate::fault::point("snapshot_installed_before_journal")?;
        let mut state_after = state.clone();
        state_after.transaction_version += 1;
        state_after.next_operation += 1;
        if request.advance_head {
            state_after.head = snapshot.id;
            state_after.head_version += 1;
        }
        Ok((snapshot, state_after, Vec::new(), required))
    }
}

impl Context {
    pub(super) fn locator_update(&self, view: &ViewRecord) -> crate::model::LocatorUpdate {
        let mut desired = self.locator.clone();
        desired.view_version = view.version;
        crate::model::LocatorUpdate {
            root: self.root.clone(),
            expected: Some(self.locator.clone()),
            desired,
        }
    }
    /// Metadata-only obstruction refusal for a planned tree, run before any
    /// safety snapshot so a refused command leaves no history or progress.
    pub(super) fn precheck_materialization(
        &self,
        expected: &Manifest,
        desired: &Manifest,
    ) -> Result<()> {
        crate::materialization::precheck(&crate::model::Materialization {
            namespace_protocol: Some(1),
            id: Uuid::nil(),
            root: self.root.clone(),
            expected: expected.clone(),
            desired: desired.clone(),
            ignores: self.leaves_out()?,
            locator: self.locator.clone(),
        })
    }

    /// The change from `expected` (the directory as this command already
    /// checked and saved it) to `desired`, without looking again: anything
    /// edited since is a divergence materialization keeps, not "expected"
    /// content it may replace.
    pub(super) fn materialization_expecting(
        &self,
        desired: &Manifest,
        expected: Manifest,
    ) -> Result<crate::model::Materialization> {
        crate::path::validate_live_manifest(desired)?;
        Ok(crate::model::Materialization {
            namespace_protocol: Some(1),
            id: Uuid::new_v4(),
            root: self.root.clone(),
            expected,
            desired: desired.clone(),
            ignores: self.leaves_out()?,
            locator: self.locator.clone(),
        })
    }
}
