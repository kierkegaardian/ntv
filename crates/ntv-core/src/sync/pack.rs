//! One numbered file in a sync folder: a header naming its saves, then the
//! content they add, then the checksum of everything before it.
//!
//! ```text
//! ntv-sync 1\n | header length, 16 digits, \n | header JSON | content… | 64 hex digits
//! ```
//!
//! Content is named by its own checksum, exactly as in a history store. The
//! header repeats the checksum of the file numbered one lower, so a file
//! that was swapped or removed is noticed.
use super::MAX_DOCUMENT_BYTES;
use crate::model::Evidence;
use crate::streaming::{self, Section};
use crate::trees::digest_ok;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::rc::Rc;
use uuid::Uuid;

const MAGIC: &[u8] = b"ntv-sync 1\n";
const LENGTH: usize = 17;
const CHECKSUM: u64 = 64;
const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackProject {
    pub id: Uuid,
    pub owner: String,
    pub created_at: String,
}

/// A save as it travels: without the number it has in one store.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackSave {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Uuid>,
    pub manifest: String,
    pub actor: String,
    pub action: String,
    pub intent: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackHeader {
    pub project: PackProject,
    /// History format of the store that wrote this file.
    pub store_format: u32,
    pub number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// Oldest first; may be empty when only the ignore list changed.
    pub saves: Vec<PackSave>,
    pub ignores: Vec<String>,
    pub files: Vec<PackFile>,
}

/// What a content path holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Object,
    Manifest,
    Folder,
}

/// The kind and checksum a store path of content names, or `None` for any
/// other path.
pub(crate) fn content_kind(path: &str) -> Option<(Kind, String)> {
    let (kind, digest) = if let Some(rest) = path.strip_prefix("objects/") {
        let (shard, rest) = rest.split_once('/')?;
        (shard.len() == 2).then_some((Kind::Object, format!("{shard}{rest}")))?
    } else if let Some(name) = path.strip_prefix("manifests/") {
        (Kind::Manifest, name.strip_suffix(".json")?.to_owned())
    } else {
        let name = path.strip_prefix("trees/")?;
        (Kind::Folder, name.strip_suffix(".json")?.to_owned())
    };
    digest_ok(&digest).then_some((kind, digest))
}

/// A checked file from a sync folder. `open` has verified its checksum and
/// header; `read` verifies each piece of content again by its own name.
pub(crate) struct Pack {
    pub header: PackHeader,
    pub digest: String,
    file: Rc<File>,
    /// Where each piece of content starts in `file`.
    offsets: Vec<u64>,
}

fn damaged(what: &str) -> Error {
    Error::SyncDamaged(what.into())
}

impl Pack {
    /// What was added to `shared` from `begin` on. However many are read,
    /// they need one open file.
    pub fn open(shared: &Rc<File>, begin: u64) -> Result<Self> {
        let mut file: &File = shared;
        let total = file.seek(SeekFrom::End(0))?;
        let start = begin + (MAGIC.len() + LENGTH) as u64;
        let body = total
            .checked_sub(CHECKSUM)
            .filter(|body| *body >= start)
            .ok_or_else(|| damaged("too short"))?;
        file.seek(SeekFrom::Start(begin))?;
        let mut hasher = blake3::Hasher::new();
        let hashed = std::io::copy(&mut file.take(body - begin), &mut hasher)?;
        let mut digest = [0; CHECKSUM as usize];
        file.read_exact(&mut digest)?;
        let digest = String::from_utf8_lossy(&digest).into_owned();
        if hashed != body - begin || hasher.finalize().to_hex().as_str() != digest {
            return Err(damaged("checksum mismatch"));
        }
        file.seek(SeekFrom::Start(begin))?;
        let mut lead = [0; MAGIC.len() + LENGTH];
        file.read_exact(&mut lead)?;
        let (magic, length) = lead.split_at(MAGIC.len());
        if magic != MAGIC {
            return Err(Error::Message(
                "that folder was written by a newer NTV; update NTV on this computer".into(),
            ));
        }
        let length = std::str::from_utf8(length)
            .ok()
            .and_then(|l| l.strip_suffix('\n'))
            .and_then(|l| l.parse::<u64>().ok())
            .filter(|l| *l <= MAX_HEADER_BYTES && start + l <= body)
            .ok_or_else(|| damaged("header length"))?;
        let mut bytes = Vec::new();
        file.take(length).read_to_end(&mut bytes)?;
        let header: PackHeader =
            serde_json::from_slice(&bytes).map_err(|_| damaged("malformed header"))?;
        header.check()?;
        let mut offsets = Vec::with_capacity(header.files.len());
        let mut at = start + length;
        for entry in &header.files {
            offsets.push(at);
            // Sizes and their sum are bounded by the file.
            at = at
                .checked_add(entry.size)
                .filter(|end| *end <= body)
                .ok_or_else(|| damaged("content is cut short"))?;
        }
        if at != body {
            return Err(damaged("unexpected data"));
        }
        Ok(Self {
            header,
            digest,
            file: Rc::clone(shared),
            offsets,
        })
    }

    /// The content at `index` as a stream; `install_reader` compares it with
    /// the checksum in its name.
    pub fn reader(&self, index: usize) -> impl Read + '_ {
        let size = self.header.files[index].size;
        Section::new(&*self.file, self.offsets[index], size)
    }

    /// The document at `index`, matching the checksum in its name.
    pub fn read(&self, index: usize) -> Result<Vec<u8>> {
        let entry = &self.header.files[index];
        if entry.size > MAX_DOCUMENT_BYTES {
            return Err(damaged("a file list is too large"));
        }
        let mut bytes = Vec::new();
        self.reader(index).read_to_end(&mut bytes)?;
        let named = content_kind(&entry.path).map(|(_, digest)| digest);
        if named.as_deref() != Some(blake3::hash(&bytes).to_hex().as_str()) {
            return Err(damaged("content does not match its name"));
        }
        Ok(bytes)
    }

    /// Writes a complete file into `out`, reading content from `open`.
    /// Returns its size and checksum, with `out` back at its start.
    pub fn write(
        out: &mut File,
        header: &PackHeader,
        open: impl Fn(&PackFile) -> Result<Box<dyn Read + Send>>,
    ) -> Result<(u64, String)> {
        header.check()?;
        let bytes = serde_json::to_vec(header)?;
        if bytes.len() as u64 > MAX_HEADER_BYTES {
            return Err(Error::Message(
                "too many saves and files to sync at once".into(),
            ));
        }
        let mut put = Hashed {
            out: BufWriter::with_capacity(1 << 17, &mut *out),
            hasher: blake3::Hasher::new(),
            size: 0,
        };
        put.write_all(MAGIC)?;
        put.write_all(format!("{:016}\n", bytes.len()).as_bytes())?;
        put.write_all(&bytes)?;
        for entry in &header.files {
            let mut content = open(entry)?.take(entry.size);
            let (digest, copied) = streaming::copy(&mut content, Some(&mut put))?;
            let named = content_kind(&entry.path).map(|(_, digest)| digest);
            if copied != entry.size || named.as_deref() != Some(&digest) {
                return Err(Error::Integrity("saved content is damaged".into()));
            }
        }
        let digest = put.hasher.finalize().to_hex().to_string();
        let size = put.size;
        put.out.write_all(digest.as_bytes())?;
        put.out.flush()?;
        drop(put);
        out.sync_all()?;
        out.rewind()?;
        Ok((size + CHECKSUM, digest))
    }
}

/// Passes bytes on, counting them and adding them to a checksum.
struct Hashed<W> {
    out: W,
    hasher: blake3::Hasher,
    size: u64,
}

impl<W: Write> Write for Hashed<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.out.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        self.size += written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

impl PackHeader {
    /// Everything that can be told without the content: names, sizes and
    /// that the saves follow each other.
    fn check(&self) -> Result<()> {
        let time = |t: &str| chrono::DateTime::parse_from_rfc3339(t).is_ok();
        if self.number == 0
            || self.previous.is_some() != (self.number > 1)
            || self.previous.as_ref().is_some_and(|d| !digest_ok(d))
            || !crate::engine::valid_principal(&self.project.owner)
            || !time(&self.project.created_at)
        {
            return Err(damaged("invalid header"));
        }
        if !crate::model::writable_format(self.store_format) {
            return Err(Error::Message(
                "that folder uses a history format this NTV does not know; update NTV here".into(),
            ));
        }
        let mut ids = HashSet::new();
        for save in &self.saves {
            let word = !save.action.is_empty()
                && save.action.len() <= 32
                && save
                    .action
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'_');
            if !word
                || !ids.insert(save.id)
                || !digest_ok(&save.manifest)
                || !crate::engine::valid_principal(&save.actor)
                || !time(&save.created_at)
                || save.evidence.as_ref().is_some_and(|e| e.review.is_some())
            {
                return Err(damaged("invalid save"));
            }
        }
        if self
            .saves
            .windows(2)
            .any(|pair| pair[1].parent != Some(pair[0].id))
        {
            return Err(damaged("saves do not follow each other"));
        }
        for path in &self.ignores {
            if !crate::path::is_canonical_relative(path) {
                return Err(damaged("invalid ignored path"));
            }
        }
        let mut paths = HashSet::new();
        for file in &self.files {
            let Some((kind, _)) = content_kind(&file.path) else {
                return Err(damaged("invalid content name"));
            };
            if !paths.insert(&file.path) {
                return Err(damaged("invalid content name"));
            }
            if kind != Kind::Object && file.size > MAX_DOCUMENT_BYTES {
                return Err(damaged("a file list is too large"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
