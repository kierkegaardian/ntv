use super::*;

impl Context {
    pub(super) fn save_work(
        &mut self,
        intent: &str,
        expected: u64,
        scanned: ScanResult,
    ) -> Result<SaveResult> {
        let name = self.view.work_name.clone().ok_or(Error::InvalidLocator)?;
        let state = self.store.state()?;
        let mut session = self.store.session(&name)?;
        let mut view = self.store.view(self.view.id)?;
        if session.version != expected || view.version != expected {
            return Err(Error::StaleView);
        }
        if session.status != SessionStatus::Active {
            return Err(Error::Conflicted);
        }
        let policy = self.view_policy()?;
        let full_before = self.store.snapshot_manifest(session.current_snapshot)?;
        if session.policy_revision != Some(*policy.revisions.get(&session.principal).unwrap_or(&0))
        {
            return Err(Error::RefreshRequired);
        }
        let projected_before = self.store.manifest(
            session
                .delivered_manifest
                .as_deref()
                .ok_or(Error::RefreshRequired)?,
        )?;
        let projected_before = policy.without_dropped(projected_before);
        let paths = changed_paths(&projected_before, &scanned.manifest);
        if paths.is_empty() {
            return self.save_unchanged(intent, &scanned, Vec::new());
        }
        for path in &paths {
            crate::namespace_authorization::require_change(
                &policy,
                &self.project.owner,
                &self.view.principal,
                &projected_before,
                path,
                !projected_before.entries.iter().any(|e| e.path == *path),
            )?;
        }
        let projected_map = entry_map(&projected_before);
        let scanned_map = entry_map(&scanned.manifest);
        let mut full_map = entry_map(&full_before);
        for path in &paths {
            if !projected_map.contains_key(path) && full_map.contains_key(path) {
                return Err(Error::Unavailable);
            }
            match scanned_map.get(path) {
                Some(value) => {
                    full_map.insert(path.clone(), value.clone());
                }
                None => {
                    full_map.remove(path);
                }
            }
        }
        let merged = Manifest {
            format: FORMAT_VERSION,
            entries: full_map
                .into_iter()
                .map(|(path, (blob, size, executable, mode))| ManifestEntry {
                    path,
                    blob,
                    size,
                    executable,
                    mode,
                })
                .collect(),
        };
        let merged_scan = super::save::without_stored(
            &self.store,
            ScanResult {
                manifest: merged,
                blobs: scanned.blobs,
            },
        )?;
        let (snapshot, state_after, mut updates, required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: session.current_snapshot,
                actor: &self.view.principal,
                intent,
                action: "save_work",
                paths: paths.clone(),
                scan: merged_scan,
                advance_head: false,
            },
        )?;
        session.delivered_manifest = Some(
            self.store
                .install_manifest(&delivered_project(
                    &self.store.snapshot_manifest(snapshot.id)?,
                    &policy,
                    &self.project.owner,
                    &session.principal,
                ))?
                .0,
        );
        session.current_snapshot = snapshot.id;
        session.version += 1;
        view.version = session.version;
        updates.push(Store::mutable_update(
            format!("sessions/{name}.json"),
            &session,
        )?);
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: None,
            locator_updates: vec![self.locator_update(&view)],
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates,
        })?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(SaveResult {
            private: Vec::new(),
            left_unsaved: None,
            changed: paths.len(),
            sequence: snapshot.sequence,
        })
    }
}
