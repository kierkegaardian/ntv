use super::*;

impl Context {
    pub fn combine(&mut self, name: &str) -> Result<CombineResult> {
        self.combine_with(name, false)
    }

    /// `review accept`: combine, refusing (not saving) unsaved owner edits
    /// found by its own scan, so it does what its preview showed.
    pub fn accept(&mut self, name: &str) -> Result<CombineResult> {
        self.combine_with(name, true)
    }

    fn combine_with(&mut self, name: &str, refuse_unsaved: bool) -> Result<CombineResult> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let task = self.store.session(name)?;
        self.store.require_refreshed_history(&task)?;
        if let Some(fit) = self.store.fit.get()
            && (fit.project != self.store.state()?.head || fit.work != task.current_snapshot)
        {
            return Err(Error::StaleView);
        }
        let scanned = self.scan_view()?;
        // What this combine checked (and safety-saved): later edits are
        // divergence, never content it may replace.
        let expected = scanned.manifest.clone();
        let current = self.store.snapshot_manifest(self.store.state()?.head)?;
        if let Some(progress) = self.store.request_progress()?
            && (progress.resulting_state != Some(self.store.state()?.head)
                || !changed_paths(&current, &scanned.manifest).is_empty())
        {
            return Err(Error::RecoveryPending);
        }
        let dirty = !changed_paths(&current, &scanned.manifest).is_empty();
        // Decided conflicts belong to the project as it is: refuse before a
        // safety save would make them stale (nothing is written).
        if dirty && refuse_unsaved {
            return Err(Error::Message(
                "you have unsaved changes here; save or undo them first, then accept".into(),
            ));
        }
        if task.status == SessionStatus::Conflicted {
            let set: ConflictSet = self.store.read_json(format!("conflicts/{name}.json"))?;
            if set.project_snapshot != self.store.state()?.head {
                return Err(Error::StaleWork);
            }
            if dirty {
                return Err(Error::Message(
                    "this work has decided conflicts; save or undo your unsaved changes first, then combine"
                        .into(),
                ));
            }
        }
        if dirty {
            self.save_owner(
                "automatic safety save before combine",
                self.view.version,
                scanned,
            )?;
        }
        let state = self.store.state()?;
        let mut session = self.store.session(name)?;
        if session
            .authorization
            .as_ref()
            .is_some_and(|a| a.pending_handoff.is_some())
        {
            return Err(Error::RecoveryPending);
        }
        if session.policy_revision
            != Some(
                *self
                    .store
                    .policy()?
                    .revisions
                    .get(&session.principal)
                    .unwrap_or(&0),
            )
        {
            return Err(Error::RefreshRequired);
        }
        if matches!(
            session.status,
            SessionStatus::Combined | SessionStatus::Closed
        ) {
            return Err(Error::Message("that work was already combined".into()));
        }
        let policy = self.store.task_policy(&session, None)?;
        // What is private or ignored since stays out, whatever the work has.
        let files = |id| Ok::<_, Error>(policy.without_dropped(self.store.snapshot_manifest(id)?));
        for path in changed_paths(
            &files(session.base_snapshot)?,
            &files(session.current_snapshot)?,
        ) {
            if !allowed(
                &policy,
                &self.project.owner,
                &session.principal,
                &path,
                Access::Read,
            ) || !allowed(
                &policy,
                &self.project.owner,
                &session.principal,
                &path,
                Access::Write,
            ) {
                return Err(Error::Unavailable);
            }
        }
        let (merged, conflicts) = if session.status == SessionStatus::Conflicted {
            let set: ConflictSet = self.store.read_json(format!("conflicts/{name}.json"))?;
            if set.project_snapshot != state.head {
                return Err(Error::StaleWork);
            }
            if set
                .conflicts
                .iter()
                .any(|conflict| conflict.resolution.is_none())
            {
                return Ok(CombineResult::Conflicts {
                    paths: set
                        .conflicts
                        .into_iter()
                        .map(|conflict| conflict.path)
                        .collect(),
                });
            }
            merge_manifests(
                &self.store,
                &files(set.base_snapshot)?,
                &files(set.project_snapshot)?,
                &files(set.work_snapshot)?,
                Some(&set.conflicts),
                &self.store.snapshot(set.project_snapshot)?.intent,
                &session.intent,
            )?
        } else {
            merge_manifests(
                &self.store,
                &files(session.base_snapshot)?,
                &files(state.head)?,
                &files(session.current_snapshot)?,
                None,
                &self.store.snapshot(state.head)?.intent,
                &session.intent,
            )?
        };
        if !conflicts.is_empty() {
            let set = ConflictSet {
                format: FORMAT_VERSION,
                work_name: name.to_owned(),
                base_snapshot: session.base_snapshot,
                project_snapshot: state.head,
                work_snapshot: session.current_snapshot,
                conflicts: conflicts.clone(),
            };
            session.status = SessionStatus::Conflicted;
            let (state_after, required) = self.install_metadata_operation(
                &state,
                &self.project.owner,
                "combine_conflict",
                "preserve incompatible work",
                conflicts
                    .iter()
                    .map(|conflict| conflict.path.clone())
                    .collect(),
            )?;
            self.store.apply_transaction(JournalPayload {
                publication: None,
                materialization: None,
                locator_updates: Vec::new(),
                format: FORMAT_VERSION,
                base_transaction_version: state.transaction_version,
                resulting_state: state_after,
                required_files: required,
                updates: vec![
                    Store::mutable_update(format!("sessions/{name}.json"), &session)?,
                    Store::mutable_update(format!("conflicts/{name}.json"), &set)?,
                ],
            })?;
            return Ok(CombineResult::Conflicts {
                paths: conflicts
                    .into_iter()
                    .map(|conflict| conflict.path)
                    .collect(),
            });
        }
        let before = self.store.snapshot_manifest(state.head)?;
        let paths = changed_paths(&before, &merged);
        let scan = ScanResult {
            manifest: merged.clone(),
            blobs: BTreeMap::new(),
        };
        let intent = format!("combine {name}: {}", session.intent);
        let (snapshot, state_after, mut updates, required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: state.head,
                actor: &self.project.owner,
                intent: &intent,
                action: "combine",
                paths: paths.clone(),
                scan,
                advance_head: true,
            },
        )?;
        session.status = SessionStatus::Combined;
        self.retire_execution(&mut session, &mut updates)?;
        let mut owner_view = self.store.view(self.view.id)?;
        owner_view.version = state_after.head_version;
        updates.push(Store::mutable_update(
            format!("sessions/{name}.json"),
            &session,
        )?);
        updates.push(Store::mutable_update(
            format!("views/{}.json", owner_view.id),
            &owner_view,
        )?);
        // Test hook (debug builds): an editor changes the directory after
        // combine looked at it.
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("NTV_TEST_COMBINE_EDIT") {
            fs::write(self.root.join(path), b"late edit\n")?;
        }
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: Some(self.materialization_expecting(&merged, expected)?),
            locator_updates: vec![self.locator_update(&owner_view)],
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates,
        })?;
        self.view = owner_view;
        self.locator.view_version = self.view.version;
        let _ = snapshot;
        Ok(CombineResult::Combined {
            changed: paths.len(),
        })
    }
}

impl Context {
    pub fn resolve(&self, name: &str, path: &Path, resolution: ConflictResolution) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        let normalized = normalize_relative(path, false)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let state = self.store.state()?;
        let session = self.store.session(name)?;
        if session.status != SessionStatus::Conflicted {
            return Err(Error::Message(
                "that work has no unresolved conflicts".into(),
            ));
        }
        let mut set: ConflictSet = self.store.read_json(format!("conflicts/{name}.json"))?;
        if set.project_snapshot != state.head || set.work_snapshot != session.current_snapshot {
            return Err(Error::StaleWork);
        }
        let conflict = set
            .conflicts
            .iter_mut()
            .find(|conflict| conflict.path == normalized)
            .ok_or_else(|| Error::Message("that path is not an unresolved conflict".into()))?;
        if conflict.reason == "namespace"
            && matches!(resolution, ConflictResolution::Content { .. })
        {
            return Err(Error::Message(
                "choose a complete side for a namespace conflict".into(),
            ));
        }
        if let ConflictResolution::Content { ref blob, size, .. } = resolution
            && self.store.verified_blob_size(blob)? != size
        {
            return Err(Error::Integrity("resolution content size mismatch".into()));
        }
        conflict.resolution = Some(resolution);
        let (state_after, required) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            "resolve",
            "choose a preserved conflict side",
            vec![normalized],
        )?;
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: None,
            locator_updates: Vec::new(),
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates: vec![Store::mutable_update(
                format!("conflicts/{name}.json"),
                &set,
            )?],
        })
    }
}
