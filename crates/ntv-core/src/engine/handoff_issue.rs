use super::*;
use crate::handoff::{HandoffRecord, IssueOptions, IssueResult};

impl Context {
    pub fn issue_execution(
        &self,
        name: &str,
        replace: Option<Uuid>,
        options: IssueOptions,
    ) -> Result<IssueResult> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut h = self.prepare_handoff(name, replace, &options)?;
        if h.cancelled {
            return Err(Error::Message(
                "that access replacement was cancelled; issue access again with a new request ID"
                    .into(),
            ));
        }
        if h.completed {
            return Err(Error::RequestReplayed);
        }
        self.capture_handoff(&mut h)?;
        self.merge_handoff(&mut h)?;
        let pending = h
            .saved_conflicts
            .iter()
            .chain(&h.unsaved_conflicts)
            .any(|c| c.resolution.is_none());
        let result = IssueResult {
            request_id: h.id,
            session_id: h.target.id,
            work: h.work_name.clone(),
            directory: h.target.root.clone(),
            pending_conflicts: pending,
            saved_only: h.options.saved_only,
        };
        if pending {
            self.authorization_update(
                "handoff_conflicts",
                vec![Store::mutable_update(
                    format!("handoffs/{}/{}.json", h.owner_view, h.id),
                    &h,
                )?],
            )?;
        } else {
            *self.store.request_data.borrow_mut() = Some(serde_json::to_value(&result)?);
            self.publish_handoff(&mut h)?;
        }
        Ok(result)
    }

    fn publish_handoff(&self, h: &mut HandoffRecord) -> Result<()> {
        crate::fault::point("handoff_destination")?;
        empty_destination(&h.target.root)?;
        let mut task = self.store.session(&h.work_name)?;
        let state = self.store.state()?;
        let saved = self
            .store
            .manifest(h.saved_manifest.as_deref().ok_or(Error::RecoveryPending)?)?;
        let desired = self.store.manifest(
            h.desired_manifest
                .as_deref()
                .ok_or(Error::RecoveryPending)?,
        )?;
        let (snapshot, after, mut updates, mut required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: task.current_snapshot,
                actor: &self.project.owner,
                intent: "authorize replacement with saved and unsaved progress kept separate",
                action: &h.command,
                paths: changed_paths(
                    &self.store.snapshot_manifest(task.current_snapshot)?,
                    &saved,
                ),
                scan: ScanResult {
                    manifest: saved,
                    blobs: BTreeMap::new(),
                },
                advance_head: false,
            },
        )?;
        task.current_snapshot = snapshot.id;
        task.base_snapshot = state.head;
        task.undo_boundary = Some(snapshot.id);
        task.view_id = h.target.view_id;
        task.root = h.target.root.clone();
        task.version += 1;
        task.status = SessionStatus::Active;
        task.policy_revision = Some(h.target.policy_revision);
        task.delivered_manifest = Some(h.target.delivered_manifest.clone());
        let a = task.authorization.as_mut().ok_or(Error::UpgradeRequired)?;
        a.active_session = Some(h.target.id);
        a.root_instance = Some(h.instance_id);
        a.pending_handoff = None;
        let policy = self.store.task_policy(&task, Some(&h.target.scope))?;
        task.base_projection_manifest = self
            .store
            .install_manifest(&delivered_project(
                &self.store.snapshot_manifest(state.head)?,
                &policy,
                &self.project.owner,
                &task.principal,
            ))?
            .0;
        let view = ViewRecord {
            format: FORMAT_VERSION,
            id: h.target.view_id,
            project_id: self.project.id,
            kind: ViewKind::Work,
            principal: task.principal.clone(),
            root: task.root.clone(),
            work_name: Some(task.name.clone()),
            version: task.version,
            execution_session: Some(h.target.id),
        };
        let locator = Locator {
            format: FORMAT_VERSION,
            project_id: self.project.id,
            view_id: view.id,
            view_version: view.version,
            store_path: None,
        };
        h.completed = true;
        for digest in [
            &h.target.delivered_manifest,
            h.desired_manifest.as_ref().unwrap(),
            &task.base_projection_manifest,
        ] {
            required.push(format!("manifests/{digest}.json"));
        }
        updates.extend([
            Store::mutable_update(format!("sessions/{}.json", task.name), &task)?,
            Store::mutable_update(format!("views/{}.json", view.id), &view)?,
            Store::mutable_update(format!("executions/{}.json", h.target.id), &h.target)?,
            Store::mutable_update(format!("handoffs/{}/{}.json", h.owner_view, h.id), h)?,
        ]);
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: Some(crate::model::Materialization {
                namespace_protocol: Some(1),
                id: h.target.id,
                root: task.root.clone(),
                expected: Manifest {
                    format: crate::model::MANIFEST_FORMAT_VERSION,
                    entries: Vec::new(),
                },
                desired,
                ignores: policy.left_out(),
                locator: locator.clone(),
            }),
            locator_updates: vec![crate::model::LocatorUpdate {
                root: task.root,
                expected: None,
                desired: locator,
            }],
            publication: None,
        })?;
        crate::fault::point("session_activated")
    }
}
