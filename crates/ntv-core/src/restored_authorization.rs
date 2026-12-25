use crate::Result;
use crate::authorization::ExecutionStatus;
use crate::model::{FORMAT_VERSION, JournalPayload, Operation, Session};
use crate::store::Store;
use std::fs;
use uuid::Uuid;

impl Store {
    /// Runs only in the fresh restore staging store, before publication. Former
    /// absolute roots are retained for provenance, never adopted as scan targets.
    pub(crate) fn reset_restored_authorization(&self) -> Result<()> {
        let mut project = self.project()?;
        let _lock = self.lock()?;
        project.historical_work_roots = true;
        if project.format >= 3 {
            project.instance_id = Some(Uuid::new_v4());
        }
        let mut updates = vec![Self::mutable_update("project.json".into(), &project)?];
        for path in crate::verify_links::json_files(&self.root.join("sessions"))? {
            let mut task: Session = serde_json::from_slice(&fs::read(path)?)?;
            if let Some(a) = &mut task.authorization {
                a.active_session = None;
                a.pending_handoff = None;
                a.root_instance = None;
                a.revision += 1;
            }
            updates.push(Self::mutable_update(
                format!("sessions/{}.json", task.name),
                &task,
            )?);
        }
        let dir = self.root.join("executions");
        if dir.exists() {
            for path in crate::verify_links::json_files(&dir)? {
                let mut e: crate::authorization::ExecutionSession =
                    serde_json::from_slice(&fs::read(path)?)?;
                if e.status == ExecutionStatus::Active {
                    e.status = ExecutionStatus::Revoked;
                    e.revision += 1;
                }
                updates.push(Self::mutable_update(
                    format!("executions/{}.json", e.id),
                    &e,
                )?);
            }
        }
        let state = self.state()?;
        let op = Operation {
            combined: None,
            message: None,
            navigation: None,
            evidence: None,
            format: FORMAT_VERSION,
            attribution: None,
            sequence: state.next_operation,
            actor: project.owner,
            action: "restore_authorization_reset".into(),
            intent: "restored agent access is inactive; issue new saved-only access".into(),
            time: Self::now(),
            affected_paths: Vec::new(),
            base_state: Some(state.head),
            resulting_state: Some(state.head),
        };
        let required_files = vec![self.install_operation(&op)?];
        let mut after = state.clone();
        after.transaction_version += 1;
        after.next_operation += 1;
        self.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })
    }
}
