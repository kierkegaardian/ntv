//! A private file stays private under another name: which file it is on this
//! disk does not change when somebody renames or links it. What is known is
//! kept beside the history stores, not in one, and says nothing about what
//! is in the files.
use crate::setup_paths::SafeDir;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::time::UNIX_EPOCH;
use uuid::Uuid;

/// Files remembered for a project.
const MOST: usize = 10_000;

/// Never the same for two files, also after one of them was deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct FileId {
    pub inode: u64,
    /// Nanoseconds from 1970 until it was made.
    born: u128,
}

impl FileId {
    /// `None` where the file system does not say when a file was made.
    pub fn of(about: &Metadata) -> Option<Self> {
        let born = about.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
        about.is_file().then(|| Self {
            inode: about.ino(),
            born: born.as_nanos(),
        })
    }
}

/// The private files of a project as they were seen last.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub files: BTreeSet<(String, FileId)>,
}

pub(crate) fn seen(project: Uuid) -> Result<Seen> {
    let missing = |e: &Error| matches!(e, Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound);
    let root = crate::data_location::data_root_to_read()?.join("private");
    if std::fs::symlink_metadata(&root).is_err() {
        return Ok(Seen::default());
    }
    match SafeDir::open(&root, false)?.read(&format!("{project}.json")) {
        Err(e) if missing(&e) => Ok(Seen::default()),
        bytes => Ok(serde_json::from_slice(&bytes?)?),
    }
}

/// Adds `files`; one that is not there any more may come back under another
/// name, so it stays known.
pub(crate) fn remember(project: Uuid, files: BTreeSet<(String, FileId)>) -> Result<()> {
    let before = seen(project)?;
    let new = files.iter().map(|(_, id)| *id).collect::<BTreeSet<_>>();
    let old = before.files.iter().filter(|(_, id)| !new.contains(id));
    let old: Vec<_> = old.cloned().collect();
    let now = Seen {
        files: files.into_iter().chain(old).take(MOST).collect(),
    };
    if now == before {
        return Ok(());
    }
    let root = crate::data_location::default_data_root()?.join("private");
    let folder = SafeDir::open(&root, true)?;
    folder.require_owned()?;
    folder.replace(&format!("{project}.json"), &serde_json::to_vec(&now)?)
}
