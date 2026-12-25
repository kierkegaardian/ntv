use crate::model::Operation;
use crate::requests::RequestReceipt;
use crate::store::Store;
use crate::{Error, Result};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
struct ReceiptRecord {
    fingerprint: String,
    principal: String,
    terminal_transaction_version: u64,
    receipt: RequestReceipt,
}
#[derive(Deserialize)]
struct ProgressRecord {
    fingerprint: String,
    operation: Operation,
    accepted_version: String,
}

impl Store {
    pub(crate) fn verify_requests(&self) -> Result<()> {
        let dir = self.root.join("requests");
        if !self.has_path(&dir)? {
            return Ok(());
        }
        let bad = || Error::Integrity("invalid request history reference".into());
        let state = self.state()?;
        for path in self.data_files(&dir, true)? {
            if path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with(".ntv-tmp-")
            {
                continue;
            }
            let rel = path.as_path().strip_prefix(&dir).map_err(|_| bad())?;
            let parts = rel.iter().collect::<Vec<_>>();
            if parts.len() != 2 {
                return Err(bad());
            }
            let view_id = Uuid::parse_str(parts[0].to_str().ok_or_else(bad)?).map_err(|_| bad())?;
            let view = self.view(view_id)?;
            let filename = parts[1].to_str().ok_or_else(bad)?;
            let (stem, pending) = if let Some(stem) = filename.strip_suffix(".pending.json") {
                (stem, true)
            } else {
                (filename.strip_suffix(".json").ok_or_else(bad)?, false)
            };
            if Uuid::parse_str(stem).map_err(|_| bad())?.to_string() != stem {
                return Err(bad());
            }
            let bytes = self.read_bytes(path.as_path())?;
            let fingerprint = if pending {
                let r: ProgressRecord = serde_json::from_slice(&bytes)?;
                let original: Operation =
                    self.read_json(format!("operations/{:020}.json", r.operation.sequence))?;
                if serde_json::to_value(original)? != serde_json::to_value(r.operation)?
                    || !r.accepted_version.starts_with("v-")
                {
                    return Err(bad());
                }
                r.fingerprint
            } else {
                let r: ReceiptRecord = serde_json::from_slice(&bytes)?;
                if r.principal != view.principal
                    || r.terminal_transaction_version == 0
                    || r.terminal_transaction_version > state.transaction_version
                    || r.receipt.schema_version != 1
                    || !matches!(r.receipt.outcome.as_str(), "completed" | "conflicts")
                    || r.receipt.error.is_some()
                {
                    return Err(bad());
                }
                let op: Operation = self.read_json(format!(
                    "operations/{:020}.json",
                    r.terminal_transaction_version
                ))?;
                let command = r.receipt.command.as_str();
                let valid = match command {
                    "save" => matches!(op.action.as_str(), "save" | "save_work"),
                    "undo" => matches!(op.action.as_str(), "undo" | "undo_work"),
                    "redo" => op.action == "redo",
                    "combine" => matches!(op.action.as_str(), "combine" | "combine_conflict"),
                    "share" => matches!(op.action.as_str(), "share" | "protect"),
                    other => op.action == other,
                } || op.action == format!("{command}_receipt");
                if !valid {
                    return Err(bad());
                }
                r.fingerprint
            };
            if fingerprint.len() != 64 || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad());
            }
        }
        Ok(())
    }
}
