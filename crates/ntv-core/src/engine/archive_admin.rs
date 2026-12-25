use super::*;
use crate::retention::*;

impl Context {
    pub fn archive_authorize(
        &self,
        selection: ArchiveSelection,
        expected_plan: &str,
        session: Uuid,
    ) -> Result<Uuid> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let plan = self.archive_preview(selection)?;
        if plan.id != expected_plan {
            return Err(Error::StaleView);
        }
        let execution = self.store.execution(session)?;
        self.store
            .active_execution(&self.store.view(execution.view_id)?)?;
        let grant = ArchiveGrant {
            id: Uuid::new_v4(),
            session,
            instance_id: plan.instance_id,
            plan,
            revoked: false,
            completed: false,
        };
        self.archive_metadata(
            "archive-authorize",
            vec![Store::mutable_update(
                format!("retention/grants/{}.json", grant.id),
                &grant,
            )?],
            serde_json::json!({"grant":grant.id}),
        )?;
        Ok(grant.id)
    }

    pub fn archive_check_grant(&self, id: Uuid) -> Result<()> {
        self.load_archive_grant(id)?;
        *self.store.archive_grant.borrow_mut() = Some(id);
        Ok(())
    }

    fn load_archive_grant(&self, id: Uuid) -> Result<ArchiveGrant> {
        let grant: ArchiveGrant = self
            .store
            .read_json(format!("retention/grants/{id}.json"))
            .map_err(|_| Error::OperationDenied)?;
        if grant.revoked || Some(grant.instance_id) != self.project.instance_id {
            return Err(Error::OperationDenied);
        }
        let execution = self
            .store
            .execution(grant.session)
            .map_err(|_| Error::OperationDenied)?;
        self.store
            .active_execution(&self.store.view(execution.view_id)?)
            .map_err(|_| Error::OperationDenied)?;
        if !self.is_owner() && self.view.execution_session != Some(grant.session) {
            return Err(Error::OperationDenied);
        }
        Ok(grant)
    }

    pub fn archive_run(&self, id: Uuid) -> Result<String> {
        self.authorize_command("archive-run")?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.archive_check_grant(id)?;
        let grant = self.load_archive_grant(id)?;
        if grant.completed {
            return Ok(grant.plan.id);
        }
        self.archive_execute_plan(grant.plan.clone(), Some(grant))
            .map_err(|e| {
                if self.is_owner() {
                    e
                } else {
                    match e {
                        Error::StaleView | Error::RecoveryPending | Error::UpgradeRequired => e,
                        _ => Error::OperationDenied,
                    }
                }
            })
    }

    pub fn archive_revoke(&self, id: Uuid) -> Result<()> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut grant: ArchiveGrant = self
            .store
            .read_json(format!("retention/grants/{id}.json"))?;
        grant.revoked = true;
        self.archive_metadata(
            "archive-revoke",
            vec![Store::mutable_update(
                format!("retention/grants/{id}.json"),
                &grant,
            )?],
            serde_json::json!({"revoked":true}),
        )
    }

    pub fn archives(&self) -> Result<RetentionCatalog> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.store.retention()
    }

    pub(super) fn archive_metadata(
        &self,
        action: &str,
        updates: Vec<MutableUpdate>,
        data: serde_json::Value,
    ) -> Result<()> {
        self.require_writable()?;
        *self.store.request_data.borrow_mut() = Some(data);
        let state = self.store.state()?;
        let (after, required) = self.install_metadata_operation(
            &state,
            &self.view.principal,
            action,
            "owner-authorized history archive operation",
            Vec::new(),
        )?;
        self.store.apply_transaction(JournalPayload {
            format: 1,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })
    }
}
