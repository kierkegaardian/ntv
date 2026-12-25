use super::store::*;
use crate::fsutil::{atomic_write, sync_dir};
use crate::model::{Journal, JournalPayload, MutableUpdate};
use crate::{Error, Result};
use base64::Engine;
use std::fs;

impl Store {
    pub fn apply_transaction(&self, mut payload: JournalPayload) -> Result<()> {
        if let Some(plan) = &payload.materialization {
            match plan.namespace_protocol {
                Some(1) => crate::path::validate_live_manifest(&plan.desired)?,
                Some(2) | None => {}
                _ => {
                    return Err(Error::Integrity(
                        "unsupported materialization namespace".into(),
                    ));
                }
            }
        }
        if let Some(plan) = &payload.materialization {
            crate::materialization::precheck(plan)?;
        }
        self.sync_execution_updates(&mut payload)?;
        self.attach_request(&mut payload)?;
        let payload_bytes = serde_json::to_vec(&payload)?;
        self.refuse_modes_before_format_5(&payload_bytes, &payload.updates)?;
        let journal = Journal {
            checksum: blake3::hash(&payload_bytes).to_hex().to_string(),
            payload,
        };
        let path = self.root.join("transaction.json");
        atomic_write(&path, &serde_json::to_vec(&journal)?, 0o600)
            .and_then(|()| crate::fault::point("journal_prepared"))
            .map_err(|e| match fs::symlink_metadata(&path) {
                Err(gone) if gone.kind() == std::io::ErrorKind::NotFound => e,
                // Once it can be seen, the next command finishes it, whatever
                // failed after that: this is not a change to try again.
                _ => Error::RecoveryPending,
            })?;
        self.finish_journal(&journal).map_err(|e| match e {
            Error::Io(_) => Error::RecoveryPending,
            other => other,
        })?;
        self.capture_terminal_result()?;
        Ok(())
    }

    /// Format 4 stores stay byte-compatible with retained clients: nothing
    /// this journal writes may carry a file mode (`modes::refuse_json_in_format`).
    fn refuse_modes_before_format_5(
        &self,
        payload: &[u8],
        updates: &[MutableUpdate],
    ) -> Result<()> {
        let format = self.store_format()?;
        if crate::model::records_modes(format) {
            return Ok(());
        }
        crate::modes::refuse_json_in_format(format, &serde_json::from_slice(payload)?)?;
        for update in updates {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&update.bytes_base64)
                .map_err(|_| Error::Integrity("invalid journal update encoding".into()))?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                crate::modes::refuse_json_in_format(format, &value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn recovery_pending(&self) -> Result<bool> {
        Ok(self.has_path(self.root.join("transaction.json"))?
            || (self.project()?.format >= 4
                && (self.retention()?.archives.values().any(|r| r.cleanup)
                    || self.archive_deletion_pending()?)))
    }
    pub(crate) fn require_settled(&self) -> Result<()> {
        if self.recovery_pending()? {
            Err(Error::RecoveryPending)
        } else {
            Ok(())
        }
    }
    pub fn recover(&self) -> Result<()> {
        let path = self.root.join("transaction.json");
        if !path.try_exists()? {
            self.finish_archive_cleanup()?;
            return self.check_current_authorization();
        }
        let journal = self.read_journal()?;
        self.finish_journal(&journal).map_err(|e| match e {
            Error::Io(_) => Error::RecoveryPending,
            other => other,
        })?;
        self.finish_archive_cleanup()?;
        self.check_current_authorization()
    }

    fn read_journal(&self) -> Result<Journal> {
        let bytes = fs::read(self.root.join("transaction.json"))?;
        let journal: Journal = serde_json::from_slice(&bytes)
            .map_err(|_| Error::Integrity("transaction journal is malformed".into()))?;
        let checksum = blake3::hash(&serde_json::to_vec(&journal.payload)?)
            .to_hex()
            .to_string();
        if checksum != journal.checksum {
            return Err(Error::Integrity(
                "transaction journal checksum mismatch".into(),
            ));
        }
        // A format 4 store never replays a journal that carries a mode.
        self.refuse_modes_before_format_5(
            &serde_json::to_vec(&journal.payload)?,
            &journal.payload.updates,
        )?;
        Ok(journal)
    }

    /// Read-only: absolute paths blocking the pending materialization, and
    /// whether `keep_edits` may settle it (owner-view plans only).
    pub(crate) fn recovery_blockers(&self) -> Result<(Vec<std::path::PathBuf>, bool)> {
        if !self.root.join("transaction.json").try_exists()? {
            return Ok((Vec::new(), false));
        }
        let journal = self.read_journal()?;
        let Some(plan) = &journal.payload.materialization else {
            return Ok((Vec::new(), false));
        };
        let paths = crate::materialization::blockers(self, plan)?
            .iter()
            .map(|p| plan.root.join(p))
            .collect();
        Ok((paths, plan.locator.store_path.is_some()))
    }

    fn check_current_authorization(&self) -> Result<()> {
        if let Some((id, command)) = self.authorization.borrow().as_ref() {
            self.check_view_access(*id, Some(command))?;
        }
        Ok(())
    }

    fn finish_journal(&self, journal: &Journal) -> Result<()> {
        let current = self.state()?;
        let target = &journal.payload.resulting_state;
        let already_applied = current.transaction_version == target.transaction_version;
        if already_applied {
            if serde_json::to_vec(&current)? != serde_json::to_vec(target)? {
                return Err(Error::Integrity(
                    "contradictory completed transaction".into(),
                ));
            }
        } else if current.transaction_version != journal.payload.base_transaction_version
            || target.transaction_version
                != current.transaction_version + recorded_operations(&journal.payload)?
        {
            return Err(Error::Integrity(
                "transaction base no longer matches state".into(),
            ));
        }
        self.verify_required(&journal.payload.required_files)?;
        for update in &journal.payload.locator_updates {
            self.check_locator_update(update)?;
            // A kill during this journal's locator write leaves its temporary
            // in the view root; remove it before the tree is compared.
            crate::locator_temp::remove_interrupted(
                &crate::locator_temp::open_root(&update.root)?,
                &locator_temporary(journal),
                &serde_json::to_vec_pretty(&update.desired)?,
            )?;
        }
        if !already_applied {
            if let Some(publication) = &journal.payload.publication {
                crate::publication::apply(publication)?;
            }
            if let Some(plan) = &journal.payload.materialization {
                let kept = crate::materialization::apply(self, plan, self.keep_edits.get())?;
                self.kept_edits
                    .borrow_mut()
                    .extend(kept.iter().map(|p| plan.root.join(p)));
            }
            crate::fault::point("materialization_complete")?;
        }
        for update in &journal.payload.locator_updates {
            self.check_locator_update(update)?;
            crate::locator_temp::write(
                &crate::locator_temp::open_root(&update.root)?,
                &locator_temporary(journal),
                &serde_json::to_vec_pretty(&update.desired)?,
            )?;
        }
        crate::fault::point("locator_updated")?;
        for update in &journal.payload.updates {
            self.apply_update(update)?;
        }
        crate::fault::point("metadata_updated")?;
        atomic_write(
            &self.root.join("state.json"),
            &serde_json::to_vec_pretty(target)?,
            0o600,
        )?;
        crate::fault::point("state_published")?;
        self.remove_journal()
    }

    fn check_locator_update(&self, update: &crate::model::LocatorUpdate) -> Result<()> {
        let path = update.root.join(".ntv");
        let existing = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                let bytes = crate::fsutil::read_regular_no_follow(
                    &update.root,
                    std::path::Path::new(".ntv"),
                )
                .map_err(|_| Error::RecoveryPending)?;
                Some(
                    serde_json::from_slice::<crate::model::Locator>(&bytes)
                        .map_err(|_| Error::RecoveryPending)?,
                )
            }
            _ => return Err(Error::RecoveryPending),
        };
        if existing.as_ref() != Some(&update.desired) && existing != update.expected {
            return Err(Error::RecoveryPending);
        }
        Ok(())
    }

    fn apply_update(&self, update: &MutableUpdate) -> Result<()> {
        if update.relative_path.starts_with('/')
            || update.relative_path.contains("..")
            || update.relative_path.contains('\\')
        {
            return Err(Error::Integrity("unsafe journal update path".into()));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&update.bytes_base64)
            .map_err(|_| Error::Integrity("invalid journal update encoding".into()))?;
        atomic_write(&self.root.join(&update.relative_path), &bytes, 0o600)
    }

    fn verify_required(&self, required: &[String]) -> Result<()> {
        for relative in required {
            if relative.starts_with('/') || relative.contains("..") || relative.contains('\\') {
                return Err(Error::Integrity("unsafe required file path".into()));
            }
            if let Some(digest) = relative
                .strip_prefix("manifests/")
                .and_then(|v| v.strip_suffix(".json"))
            {
                self.manifest(digest)?;
                // A format 5 file list is its root document and folder nodes,
                // each re-read and checked here.
                if let Some(root) = self.manifest_root(digest)? {
                    self.verify_tree_files(&root)?;
                }
            } else if let Some(digest) = relative.strip_prefix("objects/") {
                self.checked_blob_size(&digest.replace('/', ""))?;
            }
            if !self.root.join(relative).is_file() {
                return Err(Error::Integrity(format!(
                    "transaction is missing {relative}"
                )));
            }
        }
        Ok(())
    }

    fn remove_journal(&self) -> Result<()> {
        let path = self.root.join("transaction.json");
        if path.exists() {
            fs::remove_file(path)?;
            sync_dir(&self.root)?;
        }
        Ok(())
    }
}

/// How many operation records this journal publishes. All but `ntv sync`
/// install their one record first; sync writes all of its own as updates, so
/// an interrupted one leaves none behind. They end right before the number
/// that is free next, without a gap.
fn recorded_operations(payload: &JournalPayload) -> Result<u64> {
    let paths = payload.updates.iter().map(|u| &u.relative_path);
    let written: std::collections::BTreeSet<&String> =
        paths.filter(|p| p.starts_with("operations/")).collect();
    let count = written.len() as u64;
    let next = payload.resulting_state.next_operation;
    let expected = (next.saturating_sub(count)..next).map(|n| format!("operations/{n:020}.json"));
    if !written.into_iter().eq(expected.collect::<Vec<_>>().iter()) {
        return Err(Error::Integrity(
            "operation records are not in order".into(),
        ));
    }
    Ok(count.max(1))
}

/// This journal's locator temporary name (one locator per view root).
fn locator_temporary(journal: &Journal) -> String {
    crate::locator_temp::temporary_name(&journal.checksum[..32.min(journal.checksum.len())])
}
