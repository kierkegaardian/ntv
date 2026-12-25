use crate::model::{Operation, Snapshot};
use crate::store::Store;
use crate::{Error, Result};
use std::collections::BTreeSet;

impl Store {
    /// Checks everything stored, reading each saved content in full once.
    pub(crate) fn verify_data(&self) -> Result<(usize, usize, usize)> {
        *self.verified.borrow_mut() = Some(Default::default());
        let result = self.verify_all_data();
        *self.verified.borrow_mut() = None;
        result
    }

    fn verify_all_data(&self) -> Result<(usize, usize, usize)> {
        let policy = self.policy()?;
        if policy.format != crate::model::FORMAT_VERSION {
            return Err(Error::Integrity("unsupported policy format".into()));
        }
        let left_out = policy.left_out();
        let rules = policy.rules.iter().map(|r| &r.path);
        for path in rules.chain(&left_out).chain(&policy.not_private) {
            if crate::path::normalize_relative(std::path::Path::new(path), true)? != *path {
                return Err(Error::Integrity("invalid policy path".into()));
            }
        }
        let state = self.state()?;
        if state.next_operation
            != state
                .transaction_version
                .checked_add(1)
                .ok_or_else(|| Error::Integrity("operation version overflow".into()))?
        {
            return Err(Error::Integrity("operation/state version mismatch".into()));
        }
        let mut snapshots = std::collections::BTreeMap::new();
        let mut manifests = BTreeSet::new();
        let mut blobs = BTreeSet::new();
        for path in self.data_files(&self.root.join("snapshots"), false)? {
            let snapshot: Snapshot = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if ![1, 2].contains(&snapshot.format)
                || path.file_stem().and_then(|p| p.to_str()) != Some(&snapshot.id.to_string())
            {
                return Err(Error::Integrity("invalid saved state identity".into()));
            }
            self.navigation_custody(&snapshot)?;
            let manifest = self.manifest(&snapshot.manifest)?;
            manifests.insert(snapshot.manifest.clone());
            for entry in manifest.entries {
                self.verify_historical_entry(&entry)?;
                blobs.insert(entry.blob);
            }
            snapshots.insert(snapshot.id, snapshot);
        }
        if !snapshots.contains_key(&state.head) {
            return Err(Error::Integrity("current saved state is missing".into()));
        }
        for snapshot in snapshots.values() {
            if snapshot.sequence < state.next_operation {
                let op: Operation =
                    self.read_json(format!("operations/{:020}.json", snapshot.sequence))?;
                if op.resulting_state == Some(snapshot.id) {
                    self.require_selective_record(snapshot.id)?;
                }
            }
            if let Some(parent) = snapshot.parent
                && snapshots
                    .get(&parent)
                    .is_none_or(|p| p.sequence >= snapshot.sequence)
            {
                return Err(Error::Integrity("invalid saved state ancestry".into()));
            }
        }
        self.navigation_record(&self.snapshot(state.head)?)?;
        let mut sequences = BTreeSet::new();
        for path in self.data_files(&self.root.join("operations"), false)? {
            if path
                .file_name()
                .and_then(|p| p.to_str())
                .is_some_and(|p| p.starts_with(".ntv-tmp-"))
            {
                continue;
            }
            let op: Operation = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if ![1, 2].contains(&op.format)
                || path.file_stem().and_then(|p| p.to_str())
                    != Some(&format!("{:020}", op.sequence))
            {
                return Err(Error::Integrity("invalid operation identity".into()));
            }
            if op.sequence >= state.next_operation {
                continue;
            } // preserved, unpublished pre-journal operation
            self.verify_evidence(&op, &mut blobs)?;
            for id in [op.base_state, op.resulting_state].into_iter().flatten() {
                self.navigation_record(&self.snapshot(id)?)?;
                if !snapshots.contains_key(&id) {
                    return Err(Error::Integrity(
                        "operation refers to missing history".into(),
                    ));
                }
            }
            if !sequences.insert(op.sequence) {
                return Err(Error::Integrity("duplicate operation sequence".into()));
            }
        }
        if sequences.len() as u64 != state.next_operation - 1 {
            return Err(Error::Integrity("operation history has a gap".into()));
        }
        self.verify_links(&snapshots)?;
        self.verify_unique_work()?;
        if self.project()?.format >= 4 {
            self.verify_retained_content()?;
        }
        self.verify_requests()?;
        self.verify_selective_records()?;
        for path in self.json_files(&self.root.join("manifests"))? {
            let digest = path
                .file_stem()
                .and_then(|p| p.to_str())
                .ok_or_else(|| Error::Integrity("invalid manifest name".into()))?;
            for entry in self.manifest(digest)?.entries {
                self.verify_historical_entry(&entry)?;
                blobs.insert(entry.blob);
            }
            manifests.insert(digest.to_owned());
        }
        self.verify_tree_nodes()?;
        self.verify_no_modes_before_format_5()?;
        for path in self.data_files(&self.root.join("objects"), true)? {
            if path
                .file_name()
                .and_then(|p| p.to_str())
                .is_some_and(|s| s.starts_with(".ntv-tmp-"))
            {
                continue;
            }
            let relative = path
                .strip_prefix(self.root.join("objects"))
                .map_err(|_| Error::Integrity("invalid content path".into()))?;
            let digest = relative.to_string_lossy().replace('/', "");
            if self.object_path(&digest)? != path {
                return Err(Error::Integrity("noncanonical content path".into()));
            }
            self.verified_blob_size(&digest)?;
            blobs.insert(digest);
        }
        Ok((snapshots.len(), manifests.len(), blobs.len()))
    }
}
