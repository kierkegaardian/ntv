//! Saves read from a sync folder, checked completely before anything here
//! changes: every file list and all content they name is in the files read
//! or already in this store, with the recorded size. Then the store records
//! that give them numbers here.
use super::*;
use crate::sync::{Kind, Pack, PackFile, PackSave, content_kind};
use std::cell::RefCell;

/// Longest file name Linux file systems take.
const MAX_NAME_BYTES: usize = 255;

/// `(relative store path, bytes)`.
pub(super) type Record = (String, Vec<u8>);

pub(super) struct Incoming<'a> {
    packs: &'a [Pack],
    pub saves: Vec<&'a PackSave>,
    /// The full file list of each save.
    pub manifests: Vec<Manifest>,
    /// Content this store lacks: which file of which pack holds it.
    needed: BTreeMap<String, (usize, usize)>,
}

/// A file list that cannot be one of ours: the folder is at fault.
fn damaged(error: Error) -> Error {
    match error {
        Error::Integrity(why) => Error::SyncDamaged(why),
        Error::UnsafePath(_) | Error::PathCollision(_) => {
            Error::SyncDamaged("it has a file name that cannot be used".into())
        }
        other => other,
    }
}

fn incomplete() -> Error {
    Error::SyncDamaged("content its saves need is missing".into())
}

impl<'a> Incoming<'a> {
    /// `store` may be a new, empty one. `format` is its history format.
    pub fn check(
        store: &Store,
        format: u32,
        packs: &'a [Pack],
        saves: Vec<&'a PackSave>,
    ) -> Result<Self> {
        if packs.iter().any(|p| p.header.store_format > format) {
            return Err(Error::Message(
                "the other computer uses a newer history format; run ntv admin upgrade here, then the same command again"
                    .into(),
            ));
        }
        let mut held: BTreeMap<&str, (usize, usize, u64)> = BTreeMap::new();
        for (p, pack) in packs.iter().enumerate() {
            for (f, PackFile { path, size }) in pack.header.files.iter().enumerate() {
                held.insert(path, (p, f, *size));
            }
        }
        let needed = RefCell::new(BTreeMap::new());
        // A list or folder document, from the files read or this store.
        let document = |path: &str| -> Result<Vec<u8>> {
            match held.get(path) {
                Some((p, f, _)) => {
                    if !store.has_path(path)? {
                        needed.borrow_mut().insert(path.to_owned(), (*p, *f));
                    }
                    packs[*p].read(*f)
                }
                None if store.has_path(path)? => {
                    let bytes = store.bounded_bytes(
                        &store.root.join(path),
                        crate::trees_limits::MAX_RECORD_BYTES,
                    )?;
                    let named = content_kind(path).map(|(_, digest)| digest);
                    if named.as_deref() != Some(blake3::hash(&bytes).to_hex().as_str()) {
                        return Err(Error::Integrity("saved file list is damaged".into()));
                    }
                    Ok(bytes)
                }
                None => Err(incomplete()),
            }
        };
        let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
        let mut object = |blob: &str, size: u64| -> Result<()> {
            if let Some(known) = sizes.get(blob) {
                return if *known == size {
                    Ok(())
                } else {
                    Err(incomplete())
                };
            }
            let path = store.object_relative_path(blob)?;
            let actual = match (store.present_blob_size(blob)?, held.get(path.as_str())) {
                (Some(size), _) => size,
                (None, Some((p, f, size))) => {
                    needed.borrow_mut().insert(path, (*p, *f));
                    *size
                }
                (None, None) => return Err(incomplete()),
            };
            if actual != size {
                return Err(incomplete());
            }
            sizes.insert(blob.to_owned(), size);
            Ok(())
        };
        let mut manifests = Vec::with_capacity(saves.len());
        for save in &saves {
            let list = document(&format!("manifests/{}.json", save.manifest))?;
            let manifest =
                crate::trees::manifest_from_bytes(&list, format, &document).map_err(damaged)?;
            for entry in &manifest.entries {
                object(&entry.blob, entry.size)?;
            }
            for a in save.evidence.iter().flat_map(|e| &e.attachments) {
                object(&a.blob, a.size)?;
            }
            manifests.push(manifest);
        }
        // Only the newest list is written to the folder now; undo may write
        // any of them later, so no name may be one a disk cannot hold.
        if let Some(newest) = manifests.last() {
            crate::path::validate_live_manifest(newest).map_err(damaged)?;
        }
        let names = manifests.iter().flat_map(|m: &Manifest| &m.entries);
        if names
            .flat_map(|e| e.path.split('/'))
            .any(|part| part.len() > MAX_NAME_BYTES)
        {
            return Err(Error::Message(
                "a synced file has a name too long for this computer; nothing was changed".into(),
            ));
        }
        let needed = needed.into_inner();
        Ok(Self {
            packs,
            saves,
            manifests,
            needed,
        })
    }

    /// Puts only these pieces of content into `store`, where it lacks them.
    pub fn install_objects<'b>(
        &self,
        store: &Store,
        digests: impl Iterator<Item = &'b str>,
    ) -> Result<()> {
        for digest in digests {
            if let Some((p, f)) = self.needed.get(&store.object_relative_path(digest)?) {
                let size = self.packs[*p].header.files[*f].size;
                store
                    .install_reader(digest, &mut self.packs[*p].reader(*f), Some(size), None)
                    .map_err(damaged)?;
            }
        }
        Ok(())
    }

    /// Puts the missing content into `store`, content first and the lists
    /// that name it last. Returns every path installed.
    pub fn install(&self, store: &Store) -> Result<Vec<String>> {
        let rank = |path: &str| match content_kind(path) {
            Some((Kind::Object, _)) => 0,
            Some((Kind::Folder, _)) => 1,
            _ => 2,
        };
        let mut paths: Vec<_> = self.needed.iter().collect();
        paths.sort_by_key(|(path, _)| rank(path));
        for (path, (p, f)) in &paths {
            let pack = &self.packs[*p];
            if let Some((Kind::Object, digest)) = content_kind(path) {
                let size = pack.header.files[*f].size;
                store
                    .install_reader(&digest, &mut pack.reader(*f), Some(size), None)
                    .map_err(damaged)?;
                continue;
            }
            let bytes = pack.read(*f)?;
            let digest = blake3::hash(&bytes).to_hex().to_string();
            crate::fsutil::install_verified(&store.root.join(path), &bytes, &digest)?;
        }
        Ok(paths.into_iter().map(|(path, _)| path.clone()).collect())
    }

    /// The records that number these saves from `first` on, following the
    /// file list `before` (`None` for a project's very first save), and what
    /// to tell people about each.
    pub fn records<'b>(
        &'b self,
        store: &Store,
        first: u64,
        mut before: Option<&'b Manifest>,
    ) -> Result<(Vec<Record>, Vec<SyncedSave>)> {
        let mut records = Vec::new();
        let mut told = Vec::new();
        for ((save, manifest), sequence) in self.saves.iter().zip(&self.manifests).zip(first..) {
            let paths = match before {
                Some(before) => changed_paths(before, manifest),
                None => manifest.entries.iter().map(|e| e.path.clone()).collect(),
            };
            before = Some(manifest);
            told.push(SyncedSave {
                number: sequence,
                time: save.created_at.clone(),
                intent: save.intent.clone(),
                by: save.actor.clone(),
                changed: paths.len(),
            });
            let snapshot = Snapshot {
                navigation: None,
                recovery_record: None,
                format: FORMAT_VERSION,
                id: save.id,
                sequence,
                manifest: save.manifest.clone(),
                parent: save.parent,
                actor: save.actor.clone(),
                intent: save.intent.clone(),
                created_at: save.created_at.clone(),
            };
            let operation = Operation {
                combined: None,
                message: None,
                navigation: None,
                evidence: save.evidence.clone(),
                attribution: None,
                format: FORMAT_VERSION,
                sequence,
                actor: save.actor.clone(),
                // An undo made elsewhere is one more change here: `ntv undo`
                // steps back over it as over any other.
                action: match save.action.as_str() {
                    "undo" | "undo_work" | "redo" => "save".into(),
                    other => other.into(),
                },
                intent: save.intent.clone(),
                time: save.created_at.clone(),
                affected_paths: paths,
                base_state: save.parent,
                resulting_state: Some(save.id),
            };
            store.check_evidence(&operation)?;
            if let Some(evidence) = &save.evidence
                && let Some(pins) = crate::evidence::pin_record(sequence, evidence)?
            {
                records.push(pins);
            }
            records.push((
                format!("snapshots/{}.json", save.id),
                serde_json::to_vec_pretty(&snapshot)?,
            ));
            records.push((
                format!("operations/{sequence:020}.json"),
                serde_json::to_vec_pretty(&operation)?,
            ));
        }
        Ok((records, told))
    }
}
