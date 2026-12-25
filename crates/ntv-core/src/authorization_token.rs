use crate::model::{MutableUpdate, Session, ViewKind};
use crate::store::Store;
use crate::{Error, Result};
use base64::Engine;
use uuid::Uuid;

impl Store {
    pub(crate) fn authorization_revision(
        &self,
        id: Uuid,
        updates: &[MutableUpdate],
    ) -> Result<Option<String>> {
        let view = self.view(id)?;
        if view.kind == ViewKind::Owner || self.project()?.format < 3 {
            return Ok(None);
        }
        let name = view.work_name.as_deref().ok_or(Error::InvalidLocator)?;
        let task_path = format!("sessions/{name}.json");
        let task: Session = match updates.iter().find(|u| u.relative_path == task_path) {
            Some(u) => serde_json::from_slice(
                &base64::engine::general_purpose::STANDARD
                    .decode(&u.bytes_base64)
                    .map_err(|_| Error::RecoveryPending)?,
            )?,
            None => self.session(name)?,
        };
        let e_id = view.execution_session.ok_or(Error::SessionRevoked)?;
        let e_path = format!("executions/{e_id}.json");
        let e = match updates.iter().find(|u| u.relative_path == e_path) {
            Some(u) => serde_json::from_slice(
                &base64::engine::general_purpose::STANDARD
                    .decode(&u.bytes_base64)
                    .map_err(|_| Error::RecoveryPending)?,
            )?,
            None => self.execution(e_id)?,
        };
        let a = task.authorization.as_ref().ok_or(Error::SessionRevoked)?;
        let bytes = serde_json::to_vec(&(
            task.id,
            a.revision,
            a.active_session,
            e.id,
            e.revision,
            e.status,
        ))?;
        Ok(Some(blake3::hash(&bytes).to_hex().to_string()))
    }
}
