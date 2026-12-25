use crate::Result;
use crate::authorization::OperationAttribution;
use crate::model::{JournalPayload, Session};
use crate::store::Store;
use base64::Engine;

impl Store {
    pub(crate) fn sync_execution_updates(&self, payload: &mut JournalPayload) -> Result<()> {
        let mut extra = Vec::new();
        for update in &payload.updates {
            if !update.relative_path.starts_with("sessions/") {
                continue;
            }
            let s: Session = serde_json::from_slice(
                &base64::engine::general_purpose::STANDARD
                    .decode(&update.bytes_base64)
                    .map_err(|_| crate::Error::RecoveryPending)?,
            )?;
            let Some(a) = &s.authorization else {
                continue;
            };
            let Some(id) = a.active_session else {
                continue;
            };
            let path = format!("executions/{id}.json");
            if payload.updates.iter().any(|u| u.relative_path == path) {
                continue;
            }
            let mut e = self.execution(id)?;
            if let Some(delivered) = s.delivered_manifest {
                e.delivered_manifest = delivered;
            }
            extra.push(Store::mutable_update(path, &e)?);
        }
        payload.updates.extend(extra);
        Ok(())
    }

    pub(crate) fn operation_attribution(&self) -> Result<Option<OperationAttribution>> {
        if let Some(value) = self.attribution_override.borrow().clone() {
            return Ok(Some(value));
        }
        let Some((view, _)) = self.authorization.borrow().clone() else {
            return Ok(None);
        };
        let view = self.view(view)?;
        if let Some(id) = view.execution_session {
            let e = self.execution(id)?;
            return Ok(Some(OperationAttribution {
                assignment_id: e.assignment_id,
                session_id: Some(e.id),
                source_session: None,
                identity: e.identity,
            }));
        }
        Ok(None)
    }
}
