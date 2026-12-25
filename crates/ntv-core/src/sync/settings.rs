//! What this computer remembers about a synced project: the folder, and the
//! newest file there it has seen. Kept beside the history stores, not in one:
//! it names this computer's way to the server and never travels.
//!
//! The position only saves reading old files again. Without it, or when the
//! folder no longer matches it, sync reads the folder from its beginning.
use super::SyncPlace;
use crate::setup_paths::SafeDir;
use crate::{Error, Result, SyncReport};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::File;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    format: u32,
    pub place: SyncPlace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    /// Numbers of the saves here that the project went on without, as the
    /// last sync found them in the history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<u64>,
    /// `Unfinished::record` of the last change these settings include.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub includes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Position {
    /// Number and checksum of the newest file seen.
    pub number: u64,
    pub digest: String,
    /// The newest save there, and the ignore list there.
    pub head: Uuid,
    pub ignores: Vec<String>,
}

impl Settings {
    pub fn new(place: SyncPlace) -> Self {
        Self {
            format: 1,
            place,
            position: None,
            left_out: Vec::new(),
            includes: None,
        }
    }

    /// For another folder, not read yet.
    pub fn moved(place: SyncPlace, known: Option<Settings>) -> Self {
        let mut settings = known.unwrap_or_else(|| Self::new(place.clone()));
        settings.place = place;
        settings.position = None;
        settings
    }
}

/// What a sync is about to change here, written before it does. If it stops
/// half way, the next NTV command finishes the change without knowing what
/// it was; the next sync, or status, reads it here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Unfinished {
    pub place: SyncPlace,
    /// Where the folder stands once this is done.
    pub position: Position,
    /// The last history record of the change: its number, and the checksum
    /// that tells it from another change that took the number instead.
    pub number: u64,
    pub record: String,
    pub report: SyncReport,
}

/// The settings as an interrupted sync would have left them, had it gone on
/// after the change that was `finished` since.
pub(crate) fn continued(
    known: Option<Settings>,
    finished: Option<&Unfinished>,
) -> Option<Settings> {
    let Some(finished) = finished else {
        return known;
    };
    let includes = |k: &Settings| k.includes.as_ref() == Some(&finished.record);
    if known.as_ref().is_some_and(includes) {
        return known;
    }
    let mut settings = match known {
        Some(known) if known.place == finished.place => known,
        known => Settings::moved(finished.place.clone(), known),
    };
    let seen = settings.position.as_ref().map_or(0, |p| p.number);
    if seen < finished.position.number {
        settings.position = Some(finished.position.clone());
    }
    let set_aside = finished.report.set_aside.iter().map(|s| s.number);
    settings.left_out.extend(set_aside);
    settings.left_out.sort();
    settings.left_out.dedup();
    settings.includes = Some(finished.record.clone());
    Some(settings)
}

/// The settings of one project, held by one sync at a time.
pub(crate) struct SyncFiles {
    directory: SafeDir,
    project: Uuid,
    name: String,
    _lock: File,
}

pub(super) fn folder() -> Result<SafeDir> {
    let root = crate::data_location::default_data_root()?;
    let directory = SafeDir::open(&root.join("sync"), true)?;
    directory.require_owned()?;
    Ok(directory)
}

fn read(directory: &SafeDir, name: &str) -> Result<Option<Settings>> {
    let bytes = match directory.read(name) {
        Ok(bytes) => bytes,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let settings: Settings = serde_json::from_slice(&bytes).map_err(|_| {
        Error::Message(
            "the sync settings cannot be read; set them again with ntv sync --to HOST:FOLDER"
                .into(),
        )
    })?;
    if settings.format != 1 {
        return Err(Error::Message(
            "the sync settings were written by a newer NTV".into(),
        ));
    }
    Ok(Some(settings))
}

fn unfinished_name(project: Uuid) -> String {
    format!("{project}.unfinished.json")
}

fn read_unfinished(directory: &SafeDir, project: Uuid) -> Result<Option<Unfinished>> {
    match directory.read(&unfinished_name(project)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl SyncFiles {
    pub fn open(project: Uuid) -> Result<Self> {
        let directory = folder()?;
        let lock = directory.open_file(&format!("{project}.lock"), true, true)?;
        lock.try_lock_exclusive().map_err(|_| Error::Busy)?;
        Ok(Self {
            directory,
            project,
            name: format!("{project}.json"),
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<Settings>> {
        read(&self.directory, &self.name)
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        self.directory
            .replace(&self.name, &serde_json::to_vec_pretty(settings)?)
    }

    pub fn unfinished(&self) -> Result<Option<Unfinished>> {
        read_unfinished(&self.directory, self.project)
    }

    pub fn note_unfinished(&self, what: &Unfinished) -> Result<()> {
        let name = unfinished_name(self.project);
        self.directory
            .replace(&name, &serde_json::to_vec_pretty(what)?)?;
        crate::fault::point("sync_noted")
    }

    pub fn forget_unfinished(&self) -> Result<()> {
        let path = self.directory.anchored();
        match std::fs::remove_file(path.join(unfinished_name(self.project))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => self.directory.sync(),
        }
    }
}

/// The settings of `project` as they are, creating nothing.
pub(crate) fn peek(project: Uuid) -> Result<(Option<Settings>, Option<Unfinished>)> {
    let root = crate::data_location::default_data_root()?.join("sync");
    if std::fs::symlink_metadata(&root).is_err() {
        return Ok((None, None));
    }
    let directory = SafeDir::open(&root, false)?;
    Ok((
        read(&directory, &format!("{project}.json"))?,
        read_unfinished(&directory, project)?,
    ))
}

/// A private scratch file that is gone when closed, however sync ends.
pub(crate) fn scratch() -> Result<File> {
    let directory = folder()?;
    let name = format!(".ntv-tmp-{}", Uuid::new_v4());
    let file = directory.create_new(&name)?;
    std::fs::remove_file(directory.anchored().join(&name))?;
    Ok(file)
}
