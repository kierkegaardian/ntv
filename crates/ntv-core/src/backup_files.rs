//! The history files inside an opened native backup. Those of the current
//! format stay in the backup file and are read from it as they are needed;
//! the older JSON format is decoded into memory, within its own limits.
use crate::{
    Error, Result,
    backup_reader::Found,
    streaming::{self, Section},
};
use std::{
    collections::BTreeMap,
    fs::{File, Metadata},
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

pub(crate) struct BackupFiles {
    entries: BTreeMap<String, Entry>,
    source: Option<(Arc<File>, Metadata)>,
}

struct Entry {
    place: Place,
    size: u64,
    /// Of the content, as hashed when the backup was opened.
    digest: blake3::Hash,
}

enum Place {
    Memory(Arc<[u8]>),
    File(Arc<File>, u64),
}

impl Entry {
    fn reader(&self) -> Box<dyn Read + Send> {
        match &self.place {
            Place::Memory(bytes) => Box::new(Cursor::new(bytes.clone())),
            Place::File(file, offset) => Box::new(Section::new(file.clone(), *offset, self.size)),
        }
    }
}

impl BackupFiles {
    pub fn in_memory(files: BTreeMap<String, Vec<u8>>) -> Self {
        let entry = |bytes: Vec<u8>| Entry {
            size: bytes.len() as u64,
            digest: blake3::hash(&bytes),
            place: Place::Memory(bytes.into()),
        };
        Self {
            entries: files.into_iter().map(|(p, b)| (p, entry(b))).collect(),
            source: None,
        }
    }

    /// `file` as it was, with metadata `before`, when `found` was read from it.
    pub fn in_file(file: File, before: Metadata, found: Vec<Found>) -> Self {
        let file = Arc::new(file);
        let entry = |f: Found| {
            let place = Place::File(file.clone(), f.offset);
            let (size, digest) = (f.size, f.digest);
            (
                f.path,
                Entry {
                    place,
                    size,
                    digest,
                },
            )
        };
        Self {
            entries: found.into_iter().map(entry).collect(),
            source: Some((file.clone(), before)),
        }
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.entries.keys()
    }

    /// Whether `path` is a file here, or a folder of some.
    pub fn has(&self, path: &str) -> bool {
        let folder = format!("{path}/");
        self.entries.contains_key(path)
            || self
                .entries
                .range(folder.clone()..)
                .next()
                .is_some_and(|(p, _)| p.starts_with(&folder))
    }

    fn entry(&self, path: &str) -> Result<&Entry> {
        self.entries
            .get(path)
            .ok_or_else(|| Error::Integrity("missing backup data".into()))
    }

    pub fn size(&self, path: &str) -> Result<u64> {
        Ok(self.entry(path)?.size)
    }

    pub fn digest(&self, path: &str) -> Result<blake3::Hash> {
        Ok(self.entry(path)?.digest)
    }

    /// The content as a stream. Whoever copies it compares the digest.
    pub fn reader(&self, path: &str) -> Result<Box<dyn Read + Send>> {
        Ok(self.entry(path)?.reader())
    }

    pub fn bytes(&self, path: &str) -> Result<Vec<u8>> {
        let entry = self.entry(path)?;
        let mut bytes = Vec::new();
        entry.reader().read_to_end(&mut bytes)?;
        if blake3::hash(&bytes) != entry.digest {
            return Err(Error::StaleView);
        }
        Ok(bytes)
    }

    /// The backup file is still the one that was checked.
    pub fn unchanged(&self) -> Result<()> {
        match &self.source {
            Some((file, before))
                if streaming::stamp(before) != streaming::stamp(&file.metadata()?) =>
            {
                Err(Error::StaleView)
            }
            _ => Ok(()),
        }
    }

    /// Disk space the files take when written out, in whole 4 KiB blocks.
    pub fn space(&self) -> u64 {
        let blocks = |e: &Entry| e.size.div_ceil(4096).max(1);
        self.entries.values().map(blocks).sum::<u64>() * 4096
    }

    /// Writes every file below `root`, a private folder of the caller's,
    /// checking each while it is copied. Folders are filled in parallel.
    pub fn extract(&self, root: &Path) -> Result<()> {
        let all: Vec<(&String, &Entry)> = self.entries.iter().collect();
        let folder = |path: &str| path.rsplit_once('/').map(|(f, _)| f.to_owned());
        let folders: Vec<&[(&String, &Entry)]> =
            all.chunk_by(|a, b| folder(a.0) == folder(b.0)).collect();
        let outcome = crate::parallel::ordered(&folders, crate::parallel::workers()?, |files| {
            for (path, entry) in files.iter() {
                let path = Path::new(path.as_str());
                let temporary = path.with_file_name(format!(".ntv-tmp-{}", uuid::Uuid::new_v4()));
                crate::fsinstall::secure_install_stream(
                    root,
                    path,
                    &temporary,
                    entry.reader().as_mut(),
                    crate::fsinstall::InstallOptions {
                        custody: None,
                        digest: entry.digest.to_hex().as_str(),
                        size: Some(entry.size),
                        fence: None,
                        replace: crate::fsinstall::Replace::Never,
                        mode: 0o600,
                    },
                )?;
            }
            Ok(())
        });
        outcome.error.map_or(Ok(()), Err)?;
        self.unchanged()
    }
}
