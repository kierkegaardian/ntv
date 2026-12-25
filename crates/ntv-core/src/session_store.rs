use uuid::Uuid;

use crate::authorization::{
    Capability, ExecutionSession, ExecutionStatus, TaskScope, default_capabilities,
};
use crate::model::{Policy, Session, ViewKind, ViewRecord};
use crate::store::Store;
use crate::{Error, Result};

impl Store {
    pub(crate) fn execution(&self, id: Uuid) -> Result<ExecutionSession> {
        self.read_json(format!("executions/{id}.json"))
    }

    pub(crate) fn active_execution(&self, view: &ViewRecord) -> Result<ExecutionSession> {
        let e = self.execution(view.execution_session.ok_or(Error::SessionRevoked)?)?;
        let task = self.session(view.work_name.as_deref().ok_or(Error::InvalidLocator)?)?;
        let a = task.authorization.as_ref().ok_or(Error::SessionRevoked)?;
        if e.status != ExecutionStatus::Active
            || a.active_session != Some(e.id)
            || e.assignment_id != task.id
            || e.view_id != view.id
            || e.root != view.root
            || task.view_id != view.id
            || e.work_name != task.name
            || Some(e.instance_id) != self.project()?.instance_id
        {
            return Err(Error::SessionRevoked);
        }
        Ok(e)
    }

    pub(crate) fn check_view_access(&self, id: Uuid, command: Option<&str>) -> Result<()> {
        let view = self.view(id)?;
        if view.kind == ViewKind::Owner {
            return Ok(());
        }
        if self.project()?.format < 3 {
            // Legacy formats have no command capabilities. A named command
            // gets the refusal it always met later, now before recovery state
            // (NTV-018): only reads work there; everything else a work may
            // do needs an upgrade (review, writes, publication, work run),
            // and the rest is the owner's.
            return match command {
                None => Ok(()),
                Some(c) if LEGACY_WORK_READS.contains(&c) => Ok(()),
                Some("work-run" | "work-run-save") => Err(Error::UpgradeRequired),
                Some(c) if command_capability(c).is_some() => Err(Error::UpgradeRequired),
                Some(_) => Err(Error::OwnerOnly),
            };
        }
        let e = self.active_execution(&view)?;
        if let Some(command) = command {
            if command == "archive-run" {
                for path in crate::verify_links::json_files(&self.root.join("retention/grants"))? {
                    let grant: crate::retention::ArchiveGrant =
                        serde_json::from_slice(&std::fs::read(path)?)?;
                    if grant.session == e.id
                        && !grant.revoked
                        && Some(grant.instance_id) == self.project()?.instance_id
                    {
                        return Ok(());
                    }
                }
                return Err(Error::OperationDenied);
            }
            // `work run --save` inspects the work, then saves: both are
            // checked before anything runs (NTV-018).
            let needed = match command {
                "work-run" => vec![Capability::Inspect],
                "work-run-save" => vec![Capability::Inspect, Capability::Save],
                _ => vec![command_capability(command).ok_or(Error::OperationDenied)?],
            };
            let policy = self.policy()?;
            let task = self.session(&e.work_name)?;
            let a = task.authorization.as_ref().ok_or(Error::SessionRevoked)?;
            let caps = policy
                .capabilities
                .get(&task.principal)
                .cloned()
                .unwrap_or_else(default_capabilities);
            if needed.iter().any(|cap| {
                !caps.contains(cap)
                    || !a.scope.operations.contains(cap)
                    || !e.scope.operations.contains(cap)
            }) {
                return Err(Error::OperationDenied);
            }
            if needed.iter().any(|cap| *cap != Capability::Inspect)
                && (e.task_revision != a.revision
                    || e.policy_revision != *policy.revisions.get(&task.principal).unwrap_or(&0))
            {
                return Err(Error::RefreshRequired);
            }
        }
        Ok(())
    }

    pub(crate) fn task_policy(
        &self,
        task: &Session,
        execution: Option<&TaskScope>,
    ) -> Result<Policy> {
        let policy = self.policy()?;
        let Some(a) = &task.authorization else {
            return Ok(policy);
        };
        Ok(crate::scope::intersect_policy(
            &policy,
            &task.principal,
            &a.scope,
            execution,
        ))
    }

    pub(crate) fn view_policy(&self, view: &ViewRecord) -> Result<Policy> {
        if view.kind == ViewKind::Owner || self.project()?.format < 3 {
            return self.policy();
        }
        let e = self.active_execution(view)?;
        self.task_policy(&self.session(&e.work_name)?, Some(&e.scope))
    }
}

/// Commands a work view of a format 1-2 store can still run (reads).
const LEGACY_WORK_READS: &[&str] = &[
    "doctor",
    "status",
    "works",
    "inspect",
    "sessions",
    "session_inspect",
    "list",
    "read",
    "search",
    "diff",
    "history",
    "conflicts",
];

/// A new command is denied until explicitly assigned a capability here.
pub(crate) fn command_capability(command: &str) -> Option<Capability> {
    match command {
        "doctor" | "status" | "works" | "inspect" | "sessions" | "session_inspect" | "list"
        | "read" | "search" | "diff" | "history" | "conflicts" | "review" | "messages" => {
            Some(Capability::Inspect)
        }
        "save" | "say" => Some(Capability::Save),
        "undo" | "redo" => Some(Capability::Undo),
        "close" => Some(Capability::Close),
        "restore" => Some(Capability::Restore),
        "artifact" => Some(Capability::Artifact),
        "export-git" => Some(Capability::ExportGit),
        _ => None,
    }
}
