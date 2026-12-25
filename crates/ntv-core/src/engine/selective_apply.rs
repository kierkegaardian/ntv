use super::selective_plan::SelectedPlan;
use super::selective_records::{Pending, SelectiveResult};
use super::*;

fn pending_path(id: Uuid) -> String {
    format!("recovery/selected-plan-{id}.json")
}
fn result_path(id: Uuid) -> String {
    format!("recovery/selected-result-{id}.json")
}

impl Context {
    pub fn discover_selected(from: &Path) -> Result<Self> {
        // Owner binding is proved before entering automatic journal recovery.
        match owner_inspection::open(from) {
            Ok(_) | Err(Error::RecoveryPending) => {}
            Err(e) => return Err(e),
        }
        let c = Self::discover_mutation(from)?;
        c.require_owner()?;
        Ok(c)
    }

    pub fn restore_selected(
        &mut self,
        selector: &str,
        paths: &[String],
        token: &str,
    ) -> Result<SaveResult> {
        self.restore_selected_with(selector, paths, Some(token))
    }

    /// As `restore_selected`. Without a token, only the retained plan of this
    /// interrupted request may be finished: the save reference is not resolved
    /// again (the request's own safety save could make it ambiguous).
    pub fn restore_selected_with(
        &mut self,
        selector: &str,
        paths: &[String],
        token: Option<&str>,
    ) -> Result<SaveResult> {
        selective_plan::paths(paths)?;
        self.require_owner()?;
        self.authorize_command("restore")?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.require_writable()?;
        if self.store.request.borrow().is_none() {
            return Err(Error::Message(
                "in-place recovery requires a request identifier".into(),
            ));
        }
        if let Some(plan) = self.resume_selected()? {
            return self.finish_selected(plan, "restore");
        }
        let token = token.ok_or_else(|| {
            Error::Message(
                "the interrupted restore can no longer be finished; preview it again".into(),
            )
        })?;
        let (plan, scan) = self.prepare_selected(selector, paths)?;
        if plan.token()? != token {
            return Err(Error::StaleView);
        }
        self.apply_selected(plan, scan, "restore")
    }

    fn resume_selected(&self) -> Result<Option<SelectedPlan>> {
        let Some(progress) = self.store.request_progress()? else {
            return Ok(None);
        };
        let head = progress.resulting_state.ok_or(Error::RecoveryPending)?;
        self.store.require_selective_record(head)?;
        if !self.store.has_path(pending_path(head))? {
            return Ok(None);
        }
        let pending: Pending = self.store.read_json(pending_path(head))?;
        pending.validate(&self.store, head)?;
        let plan = pending.plan;
        if self.store.state()?.head != head
            || plan.project != self.project.id
            || plan.instance != self.project.instance_id
            || plan.view != self.view.id
            || self.scan_view_readonly()?.manifest != plan.expected
            || self.rules_changed(&plan.ignores)?
        {
            return Err(Error::RecoveryPending);
        }
        self.store
            .check_history_boundary(plan.target_sequence, &plan.paths)?;
        Ok(Some(plan))
    }

    /// Whether the rules are other ones than when `ignores` was planned. A
    /// file that looks private may have come or gone.
    fn rules_changed(&self, ignores: &[String]) -> Result<bool> {
        let now = self.view_policy()?.left_out();
        let looks = |rule: &String| crate::secrets::by_name(rule);
        let all = self.leaves_out()?;
        Ok(!now.iter().all(|rule| ignores.contains(rule))
            || !ignores.iter().all(|rule| all.contains(rule) || looks(rule)))
    }

    fn apply_selected(
        &mut self,
        plan: SelectedPlan,
        scan: ScanResult,
        action: &str,
    ) -> Result<SaveResult> {
        if action == "restore" && changed_paths(&plan.expected, &plan.desired).is_empty() {
            return Ok(SaveResult {
                private: Vec::new(),
                left_unsaved: None,
                changed: 0,
                sequence: self.store.snapshot(plan.base)?.sequence,
            });
        }
        self.precheck_materialization(&plan.expected, &plan.desired)?;
        // Freeze the exact accepted scan. Never rescan to authorize replacement.
        for (digest, bytes) in &scan.blobs {
            self.store.install_captured(digest, bytes)?;
        }
        if plan.before != plan.safety {
            let state = self.store.state()?;
            let (snapshot, after, mut updates, required) = self.prepare_snapshot_transaction(
                &state,
                SnapshotRequest {
                    recovery_record: Some(crate::model::RecoveryRecordKind::SelectedPreparation),
                    parent: state.head,
                    actor: &self.project.owner,
                    intent: "automatic safety save before restore",
                    action: "save",
                    paths: changed_paths(&plan.before, &plan.safety),
                    scan: ScanResult {
                        manifest: plan.safety.clone(),
                        blobs: BTreeMap::new(),
                    },
                    advance_head: true,
                },
            )?;
            let pending = Pending::new(plan)?;
            updates.push(Store::mutable_update(pending_path(snapshot.id), &pending)?);
            self.publish_selected_state(state, after, updates, required, None)?;
            crate::fault::point("selected_safety_saved")?;
            return self.finish_selected(pending.plan, action);
        }
        self.finish_selected(plan, action)
    }

    fn finish_selected(&mut self, plan: SelectedPlan, action: &str) -> Result<SaveResult> {
        let state = self.store.state()?;
        let before = self.store.snapshot_manifest(state.head)?;
        if before != plan.safety || self.scan_view_readonly()?.manifest != plan.expected {
            return Err(Error::RecoveryPending);
        }
        let changed = changed_paths(&plan.expected, &plan.desired).len();
        let (snapshot, after, mut updates, required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: Some(crate::model::RecoveryRecordKind::SelectedResult),
                parent: state.head,
                actor: &self.project.owner,
                intent: if action == "undo" {
                    "undo selected recovery"
                } else {
                    "restore selected files"
                },
                action,
                paths: plan.changed(),
                scan: ScanResult {
                    manifest: plan.saved.clone(),
                    blobs: BTreeMap::new(),
                },
                advance_head: true,
            },
        )?;
        updates.push(Store::mutable_update(
            result_path(snapshot.id),
            &SelectiveResult::new(snapshot.id, state.head, plan.paths.clone())?,
        )?);
        let materialization = crate::model::Materialization {
            namespace_protocol: Some(1),
            id: Uuid::new_v4(),
            root: self.root.clone(),
            expected: plan.expected,
            desired: plan.desired,
            ignores: plan.ignores,
            locator: self.locator.clone(),
        };
        *self.store.request_data.borrow_mut() =
            Some(serde_json::json!({"changed":changed,"in_place":true}));
        self.publish_selected_state(state, after, updates, required, Some(materialization))?;
        Ok(SaveResult {
            private: Vec::new(),
            left_unsaved: None,
            changed,
            sequence: snapshot.sequence,
        })
    }

    fn publish_selected_state(
        &mut self,
        state: State,
        after: State,
        mut updates: Vec<MutableUpdate>,
        required: Vec<String>,
        materialization: Option<crate::model::Materialization>,
    ) -> Result<()> {
        let mut view = self.store.view(self.view.id)?;
        if view.version != self.view.version || state.head_version != self.view.version {
            return Err(Error::StaleView);
        }
        view.version = after.head_version;
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            publication: None,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization,
            locator_updates: vec![self.locator_update(&view)],
        })?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(())
    }
}
