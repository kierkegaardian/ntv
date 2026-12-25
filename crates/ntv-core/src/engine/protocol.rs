use super::*;
use crate::requests::{RequestReceipt, RequestSpec};
use serde_json::Value;

impl Context {
    pub fn version_token(&self) -> Result<String> {
        self.store.version_token(self.view.id, None, &[])
    }
    /// The project's last save. Also after a request finished, when taking
    /// the lock says that it did; one file is read, which is replaced whole.
    pub fn newest(&self) -> Result<Uuid> {
        Ok(self.store.state()?.head)
    }
    pub fn expect_version(&self, version: &str) {
        *self.store.expected.borrow_mut() = Some((self.view.id, version.into()));
    }

    pub fn request(
        &self,
        command: &str,
        id: Uuid,
        arguments: &Value,
    ) -> Result<Option<RequestReceipt>> {
        self.authorize_command(command)?;
        let _lock = self.store.lock_for_replay()?;
        if command == "archive-run" {
            let grant = (*self.store.archive_grant.borrow()).ok_or(Error::OperationDenied)?;
            self.archive_check_grant(grant)?;
        }
        let spec = RequestSpec {
            id,
            command: command.into(),
            fingerprint: blake3::hash(&serde_json::to_vec(arguments)?)
                .to_hex()
                .to_string(),
            view: self.view.id,
            principal: self.view.principal.clone(),
        };
        let replay = self.store.replay(&spec)?;
        self.store.internal_navigation_request.set(false);
        *self.store.request.borrow_mut() = Some(spec);
        Ok(replay)
    }

    /// Find an interrupted request with these exact arguments (see
    /// `Store::resumable_request`); read-only.
    pub fn resumable_request(&self, command: &str, arguments: &Value) -> Result<Option<Uuid>> {
        self.authorize_command(command)?;
        let _lock = self.store.lock_for_replay()?;
        let fingerprint = blake3::hash(&serde_json::to_vec(arguments)?)
            .to_hex()
            .to_string();
        self.store.resumable_request(self.view.id, &fingerprint)
    }

    /// Whether the accepted request already made durable progress (it is being
    /// finished, not started). Read-only.
    pub fn request_in_progress(&self) -> Result<bool> {
        let _lock = self.store.lock_for_replay()?;
        Ok(self.store.request_progress()?.is_some())
    }

    pub fn request_result(&self) -> Result<Option<RequestReceipt>> {
        let _lock = self.store.lock_for_replay()?;
        match self.store.request.borrow().as_ref() {
            Some(s) => self.store.replay(s),
            None => Ok(None),
        }
    }

    /// The recorded result of the request that has just run; records one when
    /// it changed nothing. `NotShown`: it is recorded, but cannot be read.
    pub fn finish_noop_request(
        &self,
        data: Value,
        outcome: &str,
    ) -> Result<Option<RequestReceipt>> {
        if let Some(receipt) = self.store.terminal_result.borrow_mut().take() {
            return Ok(Some(receipt));
        }
        let recorded = || {
            self.request_result().map_err(|e| match e {
                Error::RecoveryPending | Error::Busy => e,
                e => Error::NotShown(Box::new(e)),
            })
        };
        if let Some(receipt) = recorded()? {
            return Ok(Some(receipt));
        }
        let Some(spec) = self.store.request.borrow().clone() else {
            return Ok(None);
        };
        let _lock = self.store.lock()?;
        self.store.recover()?;
        *self.store.request_data.borrow_mut() = Some(data);
        let state = self.store.state()?;
        let (after, required) = self.install_metadata_operation(
            &state,
            &self.view.principal,
            &format!("{}_receipt", spec.command),
            "record completed request",
            Vec::new(),
        )?;
        if outcome == "conflicts"
            && let Some(value) = self.store.request_data.borrow_mut().as_mut()
        {
            value["pending_conflicts"] = serde_json::json!(true);
        }
        self.store.apply_transaction(JournalPayload {
            publication: None,
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: after,
            required_files: required,
            updates: Vec::new(),
            materialization: None,
            locator_updates: Vec::new(),
        })?;
        recorded()
    }
}
