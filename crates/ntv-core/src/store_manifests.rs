//! Saved file lists: flat manifests (formats 1-4, and older history in
//! format 5) and format 5 tree roots (`trees`), read through one memo.
use crate::error::{Error, Result};
use crate::fsutil::install_verified;
use crate::model::Manifest;
use crate::store::Store;

/// Manifests already verified by this process, by digest (immutable and
/// content-addressed; one command reads the same few many times).
const MANIFEST_MEMO: usize = 8;

impl Store {
    pub fn manifest(&self, digest: &str) -> Result<Manifest> {
        self.object_relative_path(digest)?;
        if let Some((_, known)) = self.manifests.borrow().iter().find(|(d, _)| d == digest) {
            return Ok(known.clone());
        }
        let path = self.root.join("manifests").join(format!("{digest}.json"));
        let bytes = self.bounded_bytes(&path, crate::trees_limits::MAX_RECORD_BYTES)?;
        if blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity("manifest checksum mismatch".into()));
        }
        let manifest = match crate::trees::parse_root(&bytes)? {
            Some(root) => {
                if !crate::model::records_modes(self.store_format()?) {
                    return Err(Error::Integrity("saved folders in a format 4 store".into()));
                }
                self.expand_tree(&root)?
            }
            None => {
                let manifest: Manifest = serde_json::from_slice(&bytes)?;
                crate::path::validate_manifest(&manifest)?;
                for entry in &manifest.entries {
                    crate::modes::validate(entry)?;
                }
                // A mode in a format 4 list would break retained clients.
                crate::modes::refuse_in_format(self.store_format()?, &manifest)?;
                manifest
            }
        };
        let mut memo = self.manifests.borrow_mut();
        if memo.len() >= MANIFEST_MEMO {
            memo.remove(0);
        }
        memo.push((digest.to_owned(), manifest.clone()));
        Ok(manifest)
    }

    /// The root document behind a manifest digest, if it is a format 5 tree
    /// (a tree in an older store is an integrity failure; review round 18).
    pub(crate) fn manifest_root(&self, digest: &str) -> Result<Option<crate::trees::Root>> {
        self.object_relative_path(digest)?;
        let path = self.root.join("manifests").join(format!("{digest}.json"));
        let bytes = self.bounded_bytes(&path, crate::trees_limits::MAX_RECORD_BYTES)?;
        if blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity("manifest checksum mismatch".into()));
        }
        let root = crate::trees::parse_root(&bytes)?;
        if root.is_some() && !crate::model::records_modes(self.store_format()?) {
            return Err(Error::Integrity("saved folders in a format 4 store".into()));
        }
        Ok(root)
    }

    /// Equal-digest shortcuts still check the record (reviews 19-20): a root
    /// is inspected (refused in a format 4 store or when malformed), a flat
    /// list is read and validated (memoized).
    pub(crate) fn check_unchanged(&self, digest: &str) -> Result<()> {
        if self.manifest_root(digest)?.is_none() {
            self.manifest(digest)?;
        }
        Ok(())
    }

    /// Paths whose saved file differs between two stored manifests. Two
    /// format 5 trees are compared folder by folder, skipping equal folders.
    pub(crate) fn manifest_changes(&self, before: &str, after: &str) -> Result<Vec<String>> {
        if before == after {
            self.check_unchanged(before)?;
            return Ok(Vec::new());
        }
        if let (Some(a), Some(b)) = (self.manifest_root(before)?, self.manifest_root(after)?) {
            return self.tree_changes(&a.tree, &b.tree);
        }
        Ok(crate::scan::changed_paths(
            &self.manifest(before)?,
            &self.manifest(after)?,
        ))
    }

    pub fn install_manifest(&self, manifest: &Manifest) -> Result<(String, String)> {
        crate::path::validate_manifest(manifest)?;
        for entry in &manifest.entries {
            crate::modes::validate(entry)?;
        }
        let format = self.store_format()?;
        if crate::model::records_modes(format) {
            let (digest, relative) = self.install_tree(manifest)?;
            // Remember the expansion: path order, as `manifest` reads it back.
            let mut sorted = manifest.clone();
            sorted.entries.sort_by(|a, b| a.path.cmp(&b.path));
            let mut memo = self.manifests.borrow_mut();
            if !memo.iter().any(|(d, _)| *d == digest) {
                if memo.len() >= MANIFEST_MEMO {
                    memo.remove(0);
                }
                memo.push((digest.clone(), sorted));
            }
            return Ok((digest, relative));
        }
        crate::modes::refuse_in_format(format, manifest)?;
        let bytes = serde_json::to_vec(manifest)?;
        let digest = blake3::hash(&bytes).to_hex().to_string();
        let relative = format!("manifests/{digest}.json");
        install_verified(&self.root.join(&relative), &bytes, &digest)?;
        Ok((digest, relative))
    }

    /// This store's format; a store still being created is the current one.
    pub(crate) fn store_format(&self) -> Result<u32> {
        if !self.has_path(self.root.join("project.json"))? {
            return Ok(crate::model::STORE_FORMAT_VERSION);
        }
        Ok(self.project()?.format)
    }
}
