//! The native backup file since 0.10.0: a plain tar archive in one exact
//! form. It streams through small buffers whatever the size, and `tar`
//! opens it on a computer without NTV.
//!
//! `ntv-backup.json` names the format and the project, the history's files
//! follow in path order, and `ntv-backup-end.json` closes it with their
//! number, their size and a checksum. Every header is exactly the one
//! `header` makes and all padding is zero, so each file has one reading and
//! no byte is left unchecked.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use uuid::Uuid;

pub(crate) const FIRST: &str = "ntv-backup.json";
pub(crate) const LAST: &str = "ntv-backup-end.json";
/// 1 was the JSON file (`NativeBundle`), still read.
pub(crate) const FORMAT: u32 = 2;
pub(crate) const BLOCK: usize = 512;
/// The largest size a plain tar header holds; larger ones are written beside it.
const PLAIN_SIZE: u64 = 0o77_777_777_777;
/// History records are read whole; saved files (`objects/`) never are.
pub(crate) const MAX_RECORD: u64 = crate::trees_limits::MAX_RECORD_BYTES;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct First {
    pub format: u32,
    pub project_id: Uuid,
    pub needs: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Last {
    pub files: u64,
    pub bytes: u64,
    pub checksum: String,
}

/// Saved files may have any size; everything else is a history record.
pub(crate) fn check_size(path: &str, size: u64) -> Result<()> {
    if size > MAX_RECORD && !path.starts_with("objects/") {
        return Err(Error::BackupFileTooLarge(size));
    }
    Ok(())
}

pub(crate) fn padding(size: u64) -> usize {
    (BLOCK - (size % BLOCK as u64) as usize) % BLOCK
}

fn block(name: &[u8], size: u64, kind: u8) -> [u8; BLOCK] {
    let mut b = [0_u8; BLOCK];
    let name = &name[..name.len().min(100)];
    b[..name.len()].copy_from_slice(name);
    b[100..107].copy_from_slice(b"0000600");
    b[108..115].copy_from_slice(b"0000000");
    b[116..123].copy_from_slice(b"0000000");
    b[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    b[136..147].copy_from_slice(b"00000000000");
    b[148..156].copy_from_slice(b"        ");
    b[156] = kind;
    b[257..265].copy_from_slice(b"ustar\x0000");
    let sum: u32 = b.iter().map(|v| u32::from(*v)).sum();
    b[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    b
}

/// One `LENGTH KEY=VALUE` line of an extended header; the length counts itself.
fn extended(key: &str, value: &str) -> String {
    let rest = key.len() + value.len() + 3;
    let mut length = rest + 1;
    while length != rest + length.to_string().len() {
        length = rest + length.to_string().len();
    }
    format!("{length} {key}={value}\n")
}

/// The one header for `path` and `size`: a plain one, preceded by an extended
/// one (POSIX pax) if the name or the size does not fit in it.
pub(crate) fn header(path: &str, size: u64) -> Vec<u8> {
    let mut extra = String::new();
    if path.len() > 100 {
        extra += &extended("path", path);
    }
    if size > PLAIN_SIZE {
        extra += &extended("size", &size.to_string());
    }
    let mut bytes = Vec::with_capacity(BLOCK);
    if !extra.is_empty() {
        bytes.extend(block(b"ntv-long-entry", extra.len() as u64, b'x'));
        bytes.extend(extra.as_bytes());
        bytes.resize(bytes.len() + padding(extra.len() as u64), 0);
    }
    let plain = if size > PLAIN_SIZE { 0 } else { size };
    bytes.extend(block(path.as_bytes(), plain, b'0'));
    bytes
}

pub(crate) struct Writer<W: Write> {
    out: W,
    checksum: blake3::Hasher,
    files: u64,
    bytes: u64,
}

impl<W: Write> Writer<W> {
    pub fn begin(out: W, project_id: Uuid) -> Result<Self> {
        let mut writer = Self {
            out,
            checksum: blake3::Hasher::new(),
            files: 0,
            bytes: 0,
        };
        let first = serde_json::to_vec(&First {
            format: FORMAT,
            project_id,
            needs: "NTV 0.10.0 or newer; tar can unpack it".into(),
        })?;
        writer.put(FIRST, first.len() as u64, &mut first.as_slice())?;
        Ok(writer)
    }

    fn put(&mut self, path: &str, size: u64, source: &mut dyn Read) -> Result<blake3::Hash> {
        let header = header(path, size);
        self.out.write_all(&header)?;
        let (digest, copied) = crate::streaming::copy(&mut source.take(size), Some(&mut self.out))?;
        if copied != size {
            return Err(Error::StaleView);
        }
        self.out.write_all(&[0; BLOCK][..padding(size)])?;
        let digest = blake3::Hash::from_hex(&digest).map_err(|_| Error::Unavailable)?;
        self.checksum.update(&header);
        self.checksum.update(digest.as_bytes());
        crate::fault::point("backup_entry_written")?;
        Ok(digest)
    }

    /// Adds one file of the history: `size` bytes of `source`.
    pub fn entry(&mut self, path: &str, size: u64, source: &mut dyn Read) -> Result<blake3::Hash> {
        check_size(path, size)?;
        if path.bytes().any(|b| b.is_ascii_control()) {
            return Err(Error::Integrity("unexpected entry in the store".into()));
        }
        self.files += 1;
        self.bytes = self.bytes.checked_add(size).ok_or(Error::Unavailable)?;
        self.put(path, size, source)
    }

    pub fn finish(mut self) -> Result<W> {
        let last = serde_json::to_vec(&Last {
            files: self.files,
            bytes: self.bytes,
            checksum: self.checksum.finalize().to_hex().to_string(),
        })?;
        self.put(LAST, last.len() as u64, &mut last.as_slice())?;
        self.out.write_all(&[0; 2 * BLOCK])?;
        Ok(self.out)
    }
}
