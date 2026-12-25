use super::*;
use crate::authorization::{ExecutionSession, ExecutionStatus};
use crate::handoff::{HandoffRecord, IssueOptions};

impl Context {
    pub(super) fn prepare_handoff(
        &self,
        name: &str,
        replace: Option<Uuid>,
        options: &IssueOptions,
    ) -> Result<HandoffRecord> {
        self.require_its_data_directory()?;
        let spec = self
            .store
            .request
            .borrow()
            .clone()
            .ok_or_else(|| Error::Message("issuing access requires a request ID".into()))?;
        let path = format!("handoffs/{}/{}.json", self.view.id, spec.id);
        if self.store.root.join(&path).try_exists()? {
            let record: HandoffRecord = self.store.read_json(path)?;
            if record.fingerprint != spec.fingerprint
                || record.options != *options
                || record.work_name != name
            {
                return Err(Error::RequestMismatch);
            }
            return Ok(record);
        }
        let mut task = self.store.session(name)?;
        if matches!(task.status, SessionStatus::Closed | SessionStatus::Combined) {
            return Err(Error::Conflicted);
        }
        let a = task.authorization.as_mut().ok_or(Error::UpgradeRequired)?;
        if a.pending_handoff.is_some() {
            return Err(Error::RecoveryPending);
        }
        if replace.is_some() && replace != a.active_session {
            return Err(Error::Unavailable);
        }
        if replace.is_none() && a.active_session.is_some() {
            return Err(Error::Message(
                "withdraw the current access first (ntv work access revoke ID)".into(),
            ));
        }
        let policy = self.store.policy()?;
        let scope = options.scope.clone().unwrap_or_else(|| a.scope.clone());
        scope.require_subset(&a.scope)?;
        if options.scope.is_some() {
            let mut ceiling =
                crate::authorization::TaskScope::from_policy(&policy, &task.principal);
            ceiling.operations = policy
                .capabilities
                .get(&task.principal)
                .cloned()
                .unwrap_or_else(crate::authorization::default_capabilities);
            scope.require_subset(&ceiling)?;
        }
        let instance = self.project.instance_id.ok_or(Error::UpgradeRequired)?;
        let id = Uuid::new_v4();
        let root = data_root()?
            .join("views")
            .join(self.project.id.to_string())
            .join(format!("{}-{}", task.name, id));
        let target = ExecutionSession {
            format: 1,
            id,
            assignment_id: task.id,
            work_name: task.name.clone(),
            status: ExecutionStatus::Active,
            scope,
            revision: 1,
            task_revision: task.authorization.as_ref().unwrap().revision,
            policy_revision: *policy.revisions.get(&task.principal).unwrap_or(&0),
            view_id: Uuid::new_v4(),
            root,
            instance_id: instance,
            delivered_manifest: task
                .delivered_manifest
                .clone()
                .unwrap_or_else(|| task.base_projection_manifest.clone()),
            identity: options.identity.clone(),
            created_at: Store::now(),
        };
        let record = HandoffRecord {
            format: 1,
            id: spec.id,
            owner_view: self.view.id,
            instance_id: instance,
            fingerprint: spec.fingerprint,
            command: spec.command,
            options: options.clone(),
            work_name: task.name.clone(),
            source_session: replace.or(self.store.view(task.view_id)?.execution_session),
            source_root: task.root.clone(),
            source_view: task.view_id,
            source_snapshot: task.current_snapshot,
            source_base: task.base_snapshot,
            source_delivered: task
                .delivered_manifest
                .clone()
                .unwrap_or_else(|| task.base_projection_manifest.clone()),
            capture_snapshot: None,
            capture_manifest: None,
            target,
            project_snapshot: None,
            task_revision: task.authorization.as_ref().unwrap().revision,
            saved_manifest: None,
            desired_manifest: None,
            saved_conflicts: Vec::new(),
            unsaved_conflicts: Vec::new(),
            completed: false,
            cancelled: false,
        };
        let mut updates = vec![Store::mutable_update(path, &record)?];
        self.retire_execution(&mut task, &mut updates)?;
        task.authorization
            .as_mut()
            .ok_or(Error::UpgradeRequired)?
            .pending_handoff = Some(record.id);
        updates.push(Store::mutable_update(
            format!("sessions/{name}.json"),
            &task,
        )?);
        self.authorization_update("handoff_prepare", updates)?;
        crate::fault::point("session_revoked")?;
        Ok(record)
    }

    pub(super) fn capture_handoff(&self, record: &mut HandoffRecord) -> Result<()> {
        if record.capture_manifest.is_some() {
            return Ok(());
        }
        let task = self.store.session(&record.work_name)?;
        // Filesystem qualification follows the durable revocation. Invalid
        // present roots are never interpreted as absent or historical roots.
        let bound = self.handoff_root_bound(&task)?;
        if record.options.saved_only && bound {
            return Err(Error::Message(
                "saved-only cannot bypass an available bound work directory; preserve it and retry the pending handoff".into(),
            ));
        }
        if !record.options.saved_only && !bound {
            return Err(Error::RecoveryPending);
        }
        let scan = if record.options.saved_only {
            ScanResult {
                manifest: self.store.manifest(&record.source_delivered)?,
                blobs: BTreeMap::new(),
            }
        } else {
            let left_out = super::private::left_out(
                &record.source_root,
                &self.store.policy()?,
                &BTreeSet::new(),
                || self.store.manifest(&record.source_delivered),
            )?;
            crate::scan::for_format(
                crate::scan::scan_tree_filtered(&record.source_root, &left_out)?,
                self.project.format,
            )
        };
        let state = self.store.state()?;
        let prior = self.store.attribution_override.replace(Some(
            crate::authorization::OperationAttribution {
                assignment_id: task.id,
                session_id: None,
                source_session: record.source_session,
                identity: Default::default(),
            },
        ));
        let prepared = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: record.source_snapshot,
                actor: &self.project.owner,
                intent: "automatic safety save before access replacement",
                action: "handoff_capture",
                paths: changed_paths(
                    &self.store.manifest(&record.source_delivered)?,
                    &scan.manifest,
                ),
                scan,
                advance_head: false,
            },
        );
        self.store.attribution_override.replace(prior);
        let (snapshot, after, mut updates, required) = prepared?;
        record.capture_snapshot = Some(snapshot.id);
        record.capture_manifest = Some(snapshot.manifest);
        updates.push(Store::mutable_update(
            format!("handoffs/{}/{}.json", record.owner_view, record.id),
            record,
        )?);
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })?;
        crate::fault::point("handoff_captured")
    }
}
