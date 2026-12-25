use super::*;
use crate::captured_blob::CapturedBlob;

impl Context {
    pub fn save(&mut self, intent: &str) -> Result<SaveResult> {
        self.authorize_command("save")?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.save_locked(intent, &[])
    }

    /// `only`: the files or folders to save; empty for every change.
    pub(super) fn save_locked(&mut self, intent: &str, only: &[String]) -> Result<SaveResult> {
        self.require_writable()?;
        if intent.trim().is_empty() {
            return Err(Error::Message("a save description is required".into()));
        }
        let expected_version = self.view.version;
        let private = self.newly_private()?;
        if self.is_owner() {
            self.remember_private(&private)?;
        }
        if !private.is_empty() {
            let mut data = self.store.request_data.borrow_mut();
            data.get_or_insert_with(|| serde_json::json!({}))["private"] = private.clone().into();
        }
        let mut scanned = self.scan_view()?;
        let mut left_unsaved = None;
        if !only.is_empty() {
            let chosen = self.only_changes_in(only, &scanned.manifest, &private)?;
            let found = std::mem::replace(&mut scanned.manifest, chosen);
            let left = changed_paths(&scanned.manifest, &found).len();
            left_unsaved = Some(left);
            // Part of the recorded result, so a replay shows it too.
            let mut data = self.store.request_data.borrow_mut();
            data.get_or_insert_with(|| serde_json::json!({}))["left_unsaved"] = left.into();
        }
        let saved = match self.view.kind {
            ViewKind::Owner => {
                self.save_owner_with(intent, expected_version, scanned, private.clone())
            }
            ViewKind::Work => self.save_work(intent, expected_version, scanned),
        }?;
        Ok(SaveResult {
            left_unsaved,
            private,
            ..saved
        })
    }

    /// The last save with the changes found in `only`, and no others.
    fn only_changes_in(
        &self,
        only: &[String],
        found: &Manifest,
        private: &[String],
    ) -> Result<Manifest> {
        let only = super::selective_plan::paths(only)?;
        let before = self.current_projected_manifest()?;
        let changed = changed_paths(&before, found);
        for path in &only {
            let kept = match self.is_owner() {
                true => [private, &self.store.policy()?.private].concat(),
                false => private.to_vec(),
            };
            if crate::policy::covered(&kept, path) {
                return Err(Error::Message(format!(
                    "{path} is private: it is not saved. Nothing was saved. If it belongs in the project, its owner says so once: ntv private {path} --remove"
                )));
            }
            if !changed.iter().any(|c| crate::path::rule_covers(path, c)) {
                return Err(Error::Message(format!(
                    "nothing has changed in {path} since the last save, so nothing was saved"
                )));
            }
        }
        let chosen = super::navigation_apply::replace(&before, found, Some(&only));
        // One that takes the place of a file not chosen needs that one too.
        crate::path::validate_manifest(&chosen).map_err(|e| match e {
            Error::PathCollision(path) | Error::UnsafePath(path) => Error::Message(format!(
                "{path} cannot be saved without the file or folder it replaces: name that one with --path too, or leave --path out. Nothing was saved"
            )),
            other => other,
        })?;
        Ok(chosen)
    }
}

impl Context {
    pub(super) fn save_owner(
        &mut self,
        intent: &str,
        expected: u64,
        scanned: ScanResult,
    ) -> Result<SaveResult> {
        self.save_owner_with(intent, expected, scanned, Vec::new())
    }

    /// From now on `private` is kept private, in the same step.
    fn save_owner_with(
        &mut self,
        intent: &str,
        expected: u64,
        scanned: ScanResult,
        private: Vec<String>,
    ) -> Result<SaveResult> {
        let state = self.store.state()?;
        let mut view = self.store.view(self.view.id)?;
        if state.head_version != expected || view.version != expected {
            return Err(Error::StaleView);
        }
        let mut with = Vec::new();
        if !private.is_empty() {
            let mut policy = self.store.policy()?;
            policy.keep_private(private);
            with.push(Store::mutable_update(
                "policies/current.json".into(),
                &policy,
            )?);
        }
        let before = self.store.snapshot_manifest(state.head)?;
        let paths = changed_paths(&before, &scanned.manifest);
        if paths.is_empty() {
            return self.save_unchanged(intent, &scanned, with);
        }
        let (result, state_after, updates, required) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: state.head,
                actor: &self.view.principal,
                intent,
                action: "save",
                paths: paths.clone(),
                scan: without_stored(&self.store, scanned)?,
                advance_head: true,
            },
        )?;
        view.version = state_after.head_version;
        let mut updates = updates;
        updates.extend(with);
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: None,
            locator_updates: vec![self.locator_update(&view)],
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates,
        })?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(SaveResult {
            private: Vec::new(),
            left_unsaved: None,
            changed: paths.len(),
            sequence: result.sequence,
        })
    }
}

impl Context {
    pub(super) fn save_unchanged(
        &self,
        intent: &str,
        scanned: &ScanResult,
        updates: Vec<MutableUpdate>,
    ) -> Result<SaveResult> {
        let state = self.store.state()?;
        let current = self.navigation_head()?;
        // Every object the saved state references (including a work view's
        // unmaterialized entries) must be present and intact; visible content
        // lost from the store is restored from the scanned file.
        let full = self.current_full_manifest()?;
        for (digest, blob) in missing_content(&self.store, &full, &scanned.blobs)? {
            self.store.install_captured(&digest, &blob)?;
        }
        let mut data = self
            .store
            .request_data
            .borrow_mut()
            .take()
            .unwrap_or_else(|| serde_json::json!({}));
        data["changed"] = 0.into();
        data["unchanged"] = true.into();
        *self.store.request_data.borrow_mut() = Some(data);
        let (resulting_state, required_files) = self.install_metadata_operation(
            &state,
            &self.view.principal,
            "save_receipt",
            intent,
            Vec::new(),
        )?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files,
            updates,
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })?;
        for blob in scanned.blobs.values() {
            blob.installed();
        }
        Ok(SaveResult {
            private: Vec::new(),
            left_unsaved: None,
            changed: 0,
            sequence: self.store.snapshot(current)?.sequence,
        })
    }
}

/// Keeps only content the store lacks, as undo does. Every object the new
/// manifest references is checked (metadata only once verified and cached):
/// a present object must be intact and of the recorded size, an absent one is
/// installed from the scanned file, and a reference with neither fails the
/// command. Stored content is not re-read or listed as a transaction
/// prerequisite. Private captures of stored or unreferenced content are
/// released (their staging copies are removed).
pub(super) fn without_stored(store: &Store, scan: ScanResult) -> Result<ScanResult> {
    let blobs = missing_content(store, &scan.manifest, &scan.blobs)?;
    for (digest, blob) in &scan.blobs {
        if !blobs.contains_key(digest) {
            blob.installed();
        }
    }
    Ok(ScanResult {
        manifest: scan.manifest,
        blobs,
    })
}

/// The part of `blobs` that `manifest` references and the store lacks.
/// Releases nothing: callers decide when captures leave custody.
pub(super) fn missing_content(
    store: &Store,
    manifest: &Manifest,
    blobs: &BTreeMap<String, CapturedBlob>,
) -> Result<BTreeMap<String, CapturedBlob>> {
    let mut missing = BTreeMap::new();
    let mut sizes = std::collections::HashMap::new();
    for entry in &manifest.entries {
        // One digest, one size: a repeated digest must agree with the first.
        if let Some(size) = sizes.insert(entry.blob.as_str(), entry.size) {
            if size != entry.size {
                return Err(Error::Integrity("one content digest has two sizes".into()));
            }
            continue;
        }
        match store.present_blob_size(&entry.blob)? {
            Some(size) if size == entry.size => {}
            Some(_) => return Err(Error::Integrity("stored content size mismatch".into())),
            None => match blobs.get(&entry.blob) {
                Some(blob) => {
                    missing.insert(entry.blob.clone(), blob.clone());
                }
                None => return Err(Error::Integrity("saved content is missing".into())),
            },
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, blob: &str, size: u64) -> ManifestEntry {
        ManifestEntry {
            path: path.into(),
            blob: blob.into(),
            size,
            executable: Some(false),
            mode: None,
        }
    }

    #[test]
    fn referenced_content_must_be_present_intact_and_of_one_size() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("store"));
        store.create_layout().unwrap();
        let digest = blake3::hash(b"kilo\n").to_hex().to_string();
        store.install_blob(&digest, b"kilo\n").unwrap();
        let manifest = |entries| Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries,
        };
        let none = BTreeMap::new();
        let good = manifest(vec![entry("a", &digest, 5), entry("b", &digest, 5)]);
        assert!(missing_content(&store, &good, &none).unwrap().is_empty());
        let two_sizes = manifest(vec![entry("a", &digest, 5), entry("b", &digest, 6)]);
        assert!(matches!(
            missing_content(&store, &two_sizes, &none),
            Err(Error::Integrity(_))
        ));
        let wrong_size = manifest(vec![entry("a", &digest, 4)]);
        assert!(matches!(
            missing_content(&store, &wrong_size, &none),
            Err(Error::Integrity(_))
        ));
        let absent = blake3::hash(b"lima\n").to_hex().to_string();
        let unrecoverable = manifest(vec![entry("c", &absent, 5)]);
        assert!(matches!(
            missing_content(&store, &unrecoverable, &none),
            Err(Error::Integrity(_))
        ));
    }
}
