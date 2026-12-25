//! The file `ntv sync` adds to the folder: saves the folder lacks and the
//! content they add to it.
use super::sync::Outgoing;
use super::*;
use crate::sync::{
    Kind, Pack, PackFile, PackHeader, PackProject, PackSave, Position, content_kind,
};

/// Content already listed, or known to be in the folder.
struct Content<'a> {
    store: &'a Store,
    known: BTreeSet<String>,
    files: Vec<PackFile>,
}

impl Content<'_> {
    fn add(&mut self, path: String, size: impl FnOnce() -> Result<u64>) -> Result<bool> {
        if self.known.contains(&path) {
            return Ok(false);
        }
        let size = size()?;
        self.files.push(PackFile {
            path: path.clone(),
            size,
        });
        self.known.insert(path);
        Ok(true)
    }

    fn document(&mut self, path: String) -> Result<bool> {
        let full = self.store.root.join(&path);
        self.add(path, || Ok(fs::symlink_metadata(full)?.len()))
    }

    fn object(&mut self, digest: &str, size: u64) -> Result<()> {
        let store = self.store;
        let path = store.object_relative_path(digest)?;
        self.add(path, || match store.present_blob_size(digest)? {
            Some(actual) if actual == size => Ok(size),
            Some(_) => Err(Error::Integrity("saved content has the wrong size".into())),
            None if store.archive_missing(digest, size)? => Err(Error::HistoryArchived),
            None => Err(Error::Integrity("saved content is missing".into())),
        })
        .map(|_| ())
    }

    /// Everything the file list `digest` needs, folders already listed
    /// skipped whole.
    fn manifest(&mut self, digest: &str) -> Result<()> {
        if !self.document(format!("manifests/{digest}.json"))? {
            return Ok(());
        }
        let Some(root) = self.store.manifest_root(digest)? else {
            for entry in self.store.manifest(digest)?.entries {
                self.object(&entry.blob, entry.size)?;
            }
            return Ok(());
        };
        let mut folders = vec![root.tree];
        while let Some(folder) = folders.pop() {
            if !self.document(crate::trees::relative(&folder))? {
                continue;
            }
            for entry in &self.store.tree_node(&folder)?.entries {
                match (&entry.tree, &entry.blob, entry.size) {
                    (Some(tree), _, _) => folders.push(tree.clone()),
                    (None, Some(blob), Some(size)) => self.object(blob, size)?,
                    _ => return Err(Error::Integrity("invalid saved folder".into())),
                }
            }
        }
        Ok(())
    }
}

impl Context {
    /// `saves` follow the folder's newest save, whose content it has.
    pub(super) fn outgoing(
        &self,
        project: &PackProject,
        position: Option<Position>,
        saves: &[Snapshot],
        ours: Vec<String>,
        ignores: Vec<String>,
    ) -> Result<Outgoing> {
        let mut content = Content {
            store: &self.store,
            known: BTreeSet::new(),
            files: Vec::new(),
        };
        if let Some(parent) = saves.first().and_then(|s| s.parent) {
            content.manifest(&self.store.snapshot(parent)?.manifest)?;
            content.files.clear();
        }
        let mut sent = Vec::with_capacity(saves.len());
        for save in saves {
            let op: Operation = self
                .store
                .read_json(format!("operations/{:020}.json", save.sequence))?;
            if op.resulting_state != Some(save.id) || op.base_state != save.parent {
                return Err(Error::Integrity("a save does not match its record".into()));
            }
            content.manifest(&save.manifest)?;
            // Review notes name agent work, which stays on this computer.
            let evidence = op.evidence.filter(|e| e.review.is_none());
            for a in evidence.iter().flat_map(|e| &e.attachments) {
                content.object(&a.blob, a.size)?;
            }
            sent.push(PackSave {
                id: save.id,
                parent: save.parent,
                manifest: save.manifest.clone(),
                actor: save.actor.clone(),
                action: op.action,
                intent: save.intent.clone(),
                created_at: save.created_at.clone(),
                evidence,
            });
        }
        let ignores_changed = position.as_ref().is_some_and(|p| p.ignores != ignores);
        let head = saves
            .last()
            .map(|s| s.id)
            .or(position.as_ref().map(|p| p.head))
            .ok_or(Error::Unavailable)?;
        let header = PackHeader {
            project: project.clone(),
            store_format: self.project.format,
            number: position.as_ref().map_or(0, |p| p.number) + 1,
            previous: position.map(|p| p.digest),
            saves: sent,
            ignores: ignores.clone(),
            files: content.files,
        };
        let mut file = crate::sync::scratch()?;
        let (size, digest) = Pack::write(&mut file, &header, |entry| {
            if let Some((Kind::Object, digest)) = content_kind(&entry.path) {
                return Ok(self.store.verified_reader(&digest)?.0);
            }
            let limit = crate::sync::MAX_DOCUMENT_BYTES;
            let path = self.store.root.join(&entry.path);
            let bytes = self.store.bounded_bytes(&path, limit)?;
            Ok(Box::new(std::io::Cursor::new(bytes)))
        })?;
        Ok(Outgoing {
            file,
            size,
            saves: self.told(saves)?,
            ours,
            ignores_changed,
            position: Position {
                number: header.number,
                digest,
                head,
                ignores,
            },
        })
    }
}
