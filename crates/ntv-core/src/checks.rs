//! What this computer knows about a project's check: the command that tells
//! whether it works, and how it ended on the files tried so far. Kept beside
//! the history stores, not in one: which tools are installed belongs to the
//! computer, and a result can always be had again.
use crate::setup_paths::SafeDir;
use crate::{Error, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::File;
use uuid::Uuid;

/// Results kept; the oldest go first.
const KEPT: usize = 500;

/// How the check ended on one exact set of files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Tested {
    /// Digest of the saved file list.
    pub files: String,
    /// What the command could depend on besides them, as `Tryout::around`
    /// saw it.
    #[serde(default)]
    pub around: String,
    pub works: bool,
    pub ending: String,
    /// The end of what the command wrote; empty when it works.
    pub output: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Settings {
    format: u32,
    pub command: Vec<String>,
    /// Chosen here, and the rest of the team does not know yet.
    #[serde(default)]
    pub untold: bool,
    #[serde(default)]
    tested: Vec<Tested>,
}

impl Settings {
    pub fn new(command: Vec<String>) -> Self {
        Self {
            format: 1,
            command,
            untold: false,
            tested: Vec::new(),
        }
    }

    pub fn of(&self, files: &str) -> Option<&Tested> {
        self.tested.iter().rev().find(|t| t.files == files)
    }

    fn add(&mut self, tested: Tested) {
        self.tested.retain(|t| t.files != tested.files);
        self.tested.push(tested);
        let extra = self.tested.len().saturating_sub(KEPT);
        self.tested.drain(..extra);
    }

    /// As a person typed it, for telling only.
    pub fn shown(&self) -> String {
        self.command.join(" ")
    }
}

/// The settings of one project, held by one check at a time.
pub(crate) struct CheckFile {
    directory: SafeDir,
    name: String,
    _lock: File,
}

fn read(directory: &SafeDir, name: &str) -> Result<Option<Settings>> {
    let bytes = match directory.read(name) {
        Ok(bytes) => bytes,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let unread = || {
        Error::Message(
            "the check's settings cannot be read; set it again: ntv check -- COMMAND".into(),
        )
    };
    let settings: Settings = serde_json::from_slice(&bytes).map_err(|_| unread())?;
    match settings.format {
        1 if !settings.command.is_empty() => Ok(Some(settings)),
        _ => Err(unread()),
    }
}

impl CheckFile {
    /// `Busy` while another check of this project runs, unless `wait`.
    pub fn open(project: Uuid, wait: bool) -> Result<Self> {
        let root = crate::data_location::default_data_root()?;
        let directory = SafeDir::open(&root.join("checks"), true)?;
        directory.require_owned()?;
        let lock = directory.open_file(&format!("{project}.lock"), true, true)?;
        match wait {
            true => lock.lock_exclusive()?,
            false => lock.try_lock_exclusive().map_err(|_| Error::Busy)?,
        }
        Ok(Self {
            directory,
            name: format!("{project}.json"),
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<Settings>> {
        read(&self.directory, &self.name)
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(settings)?;
        self.directory.replace(&self.name, &bytes)
    }

    pub fn note(&self, settings: &mut Settings, tested: Tested) -> Result<()> {
        settings.add(tested);
        self.save(settings)
    }

    pub fn remove(&self) -> Result<()> {
        match std::fs::remove_file(self.directory.anchored().join(&self.name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => self.directory.sync(),
        }
    }
}

/// The settings of `project` as they are, creating and waiting for nothing.
pub(crate) fn peek(project: Uuid) -> Result<Option<Settings>> {
    let root = crate::data_location::data_root_to_read()?.join("checks");
    if std::fs::symlink_metadata(&root).is_err() {
        return Ok(None);
    }
    read(&SafeDir::open(&root, false)?, &format!("{project}.json"))
}
