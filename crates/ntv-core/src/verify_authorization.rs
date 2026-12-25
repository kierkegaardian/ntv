use crate::authorization::{ExecutionSession, ExecutionStatus};
use crate::model::{Operation, Session, SessionStatus, ViewKind};
use crate::store::Store;
use crate::{Error, Result};
use std::collections::BTreeMap;
use uuid::Uuid;

impl Store {
    pub(crate) fn verify_authorization(&self, tasks: &BTreeMap<String, Session>) -> Result<()> {
        if self.project()?.format < 3 {
            return Ok(());
        }
        let bad = || Error::Integrity("invalid task/session authorization reference".into());
        let instance = self.project()?.instance_id.ok_or_else(bad)?;
        let mut executions: BTreeMap<Uuid, ExecutionSession> = BTreeMap::new();
        let dir = self.root.join("executions");
        if self.has_path(&dir)? {
            for path in self.json_files(&dir)? {
                let e: ExecutionSession = serde_json::from_slice(&self.read_bytes(&path)?)?;
                e.scope.validate()?;
                let t = tasks.get(&e.work_name).ok_or_else(bad)?;
                let a = t.authorization.as_ref().ok_or_else(bad)?;
                let v = self.view(e.view_id)?;
                if e.format != 1
                    || e.revision == 0
                    || e.task_revision > a.revision
                    || e.assignment_id != t.id
                    || v.execution_session != Some(e.id)
                    || v.root != e.root
                    || v.principal != t.principal
                    || v.kind != ViewKind::Work
                    || v.work_name.as_ref() != Some(&t.name)
                    || path.file_stem().and_then(|p| p.to_str()) != Some(&e.id.to_string())
                {
                    return Err(bad());
                }
                self.manifest(&e.delivered_manifest)?;
                if e.status == ExecutionStatus::Active {
                    if a.active_session != Some(e.id)
                        || e.instance_id != instance
                        || a.root_instance != Some(instance)
                        || t.view_id != v.id
                        || t.delivered_manifest.as_ref() != Some(&e.delivered_manifest)
                        || matches!(t.status, SessionStatus::Closed | SessionStatus::Combined)
                    {
                        return Err(bad());
                    }
                    if e.task_revision == a.revision {
                        e.scope.require_subset(&a.scope)?;
                    }
                }
                if executions.insert(e.id, e).is_some() {
                    return Err(bad());
                }
            }
        }
        for t in tasks.values() {
            let a = t.authorization.as_ref().ok_or_else(bad)?;
            a.scope.validate()?;
            if a.revision == 0
                || a.active_session.is_some_and(|id| {
                    executions.get(&id).is_none_or(|e| {
                        e.assignment_id != t.id || e.status != ExecutionStatus::Active
                    })
                })
            {
                return Err(bad());
            }
        }
        for path in self.json_files(&self.root.join("operations"))? {
            let o: Operation = serde_json::from_slice(&self.read_bytes(path)?)?;
            if o.sequence >= self.state()?.next_operation {
                continue;
            }
            if let Some(a) = o.attribution {
                if !tasks.values().any(|t| t.id == a.assignment_id) {
                    return Err(bad());
                }
                for id in [a.session_id, a.source_session].into_iter().flatten() {
                    if executions
                        .get(&id)
                        .is_none_or(|e| e.assignment_id != a.assignment_id)
                    {
                        return Err(bad());
                    }
                }
                if let Some(id) = a.session_id
                    && executions[&id].identity != a.identity
                {
                    return Err(bad());
                }
            }
        }
        Ok(())
    }
}
