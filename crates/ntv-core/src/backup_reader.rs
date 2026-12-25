//! Reading a native backup file (`backup_envelope`): one pass from start to
//! end that checks everything the file says about itself and notes where each
//! entry is. What the history in it says is checked afterwards, by its rules.
use crate::backup_envelope::{
    BLOCK, FIRST, FORMAT, First, LAST, Last, check_size, header, padding,
};
use crate::{Error, Result, backup_names::Names};
use std::io::{Read, Write};
use uuid::Uuid;

/// One entry as found: where its bytes are in the file, and their digest.
pub(crate) struct Found {
    pub path: String,
    pub offset: u64,
    pub size: u64,
    pub digest: blake3::Hash,
}

pub(crate) struct Contents {
    pub project_id: Uuid,
    pub files: Vec<Found>,
    pub bytes: u64,
    /// Stands for the whole file.
    pub checksum: String,
}

fn damaged(what: &str) -> Error {
    Error::Integrity(format!("the backup file is damaged: {what}"))
}

fn text(field: &[u8]) -> Result<&str> {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..end]).map_err(|_| damaged("unreadable entry name"))
}

fn octal(field: &[u8]) -> Result<u64> {
    u64::from_str_radix(text(field)?, 8).map_err(|_| damaged("unreadable entry size"))
}

/// Whether a file starts as a backup of this kind does.
pub(crate) fn recognised(start: &[u8]) -> bool {
    start.starts_with(FIRST.as_bytes()) && start.get(FIRST.len()) == Some(&0)
}

/// Reads the whole file: `input` starts at its first byte, `length` is its size.
pub(crate) fn scan(input: impl Read, length: u64) -> Result<Contents> {
    let mut reader = Reader {
        input,
        length,
        at: 0,
    };
    let mut checksum = blake3::Hasher::new();
    let (path, size, head) = reader.header()?;
    let (first, digest) = reader.record::<First>(FIRST, &path, size)?;
    if first.format != FORMAT {
        return Err(Error::Integrity("unsupported bundle format".into()));
    }
    checksum.update(&head).update(digest.as_bytes());
    let mut names = Names::default();
    let mut files: Vec<Found> = Vec::new();
    let mut bytes = 0_u64;
    let last = loop {
        let (path, size, head) = reader.header()?;
        if path == LAST {
            break reader.record::<Last>(LAST, &path, size)?.0;
        }
        names.add(&path)?;
        if files.last().is_some_and(|before| before.path >= path) {
            return Err(damaged("its entries are out of order"));
        }
        check_size(&path, size)?;
        let offset = reader.at;
        let digest = reader.content(size, None)?;
        checksum.update(&head).update(digest.as_bytes());
        bytes += size; // each fits in the file, and so does their sum
        files.push(Found {
            path,
            offset,
            size,
            digest,
        });
    };
    names.finish()?;
    let mut end = [1; 2 * BLOCK];
    reader.exact(&mut end)?;
    if end.iter().any(|b| *b != 0) || reader.at != length {
        return Err(damaged("unexpected bytes after its end"));
    }
    let checksum = checksum.finalize().to_hex().to_string();
    if last.checksum != checksum || last.files != files.len() as u64 || last.bytes != bytes {
        return Err(Error::Integrity("native bundle checksum mismatch".into()));
    }
    Ok(Contents {
        project_id: first.project_id,
        files,
        bytes,
        checksum,
    })
}

struct Reader<R: Read> {
    input: R,
    length: u64,
    at: u64,
}

impl<R: Read> Reader<R> {
    fn exact(&mut self, buffer: &mut [u8]) -> Result<()> {
        if self.length - self.at < buffer.len() as u64 {
            return Err(damaged("it ends too early"));
        }
        self.input.read_exact(buffer)?;
        self.at += buffer.len() as u64;
        Ok(())
    }

    /// The next header, exactly as `header` makes it, with its name and size.
    fn header(&mut self) -> Result<(String, u64, Vec<u8>)> {
        let mut bytes = vec![0; BLOCK];
        self.exact(&mut bytes)?;
        let (mut path, mut size) = (None, None);
        let mut plain = 0;
        if bytes[156] == b'x' {
            let extra = octal(&bytes[124..136])?;
            // Two short lines at most: a name, a number.
            if extra > 16 * BLOCK as u64 {
                return Err(damaged("unreadable entry"));
            }
            plain = BLOCK + extra as usize + padding(extra);
            bytes.resize(plain + BLOCK, 0);
            self.exact(&mut bytes[BLOCK..])?;
            for line in text(&bytes[BLOCK..BLOCK + extra as usize])?.lines() {
                match line.split_once(' ').and_then(|(_, l)| l.split_once('=')) {
                    Some(("path", value)) => path = Some(value.to_owned()),
                    Some(("size", value)) => size = value.parse().ok(),
                    _ => return Err(damaged("unreadable entry")),
                }
            }
        }
        let path = match path {
            Some(path) => path,
            None => text(&bytes[plain..plain + 100])?.to_owned(),
        };
        let size = match size {
            Some(size) => size,
            None => octal(&bytes[plain + 124..plain + 136])?,
        };
        if header(&path, size) != bytes {
            return Err(damaged("unreadable entry"));
        }
        Ok((path, size, bytes))
    }

    fn content(&mut self, size: u64, keep: Option<&mut Vec<u8>>) -> Result<blake3::Hash> {
        let whole = size.checked_add(padding(size) as u64);
        if whole.is_none_or(|n| n > self.length - self.at) {
            return Err(damaged("it ends too early"));
        }
        let mut taken = (&mut self.input).take(size);
        let sink = keep.map(|k| k as &mut dyn Write);
        let (digest, read) = crate::streaming::copy(&mut taken, sink)?;
        if read != size {
            return Err(Error::StaleView);
        }
        self.at += size;
        let mut rest = [0; BLOCK];
        self.exact(&mut rest[..padding(size)])?;
        if rest.iter().any(|b| *b != 0) {
            return Err(damaged("unexpected bytes between entries"));
        }
        blake3::Hash::from_hex(&digest).map_err(|_| Error::Unavailable)
    }

    /// One of the file's own two records, at most a few lines of JSON.
    fn record<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        path: &str,
        size: u64,
    ) -> Result<(T, blake3::Hash)> {
        if path != name || size > 4096 {
            return Err(damaged("unexpected entry"));
        }
        let mut bytes = Vec::new();
        let digest = self.content(size, Some(&mut bytes))?;
        let record = serde_json::from_slice(&bytes)
            .map_err(|_| Error::Integrity("unsupported bundle format".into()))?;
        Ok((record, digest))
    }
}

#[cfg(test)]
#[path = "backup_reader_tests.rs"]
mod tests;
