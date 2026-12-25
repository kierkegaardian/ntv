use super::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct WorkInfo {
    pub name: String,
    pub intent: String,
    pub directory: PathBuf,
    pub status: SessionStatus,
    pub refresh_required: bool,
    pub session_id: Option<Uuid>,
    pub pending_handoff: Option<Uuid>,
    pub next_action: String,
}

impl Context {
    pub(super) fn visible_session(&self, name: &str) -> Result<Session> {
        let session = self.store.session(name).map_err(|e| {
            if self.is_owner() {
                e
            } else {
                Error::Unavailable
            }
        })?;
        if !self.is_owner()
            && (session.principal != self.view.principal
                || (self.project.format >= 3 && session.view_id != self.view.id))
        {
            return Err(Error::Unavailable);
        }
        Ok(session)
    }

    pub fn works(&self) -> Result<Vec<WorkInfo>> {
        self.authorize_command("works")?;
        let mut result = Vec::new();
        for entry in fs::read_dir(self.store.root.join("sessions"))? {
            let path = entry?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let session: Session = serde_json::from_slice(&fs::read(path)?)?;
            if self.is_owner()
                || (session.principal == self.view.principal
                    && (self.project.format < 3 || session.view_id == self.view.id))
            {
                result.push(self.inspect(&session.name)?);
            }
        }
        result.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(result)
    }

    pub fn inspect(&self, name: &str) -> Result<WorkInfo> {
        self.authorize_command("inspect")?;
        let s = self.visible_session(name)?;
        let mut refresh = s.policy_revision
            != Some(
                *self
                    .store
                    .policy()?
                    .revisions
                    .get(&s.principal)
                    .unwrap_or(&0),
            );
        // Archived history the work has not taken in yet needs a refresh too.
        // (History archiving exists from store format 4.)
        // (Only open work can be refreshed.)
        if self.project.format >= 4
            && matches!(s.status, SessionStatus::Active | SessionStatus::Conflicted)
        {
            refresh |= match self.store.require_refreshed_history(&s) {
                Ok(()) => false,
                Err(Error::RefreshRequired) => true,
                Err(e) => return Err(e),
            };
        }
        let session_id = s.authorization.as_ref().and_then(|a| a.active_session);
        let pending_handoff = s.authorization.as_ref().and_then(|a| a.pending_handoff);
        if let Some(id) = session_id {
            let e = self.store.execution(id)?;
            refresh |= s
                .authorization
                .as_ref()
                .is_some_and(|a| a.revision != e.task_revision);
        }
        let action = if pending_handoff.is_some() {
            format!(
                "decide the access replacement: ntv work handoff inspect {}",
                s.name
            )
        } else if self.project.format >= 3
            && session_id.is_none()
            && !matches!(s.status, SessionStatus::Closed | SessionStatus::Combined)
        {
            format!(
                "ask the owner for agent access: ntv work access issue {}",
                s.name
            )
        } else if refresh {
            format!("ask the owner to update it: ntv work refresh {}", s.name)
        } else {
            match s.status {
                SessionStatus::Active => format!(
                    "save progress in the work directory, then combine: ntv work combine {}",
                    s.name
                ),
                SessionStatus::Conflicted => format!(
                    "decide each conflict: ntv work show {}, then ntv work resolve",
                    s.name
                ),
                SessionStatus::Combined | SessionStatus::Closed => {
                    "start new work for further changes: ntv work new".into()
                }
            }
        };
        Ok(WorkInfo {
            name: s.name,
            intent: s.intent,
            directory: s.root,
            status: s.status,
            refresh_required: refresh,
            session_id,
            pending_handoff,
            next_action: action,
        })
    }

    pub fn close(&self, name: &str) -> Result<()> {
        self.authorize_command("close")?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.close_locked(
            name,
            "close",
            "close work while retaining its directory and history",
            None,
        )
    }

    /// Close under the lock, recording `action` (with `evidence`, if any).
    pub(super) fn close_locked(
        &self,
        name: &str,
        action: &str,
        intent: &str,
        evidence: Option<crate::model::Evidence>,
    ) -> Result<()> {
        let mut session = self.visible_session(name)?;
        if session
            .authorization
            .as_ref()
            .is_some_and(|a| a.pending_handoff.is_some())
        {
            return Err(Error::RecoveryPending);
        }
        if session.status == SessionStatus::Closed {
            return Ok(());
        }
        let state = self.store.state()?;
        session.status = SessionStatus::Closed;
        session.version += 1;
        let mut view = self.store.view(session.view_id)?;
        view.version = session.version;
        let (state_after, required) = self.install_recorded_operation(
            &state,
            &self.view.principal,
            action,
            intent,
            Vec::new(),
            evidence,
            Vec::new(),
        )?;
        let mut updates = Vec::new();
        self.retire_execution(&mut session, &mut updates)?;
        updates.extend([
            Store::mutable_update(format!("sessions/{name}.json"), &session)?,
            Store::mutable_update(format!("views/{}.json", view.id), &view)?,
        ]);
        self.store.apply_transaction(JournalPayload {
            publication: None,
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates,
            materialization: None,
            // Closing revokes command authority; it never needs to inspect or
            // modify a directory, including historical roots from a backup.
            locator_updates: Vec::new(),
        })
    }
}
