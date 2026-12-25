use crate::model::{JournalPayload, Operation, Policy, State, ViewKind, ViewRecord};
use crate::store::Store;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::RefCell, path::PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestReceipt {
    pub schema_version: u32,
    pub command: String,
    pub outcome: String,
    pub data: Value,
    pub error: Option<Value>,
}

#[derive(Clone)]
pub(crate) struct RequestSpec {
    pub id: Uuid,
    pub command: String,
    pub fingerprint: String,
    pub view: Uuid,
    pub principal: String,
}

#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_grant: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    authorization_revision: Option<String>,
    fingerprint: String,
    principal: String,
    policy_revision: Option<u64>,
    terminal_transaction_version: u64,
    receipt: RequestReceipt,
}

pub(crate) type RequestSlot = RefCell<Option<RequestSpec>>;

impl Store {
    pub(crate) fn capture_terminal_result(&self) -> Result<()> {
        let Some(spec) = self.request.borrow().clone() else {
            return Ok(());
        };
        if spec.command != "close" {
            return Ok(());
        }
        let record: Record = self.read_json(self.request_path(&spec))?;
        if self.state()?.transaction_version < record.terminal_transaction_version {
            return Err(Error::RecoveryPending);
        }
        *self.terminal_result.borrow_mut() = Some(record.receipt);
        Ok(())
    }

    fn request_path(&self, spec: &RequestSpec) -> PathBuf {
        PathBuf::from(format!("requests/{}/{}.json", spec.view, spec.id))
    }

    pub(crate) fn replay(&self, spec: &RequestSpec) -> Result<Option<RequestReceipt>> {
        self.check_view_access(spec.view, Some(&spec.command))?;
        if spec.command == "archive-delete" {
            if self
                .root
                .join(format!("retention/cancelled-deletions/{}.json", spec.id))
                .try_exists()?
            {
                return Err(Error::OperationDenied);
            }
            if self.archive_deletion_pending()? {
                return Err(Error::RecoveryPending);
            }
        }
        let path = self.request_path(spec);
        if !self.root.join(&path).try_exists()? {
            return Ok(None);
        }
        let record: Record = self.read_json(path)?;
        if spec.command == "archive-run" {
            let id = record.archive_grant.ok_or(Error::OperationDenied)?;
            let grant: crate::retention::ArchiveGrant =
                self.read_json(format!("retention/grants/{id}.json"))?;
            if grant.revoked
                || Some(grant.instance_id) != self.project()?.instance_id
                || self.view(spec.view)?.execution_session != Some(grant.session)
                || *self.archive_grant.borrow() != Some(id)
            {
                return Err(Error::OperationDenied);
            }
        }
        if record.fingerprint != spec.fingerprint || record.principal != spec.principal {
            return Err(Error::RequestMismatch);
        }
        if self.state()?.transaction_version < record.terminal_transaction_version {
            return Err(Error::RecoveryPending);
        }
        let view = self.view(spec.view)?;
        if view.principal != spec.principal {
            return Err(Error::Unavailable);
        }
        // Results contain paths and work details. A changed principal policy
        // cannot use replay to retrieve an older authorized projection.
        if view.kind == ViewKind::Work {
            let session = self.session(view.work_name.as_deref().ok_or(Error::InvalidLocator)?)?;
            if record.policy_revision != session.policy_revision
                || session.policy_revision
                    != Some(*self.policy()?.revisions.get(&view.principal).unwrap_or(&0))
            {
                return Err(Error::RefreshRequired);
            }
        }
        if record.authorization_revision != self.authorization_revision(spec.view, &[])? {
            return Err(Error::RefreshRequired);
        }
        crate::fault::point("receipt_ready")?;
        Ok(Some(record.receipt))
    }

    pub(crate) fn request_check(&self) -> Result<()> {
        if let Some(spec) = self.request.borrow().as_ref()
            && self.replay(spec)?.is_some()
        {
            return Err(Error::RequestReplayed);
        }
        if self.handoff_continuation()? || self.request_progress()?.is_some() {
            self.expected.borrow_mut().take();
        }
        if let Some((view, expected)) = self.expected.borrow_mut().take()
            && self.version_token(view, None, &[])? != expected
        {
            return Err(Error::StaleView);
        }
        Ok(())
    }

    pub(crate) fn version_token(
        &self,
        id: Uuid,
        state: Option<&State>,
        updates: &[crate::model::MutableUpdate],
    ) -> Result<String> {
        use base64::Engine;
        let mut view = None;
        let mut policy = self.policy()?;
        for update in updates {
            if update.relative_path == format!("views/{id}.json") {
                view = Some(serde_json::from_slice(
                    &base64::engine::general_purpose::STANDARD
                        .decode(&update.bytes_base64)
                        .map_err(|_| Error::RecoveryPending)?,
                )?);
            } else if update.relative_path == "policies/current.json" {
                policy = serde_json::from_slice(
                    &base64::engine::general_purpose::STANDARD
                        .decode(&update.bytes_base64)
                        .map_err(|_| Error::RecoveryPending)?,
                )?;
            }
        }
        let view = match view {
            Some(v) => v,
            None => self.view(id)?,
        };
        let version = if view.kind == ViewKind::Owner {
            state.cloned().unwrap_or(self.state()?).transaction_version
        } else {
            view.version
        };
        let original = token(&view, &policy, version)?;
        if let Some(auth) = self.authorization_revision(id, updates)? {
            return Ok(format!(
                "v-{}",
                &blake3::hash(format!("{original}:{auth}").as_bytes()).to_hex()[..32]
            ));
        }
        Ok(original)
    }

    pub(crate) fn attach_request(&self, payload: &mut JournalPayload) -> Result<()> {
        use base64::Engine;
        let Some(spec) = self.request.borrow().clone() else {
            return Ok(());
        };
        let op: Operation = self.read_json(format!(
            "operations/{:020}.json",
            payload.resulting_state.next_operation - 1
        ))?;
        let terminal = match spec.command.as_str() {
            "save" => matches!(op.action.as_str(), "save" | "save_work"),
            "undo" => matches!(op.action.as_str(), "undo" | "undo_work"),
            "redo" => op.action == "redo",
            "combine" => matches!(op.action.as_str(), "combine" | "combine_conflict"),
            "share" => matches!(op.action.as_str(), "share" | "protect"),
            name => op.action == name,
        } || op.action == format!("{}_receipt", spec.command);
        if !terminal {
            return self.attach_progress(payload, &spec, &op);
        }
        let mut data = json!({"changed":op.affected_paths.len()});
        let mut outcome = "completed";
        for update in &payload.updates {
            if update.relative_path.starts_with("sessions/") {
                let s: crate::model::Session = serde_json::from_slice(
                    &base64::engine::general_purpose::STANDARD
                        .decode(&update.bytes_base64)
                        .map_err(|_| Error::RecoveryPending)?,
                )?;
                data["work"] = json!({"name":s.name,"directory":s.root,"status":s.status});
            }
            if update.relative_path.starts_with("conflicts/") {
                let c: crate::model::ConflictSet = serde_json::from_slice(
                    &base64::engine::general_purpose::STANDARD
                        .decode(&update.bytes_base64)
                        .map_err(|_| Error::RecoveryPending)?,
                )?;
                if spec.command != "resolve" && c.conflicts.iter().any(|c| c.resolution.is_none()) {
                    outcome = "conflicts";
                    data["conflicts"] =
                        json!(c.conflicts.iter().map(|c| &c.path).collect::<Vec<_>>());
                }
            }
        }
        if let Some(extra) = self.request_data.borrow().as_ref()
            && let Some(object) = extra.as_object()
        {
            for (k, v) in object {
                data[k] = v.clone();
            }
        }
        if data.get("pending_conflicts").and_then(|v| v.as_bool()) == Some(true) {
            outcome = "conflicts";
        }
        data["version"] = json!(self.version_token(
            spec.view,
            Some(&payload.resulting_state),
            &payload.updates
        )?);
        if matches!(spec.command.as_str(), "restore" | "undo" | "redo") {
            data["request_id"] = json!(spec.id);
        }
        let receipt = RequestReceipt {
            schema_version: 1,
            command: spec.command,
            outcome: outcome.into(),
            data,
            error: None,
        };
        let policy_revision = Some(*self.policy()?.revisions.get(&spec.principal).unwrap_or(&0));
        let record = Record {
            archive_grant: *self.archive_grant.borrow(),
            authorization_revision: self.authorization_revision(spec.view, &payload.updates)?,
            fingerprint: spec.fingerprint,
            principal: spec.principal,
            policy_revision,
            terminal_transaction_version: payload.resulting_state.transaction_version,
            receipt,
        };
        payload.updates.push(Store::mutable_update(
            self.request_path(&RequestSpec {
                command: String::new(),
                fingerprint: String::new(),
                principal: String::new(),
                ..spec
            })
            .to_string_lossy()
            .into_owned(),
            &record,
        )?);
        Ok(())
    }
}

fn token(view: &ViewRecord, policy: &Policy, version: u64) -> Result<String> {
    let bytes = serde_json::to_vec(&(
        view.id,
        &view.principal,
        version,
        policy.revisions.get(&view.principal),
    ))?;
    Ok(format!("v-{}", &blake3::hash(&bytes).to_hex()[..32]))
}
