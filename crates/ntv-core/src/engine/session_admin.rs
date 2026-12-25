use super::*;
use crate::authorization::{
    Capability, ExecutionSession, ExecutionStatus, TaskScope, default_capabilities,
};

impl Context {
    pub fn capabilities(
        &self,
        principal: &str,
        set: Option<BTreeSet<Capability>>,
    ) -> Result<BTreeSet<Capability>> {
        self.require_owner()?;
        if !valid_principal(principal) || principal == self.project.owner {
            return Err(Error::InvalidPrincipal);
        }
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut policy = self.store.policy()?;
        if let Some(set) = set {
            self.require_writable()?;
            policy.capabilities.insert(principal.into(), set);
            *policy.revisions.entry(principal.into()).or_default() += 1;
            self.authorization_update(
                "capabilities",
                vec![Store::mutable_update(
                    "policies/current.json".into(),
                    &policy,
                )?],
            )?;
        }
        Ok(policy
            .capabilities
            .get(principal)
            .cloned()
            .unwrap_or_else(default_capabilities))
    }

    pub fn task_scope(&self, name: &str, scope: Option<TaskScope>) -> Result<TaskScope> {
        self.require_owner()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut task = self.store.session(name)?;
        if let Some(scope) = scope {
            self.require_writable()?;
            let policy = self.store.policy()?;
            let mut ceiling = TaskScope::from_policy(&policy, &task.principal);
            ceiling.operations = policy
                .capabilities
                .get(&task.principal)
                .cloned()
                .unwrap_or_else(default_capabilities);
            scope.require_subset(&ceiling)?;
            let a = task.authorization.as_mut().ok_or(Error::UpgradeRequired)?;
            a.scope = scope;
            a.revision += 1;
            self.authorization_update(
                "scope",
                vec![Store::mutable_update(
                    format!("sessions/{name}.json"),
                    &task,
                )?],
            )?;
        }
        Ok(task.authorization.ok_or(Error::UpgradeRequired)?.scope)
    }

    pub fn execution_sessions(&self, name: &str) -> Result<Vec<ExecutionSession>> {
        self.authorize_command("sessions")?;
        let task = self.visible_session(name)?;
        let mut result = Vec::new();
        let directory = self.store.root.join("executions");
        if directory.exists() {
            for path in crate::verify_links::json_files(&directory)? {
                let e: ExecutionSession = serde_json::from_slice(&fs::read(path)?)?;
                if e.assignment_id == task.id
                    && (self.is_owner() || Some(e.id) == self.view.execution_session)
                {
                    result.push(e);
                }
            }
        }
        result.sort_by_key(|e| (e.created_at.clone(), e.id));
        Ok(result)
    }

    pub fn execution_capabilities(&self, id: Uuid) -> Result<BTreeSet<Capability>> {
        let e = self.inspect_execution(id)?;
        if e.status != ExecutionStatus::Active {
            return Ok(BTreeSet::new());
        }
        let task = self.store.session(&e.work_name)?;
        let a = task.authorization.as_ref().ok_or(Error::SessionRevoked)?;
        let ceiling = self
            .store
            .policy()?
            .capabilities
            .get(&task.principal)
            .cloned()
            .unwrap_or_else(default_capabilities);
        Ok(e.scope
            .operations
            .intersection(&a.scope.operations)
            .filter(|c| ceiling.contains(c))
            .copied()
            .collect())
    }

    pub fn inspect_execution(&self, id: Uuid) -> Result<ExecutionSession> {
        self.authorize_command("session_inspect")?;
        if !self.is_owner() && self.view.execution_session != Some(id) {
            return Err(Error::Unavailable);
        }
        self.store.execution(id).map_err(|_| Error::Unavailable)
    }

    pub fn revoke_execution(&self, id: Uuid) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.revoke_execution_locked(id, "session_revoke")
    }

    pub(super) fn revoke_execution_locked(&self, id: Uuid, action: &str) -> Result<()> {
        let mut e = self.store.execution(id).map_err(|_| Error::Unavailable)?;
        if e.status == ExecutionStatus::Revoked {
            return Ok(());
        }
        let mut task = self.store.session(&e.work_name)?;
        let a = task.authorization.as_mut().ok_or(Error::UpgradeRequired)?;
        if a.active_session != Some(id) {
            return Err(Error::Integrity("invalid active session binding".into()));
        }
        a.active_session = None;
        e.status = ExecutionStatus::Revoked;
        e.revision += 1;
        self.authorization_update(
            action,
            vec![
                Store::mutable_update(format!("sessions/{}.json", task.name), &task)?,
                Store::mutable_update(format!("executions/{id}.json"), &e)?,
            ],
        )
    }

    pub(super) fn authorization_update(
        &self,
        action: &str,
        updates: Vec<MutableUpdate>,
    ) -> Result<()> {
        let state = self.store.state()?;
        let (after, required) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            action,
            "update owner-managed authorization",
            Vec::new(),
        )?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })
    }

    pub(super) fn retire_execution(
        &self,
        task: &mut Session,
        updates: &mut Vec<MutableUpdate>,
    ) -> Result<()> {
        if let Some(a) = &mut task.authorization
            && let Some(id) = a.active_session.take()
        {
            let mut e = self.store.execution(id)?;
            e.status = ExecutionStatus::Revoked;
            e.revision += 1;
            updates.push(Store::mutable_update(format!("executions/{id}.json"), &e)?);
        }
        Ok(())
    }
}
