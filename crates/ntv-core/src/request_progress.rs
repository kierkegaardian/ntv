use crate::model::{JournalPayload, Operation};
use crate::requests::RequestSpec;
use crate::store::Store;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Progress {
    fingerprint: String,
    operation: Operation,
    accepted_version: String,
}

impl Store {
    pub(crate) fn request_progress(&self) -> Result<Option<Operation>> {
        let Some(spec) = self.request.borrow().clone() else {
            return Ok(None);
        };
        let path = format!("requests/{}/{}.pending.json", spec.view, spec.id);
        if !self.root.join(&path).try_exists()? {
            return Ok(None);
        }
        let progress: Progress = self.read_json(path)?;
        if progress.fingerprint != spec.fingerprint {
            return Err(Error::RequestMismatch);
        }
        if self.version_token(spec.view, None, &[])? != progress.accepted_version {
            return Err(Error::StaleView);
        }
        Ok(Some(progress.operation))
    }

    pub(crate) fn attach_progress(
        &self,
        payload: &mut JournalPayload,
        spec: &RequestSpec,
        op: &Operation,
    ) -> Result<()> {
        if !matches!(
            (spec.command.as_str(), op.action.as_str()),
            ("undo", "save" | "save_work")
                | ("restore", "save")
                | ("combine", "save")
                | ("refresh", "refresh_capture")
        ) {
            return Ok(());
        }
        payload.updates.push(Store::mutable_update(
            format!("requests/{}/{}.pending.json", spec.view, spec.id),
            &Progress {
                fingerprint: spec.fingerprint.clone(),
                operation: op.clone(),
                accepted_version: self.version_token(
                    spec.view,
                    Some(&payload.resulting_state),
                    &payload.updates,
                )?,
            },
        )?);
        Ok(())
    }

    /// Unfinished request records of this view (no terminal `<id>.json`), each
    /// with its progress. Malformed record names fail `Integrity`.
    fn unfinished_requests(&self, view: uuid::Uuid) -> Result<Vec<(uuid::Uuid, Progress)>> {
        let directory = self.root.join(format!("requests/{view}"));
        if !self.has_path(&directory)? {
            return Ok(Vec::new());
        }
        let mut records = Vec::new();
        for path in self.data_files(&directory, false)? {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::Integrity("unreadable request record name".into()))?;
            let Some(id) = name.strip_suffix(".pending.json") else {
                continue;
            };
            let id = id
                .parse::<uuid::Uuid>()
                .ok()
                .filter(|u| u.to_string() == id)
                .ok_or_else(|| Error::Integrity("invalid pending request record name".into()))?;
            if self.has_path(directory.join(format!("{id}.json")))? {
                continue;
            }
            let damaged = |_| Error::Integrity("unreadable pending request record".into());
            let progress: Progress = self
                .read_json(format!("requests/{view}/{id}.pending.json"))
                .map_err(damaged)?;
            // Same linkage check as verify: the embedded operation must equal
            // its immutable record.
            let original: crate::model::Operation = self
                .read_json(format!(
                    "operations/{:020}.json",
                    progress.operation.sequence
                ))
                .map_err(damaged)?;
            if serde_json::to_value(original)? != serde_json::to_value(&progress.operation)?
                || !version_form(&progress.accepted_version)
                || progress.fingerprint.len() != 64
                || !progress.fingerprint.bytes().all(lower_hex)
            {
                return Err(Error::Integrity(
                    "pending request record does not match its operation".into(),
                ));
            }
            records.push((id, progress));
        }
        Ok(records)
    }

    /// The one unfinished request of this view recorded with these exact
    /// arguments, so a plain retry can finish it without a copied identifier.
    /// A request that can no longer continue (the view has moved on) returns
    /// `None`; the caller then starts a new request. Malformed record names or
    /// several continuable matches (possible in work views) fail rather than guess.
    pub(crate) fn resumable_request(
        &self,
        view: uuid::Uuid,
        fingerprint: &str,
    ) -> Result<Option<uuid::Uuid>> {
        let current = self.version_token(view, None, &[])?;
        let matches: Vec<_> = self
            .unfinished_requests(view)?
            .into_iter()
            // Only a request that can still continue from the current version;
            // an abandoned one must not block every later plain retry.
            .filter(|(_, p)| p.fingerprint == fingerprint && p.accepted_version == current)
            .collect();
        match matches.as_slice() {
            [] => Ok(None),
            [(id, _)] => Ok(Some(*id)),
            // Two unfinished requests that both continue from here: never
            // guess which one to finish.
            _ => Err(Error::Message(
                "several interrupted requests have these arguments; repeat the command with --request-id ID of the one to finish (shown with --verbose when it ran)".into(),
            )),
        }
    }

    /// How many unfinished requests of this view can still continue from its
    /// current version (`admin resume` asks for a repeat only then).
    pub(crate) fn continuable_requests(&self, view: uuid::Uuid) -> Result<usize> {
        let current = self.version_token(view, None, &[])?;
        Ok(self
            .unfinished_requests(view)?
            .iter()
            .filter(|(_, p)| p.accepted_version == current)
            .count())
    }
}

/// The exact version-token form (`v-` and 32 lowercase hex digits).
fn version_form(token: &str) -> bool {
    token
        .strip_prefix("v-")
        .is_some_and(|hex| hex.len() == 32 && hex.bytes().all(lower_hex))
}

/// Generated digests are lowercase hexadecimal.
fn lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}
