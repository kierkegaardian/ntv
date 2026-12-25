use super::*;

impl Context {
    pub fn refresh(&self, name: &str) -> Result<CombineResult> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut session = self.store.session(name)?;
        if self.project.format >= 3 {
            let view = self.store.view(session.view_id)?;
            self.store.active_execution(&view)?;
        }
        if matches!(
            session.status,
            SessionStatus::Closed | SessionStatus::Combined
        ) {
            return Err(Error::Conflicted);
        }
        let locator = self
            .bound_work_locator(&session)?
            .ok_or(Error::RecoveryPending)?;
        let policy = self.store.task_policy(
            &session,
            session
                .authorization
                .as_ref()
                .and_then(|a| a.active_session)
                .map(|id| self.store.execution(id))
                .transpose()?
                .as_ref()
                .map(|e| &e.scope),
        )?;
        // What the project no longer has is no change of the agent's.
        let files = |id| Ok::<_, Error>(policy.without_dropped(self.store.snapshot_manifest(id)?));
        let old = files(session.current_snapshot)?;
        let base = files(session.base_snapshot)?;
        let delivered = self.store.manifest(
            session
                .delivered_manifest
                .as_deref()
                .unwrap_or(&session.base_projection_manifest),
        )?;
        let delivered = policy.without_dropped(delivered);
        let left_out = super::private::left_out(&session.root, &policy, &BTreeSet::new(), || {
            Ok(delivered.clone())
        })?;
        let scanned = crate::scan::for_format(
            crate::scan::scan_tree_filtered(&session.root, &left_out)?,
            self.project.format,
        );
        let dirty = changed_paths(&delivered, &scanned.manifest);
        // Capture dirty/revoked bytes in owner-attributed recovery history before
        // filtering proposals or touching the work directory.
        let progress = self.store.request_progress()?;
        if let Some(op) = &progress
            && (op.base_state != Some(session.current_snapshot)
                || self
                    .store
                    .snapshot_manifest(op.resulting_state.ok_or(Error::RecoveryPending)?)?
                    != scanned.manifest)
        {
            return Err(Error::RecoveryPending);
        }
        if !dirty.is_empty() && progress.is_none() {
            let state = self.store.state()?;
            let (_, after, updates, required) = self.prepare_snapshot_transaction(
                &state,
                SnapshotRequest {
                    recovery_record: None,
                    parent: session.current_snapshot,
                    actor: &self.project.owner,
                    intent: "owner recovery capture before refreshing work",
                    action: "refresh_capture",
                    paths: dirty.clone(),
                    scan: ScanResult {
                        manifest: scanned.manifest.clone(),
                        blobs: scanned.blobs.clone(),
                    },
                    advance_head: false,
                },
            )?;
            self.store.apply_transaction(JournalPayload {
                publication: None,
                format: FORMAT_VERSION,
                base_transaction_version: state.transaction_version,
                resulting_state: after,
                required_files: required,
                updates,
                materialization: None,
                locator_updates: Vec::new(),
            })?;
        }
        let writable = |path: &str| {
            allowed(
                &policy,
                &self.project.owner,
                &session.principal,
                path,
                Access::Write,
            ) && allowed(
                &policy,
                &self.project.owner,
                &session.principal,
                path,
                Access::Read,
            )
        };
        let mut proposal = entry_map(&base);
        let old_map = entry_map(&old);
        let local = entry_map(&scanned.manifest);
        for path in changed_paths(&base, &old) {
            if writable(&path) {
                match old_map.get(&path) {
                    Some(e) => {
                        proposal.insert(path, e.clone());
                    }
                    None => {
                        proposal.remove(&path);
                    }
                }
            }
        }
        for path in dirty {
            if writable(&path) {
                match local.get(&path) {
                    Some(e) => {
                        proposal.insert(path, e.clone());
                    }
                    None => {
                        proposal.remove(&path);
                    }
                }
            }
        }
        let proposal = Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries: proposal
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
        crate::path::validate_manifest(&proposal)?;
        for (digest, bytes) in &scanned.blobs {
            self.store.install_captured(digest, bytes)?;
        }
        let state = self.store.state()?;
        let current = self.store.snapshot_manifest(state.head)?;
        let old_conflicts: Option<ConflictSet> = if self
            .store
            .root
            .join(format!("conflicts/{name}.json"))
            .exists()
        {
            Some(self.store.read_json(format!("conflicts/{name}.json"))?)
        } else {
            None
        };
        let (merged, conflicts) = merge_manifests(
            &self.store,
            &base,
            &current,
            &proposal,
            old_conflicts.as_ref().map(|s| s.conflicts.as_slice()),
            &self.store.snapshot(state.head)?.intent,
            &session.intent,
        )?;
        let chosen = if conflicts.is_empty() {
            merged
        } else {
            proposal
        };
        let desired = delivered_project(&chosen, &policy, &self.project.owner, &session.principal);
        let desired = policy.without_dropped(desired);
        let (snapshot, after, mut updates, required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: session.current_snapshot,
                actor: &self.project.owner,
                intent: "refresh authorized work against current project",
                action: "refresh",
                paths: changed_paths(&old, &chosen),
                scan: ScanResult {
                    manifest: chosen,
                    blobs: BTreeMap::new(),
                },
                advance_head: false,
            },
        )?;
        updates.push(self.store.acknowledge_history(session.id)?);
        let old_base = session.base_snapshot;
        session.current_snapshot = snapshot.id;
        session.undo_boundary = Some(snapshot.id);
        session.version += 1;
        session.policy_revision = Some(*policy.revisions.get(&session.principal).unwrap_or(&0));
        session.delivered_manifest = Some(self.store.install_manifest(&desired)?.0);
        session.status = if conflicts.is_empty() {
            SessionStatus::Active
        } else {
            SessionStatus::Conflicted
        };
        if conflicts.is_empty() {
            session.base_snapshot = state.head;
        }
        session.base_projection_manifest = self
            .store
            .install_manifest(&project(
                &self.store.snapshot_manifest(session.base_snapshot)?,
                &policy,
                &self.project.owner,
                &session.principal,
            ))?
            .0;
        if let Some(a) = &session.authorization
            && let Some(id) = a.active_session
        {
            let mut e = self.store.execution(id)?;
            let narrowed = e.scope.intersection(&a.scope);
            if narrowed != e.scope {
                e.scope = narrowed;
                e.revision += 1;
            }
            e.task_revision = a.revision;
            e.policy_revision = session.policy_revision.unwrap_or(0);
            e.delivered_manifest = session
                .delivered_manifest
                .clone()
                .ok_or(Error::RefreshRequired)?;
            updates.push(Store::mutable_update(format!("executions/{id}.json"), &e)?);
        }
        let mut view = self.store.view(session.view_id)?;
        view.version = session.version;
        let mut next_locator = locator.clone();
        next_locator.view_version = view.version;
        updates.push(Store::mutable_update(
            format!("sessions/{name}.json"),
            &session,
        )?);
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        if !conflicts.is_empty() {
            updates.push(Store::mutable_update(
                format!("conflicts/{name}.json"),
                &ConflictSet {
                    format: FORMAT_VERSION,
                    work_name: name.into(),
                    base_snapshot: old_base,
                    project_snapshot: state.head,
                    work_snapshot: snapshot.id,
                    conflicts: conflicts.clone(),
                },
            )?);
        }
        self.store.apply_transaction(JournalPayload {
            publication: None,
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: Some(crate::model::Materialization {
                namespace_protocol: Some(1),
                id: Uuid::new_v4(),
                root: session.root.clone(),
                expected: scanned.manifest,
                desired,
                ignores: left_out,
                locator: locator.clone(),
            }),
            locator_updates: vec![crate::model::LocatorUpdate {
                root: session.root,
                expected: Some(locator),
                desired: next_locator,
            }],
        })?;
        if conflicts.is_empty() {
            Ok(CombineResult::Combined { changed: 0 })
        } else {
            Ok(CombineResult::Conflicts {
                paths: conflicts.into_iter().map(|c| c.path).collect(),
            })
        }
    }
}
