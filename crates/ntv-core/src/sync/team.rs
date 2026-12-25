//! What a team shares beside its saves: the conversation and the command
//! that checks the project. It has a folder of its own in the sync folder,
//! with numbered files that are only ever added, as saves have.
//!
//! ```text
//! ntv-team 1\n | JSON | 64 hex digits, the checksum of everything before
//! ```
//!
//! Each file repeats what the one before it held, so the newest is all that
//! has to be read. After `FULL` messages a file begins again and names the
//! last one of the earlier ones.
use super::settings::folder;
use super::{SyncPlace, scratch};
use crate::setup_paths::SafeDir;
use crate::{Error, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, Write};
use uuid::Uuid;

const MAGIC: &[u8] = b"ntv-team 1\n";
const CHECKSUM: usize = 64;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Messages in one file.
pub(crate) const FULL: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamCheck {
    pub command: Vec<String>,
    /// Who chose it.
    pub by: String,
}

/// A path that everybody keeps on their own computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPrivate {
    pub path: String,
    /// Who did so first.
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TeamMessage {
    pub id: Uuid,
    pub time: String,
    pub by: String,
    /// Whose computer it was said on.
    pub from: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Page {
    pub project: Uuid,
    pub number: u64,
    /// The file with the messages before these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<TeamCheck>,
    /// Names only: what is in these files never comes here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<TeamPrivate>,
    /// Oldest first.
    pub messages: Vec<TeamMessage>,
}

fn damaged(what: &str) -> Error {
    Error::SyncDamaged(format!("in team: {what}"))
}

impl Page {
    /// File `number` of `place`, and the checksum it ends with.
    pub fn read(place: &SyncPlace, project: Uuid, number: u64) -> Result<(Self, String)> {
        let mut file = scratch()?;
        place.read(number, &file)?;
        if file.metadata()?.len() > MAX_BYTES {
            return Err(damaged("a file is too large"));
        }
        let mut bytes = Vec::new();
        file.rewind()?;
        file.read_to_end(&mut bytes)?;
        let (page, digest) = Self::parse(&bytes)?;
        if page.number != number || page.older.is_some_and(|older| older >= number) {
            return Err(damaged("its files do not follow each other"));
        }
        if page.project != project {
            return Err(Error::Message(format!(
                "{} belongs to another project",
                place.label()
            )));
        }
        Ok((page, digest))
    }

    fn parse(bytes: &[u8]) -> Result<(Self, String)> {
        let at = bytes.len().checked_sub(CHECKSUM);
        let (body, digest) = bytes.split_at(at.ok_or_else(|| damaged("too short"))?);
        if blake3::hash(body).to_hex().as_bytes() != digest {
            return Err(damaged("checksum mismatch"));
        }
        let Some(json) = body.strip_prefix(MAGIC) else {
            return Err(Error::Message(
                "that folder was written by a newer NTV; update NTV on this computer".into(),
            ));
        };
        let page: Self = serde_json::from_slice(json).map_err(|_| damaged("malformed file"))?;
        let name = |n: &str| crate::engine::valid_principal(n);
        let fits = |m: &TeamMessage| {
            name(&m.by)
                && name(&m.from)
                && chrono::DateTime::parse_from_rfc3339(&m.time).is_ok()
                && crate::engine::valid_message(&m.text)
        };
        let checks = |c: &TeamCheck| name(&c.by) && !c.command.is_empty();
        let plain = |p: &TeamPrivate| {
            let path = crate::path::normalize_relative(std::path::Path::new(&p.path), false);
            name(&p.by) && path.is_ok_and(|path| path == p.path)
        };
        if !page.messages.iter().all(fits)
            || !page.check.as_ref().is_none_or(checks)
            || !page.private.iter().all(plain)
        {
            return Err(damaged("invalid content"));
        }
        Ok((page, String::from_utf8_lossy(digest).into_owned()))
    }

    /// Adds this file after the one that ends with `previous`. `None`:
    /// somebody else added one first.
    pub fn add(&self, place: &SyncPlace, previous: Option<&str>) -> Result<Option<String>> {
        let mut bytes = MAGIC.to_vec();
        serde_json::to_writer(&mut bytes, self)?;
        let digest = blake3::hash(&bytes).to_hex().to_string();
        bytes.extend(digest.as_bytes());
        let mut file = scratch()?;
        file.write_all(&bytes)?;
        file.rewind()?;
        let added = place.add(self.number, previous, &file, bytes.len() as u64)?;
        Ok(added.then_some(digest))
    }
}

/// How far this computer has followed the team's folder. Without it the
/// folder is read from its beginning; messages known here are told apart by
/// their IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TeamState {
    format: u32,
    pub place: SyncPlace,
    /// The newest file read, and its checksum; 0: there was none.
    pub number: u64,
    pub digest: String,
    /// Messages said here in records up to this one are there.
    pub told: u64,
    pub check: Option<TeamCheck>,
    /// The private paths of the newest file read.
    #[serde(default)]
    pub private: Vec<TeamPrivate>,
    /// Paths kept private here although somebody took them off that list.
    #[serde(default)]
    pub own: Vec<String>,
}

impl TeamState {
    pub fn new(place: SyncPlace) -> Self {
        Self {
            format: 1,
            place,
            number: 0,
            digest: String::new(),
            told: 0,
            check: None,
            private: Vec::new(),
            own: Vec::new(),
        }
    }
}

/// The state of one project, held by one command at a time.
pub(crate) struct TeamFiles {
    directory: SafeDir,
    name: String,
    _lock: File,
}

/// Unreadable is as good as none: everything is read again.
fn read(directory: &SafeDir, name: &str) -> Result<Option<TeamState>> {
    match directory.read(name) {
        Ok(bytes) => {
            let state = serde_json::from_slice(&bytes).ok();
            Ok(state.filter(|s: &TeamState| s.format == 1))
        }
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl TeamFiles {
    pub fn open(project: Uuid) -> Result<Self> {
        let directory = folder()?;
        let lock = directory.open_file(&format!("{project}.team.lock"), true, true)?;
        lock.lock_exclusive()?;
        Ok(Self {
            directory,
            name: format!("{project}.team.json"),
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<TeamState>> {
        read(&self.directory, &self.name)
    }

    pub fn save(&self, state: &TeamState) -> Result<()> {
        self.directory
            .replace(&self.name, &serde_json::to_vec_pretty(state)?)
    }
}

/// The state as it is, creating and waiting for nothing.
pub(crate) fn peek_team(project: Uuid) -> Result<Option<TeamState>> {
    let root = crate::data_location::data_root_to_read()?.join("sync");
    if std::fs::symlink_metadata(&root).is_err() {
        return Ok(None);
    }
    read(
        &SafeDir::open(&root, false)?,
        &format!("{project}.team.json"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        Page {
            project: Uuid::new_v4(),
            number: 1,
            older: None,
            check: Some(TeamCheck {
                command: vec!["cargo".into(), "test".into()],
                by: "ann".into(),
            }),
            private: vec![TeamPrivate {
                path: "config/.env".into(),
                by: "ann".into(),
            }],
            messages: vec![TeamMessage {
                id: Uuid::new_v4(),
                time: "2026-12-25T10:00:00.000Z".into(),
                by: "codex".into(),
                from: "ann".into(),
                text: "price() is price_of() now".into(),
            }],
        }
    }

    fn bytes(page: &Page) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        serde_json::to_writer(&mut bytes, page).unwrap();
        let digest = blake3::hash(&bytes).to_hex().to_string();
        bytes.extend(digest.as_bytes());
        bytes
    }

    #[test]
    fn a_file_is_read_as_written_or_not_at_all() {
        let good = page();
        let written = bytes(&good);
        assert_eq!(Page::parse(&written).unwrap().0, good);
        for at in [0, 20, written.len() - 1] {
            let mut bad = written.clone();
            bad[at] ^= 1;
            assert!(matches!(Page::parse(&bad), Err(Error::SyncDamaged(_))));
        }
        assert!(Page::parse(&written[..40]).is_err());
        let mut bad = good.clone();
        bad.messages[0].by = "not a name\u{1b}[2J".into();
        assert!(Page::parse(&bytes(&bad)).is_err());
        let mut bad = good.clone();
        bad.messages[0].text = " ".into();
        assert!(Page::parse(&bytes(&bad)).is_err());
        let mut bad = good.clone();
        bad.private[0].path = "../.env".into();
        assert!(Page::parse(&bytes(&bad)).is_err());
        let mut bad = good;
        bad.check.as_mut().unwrap().command.clear();
        assert!(Page::parse(&bytes(&bad)).is_err());
    }
}
