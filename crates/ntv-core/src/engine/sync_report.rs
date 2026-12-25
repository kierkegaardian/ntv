//! What `ntv sync` is asked to do and what it reports.
use super::*;
use crate::sync::{SyncPlace, Unfinished};

#[derive(Debug, Clone, Default)]
pub struct SyncOptions {
    /// Sync with this folder from now on.
    pub to: Option<SyncPlace>,
    /// When both sides have new saves: continue from theirs. The saves made
    /// here stay in this computer's history.
    pub take_theirs: bool,
    /// Files or folders to take whole from this computer, or from the other
    /// one, where both changed the same part.
    pub mine: Vec<String>,
    pub theirs: Vec<String>,
    pub send: SyncSend,
    /// Also files that still have both versions marked.
    pub unfinished: bool,
}

/// Which saves may go to the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SyncSend {
    #[default]
    All,
    /// None: only bring in what is there, and combine it.
    None,
    /// Only while this is the project's last save.
    Through(Uuid),
}

/// A file both computers changed in a way that needs a decision.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SyncOverlap {
    pub path: String,
    /// What happened to it, for people.
    pub what: String,
}

/// A save that was sent or received, by its number on this computer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SyncedSave {
    pub number: u64,
    pub time: String,
    pub intent: String,
    /// Who made it (0.11.0).
    #[serde(default)]
    pub by: String,
    pub changed: usize,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SyncReport {
    pub place: String,
    /// What an earlier sync did before it was interrupted, with the place it
    /// used, if nobody was told yet. The rest is about this sync alone.
    pub earlier: Option<Box<SyncReport>>,
    pub sent: Vec<SyncedSave>,
    pub received: Vec<SyncedSave>,
    /// Saves made here that `take_theirs` left out of the project just now.
    pub set_aside: Vec<SyncedSave>,
    /// The save that has the changes of both computers, when both had new
    /// ones (0.11.0).
    #[serde(default)]
    pub combined: Vec<SyncedSave>,
    /// Files both changed whose text NTV merged for it.
    #[serde(default)]
    pub merged: Vec<String>,
    /// Files that both changed in the same place. They have both versions,
    /// marked, and nothing is sent until somebody has made one of them.
    #[serde(default)]
    pub both_versions: Vec<String>,
    /// Files with unsaved changes, kept as they were while saves came in.
    pub unsaved_kept: usize,
    /// Unsaved files under paths that are ignored from now on.
    pub now_ignored: Vec<String>,
    /// Files saved until now that everybody keeps on their own computer from
    /// now on: what was here is still here (0.11.0).
    #[serde(default)]
    pub now_private: Vec<String>,
    /// The ignore list changed here or there.
    pub ignores_changed: bool,
    /// Saves made here that are not sent yet: made while this ran, or held
    /// back.
    pub unsent: usize,
    /// Numbers of all saves in this computer's history that the project went
    /// on without. They are not sent.
    pub left_out: Vec<u64>,
}

impl SyncReport {
    /// This and what one more sync did right after it, as one.
    pub fn and_then(self, next: Result<SyncReport>) -> Result<SyncReport> {
        match next {
            Ok(next) => Ok(self.joined(next)),
            Err(Error::SyncPartly(next, why)) => {
                Err(Error::SyncPartly(Box::new(self.joined(*next)), why))
            }
            Err(why) if self.did_something() => {
                Err(Error::SyncPartly(Box::new(self), Box::new(why)))
            }
            Err(why) => Err(why),
        }
    }

    fn joined(mut self, next: SyncReport) -> SyncReport {
        self.earlier = self.earlier.or(next.earlier);
        self.sent.extend(next.sent);
        self.received.extend(next.received);
        self.set_aside.extend(next.set_aside);
        self.combined.extend(next.combined);
        self.merged.extend(next.merged);
        self.merged.sort();
        self.merged.dedup();
        self.now_ignored.extend(next.now_ignored);
        self.now_private.extend(next.now_private);
        SyncReport {
            unsaved_kept: next.unsaved_kept.max(self.unsaved_kept),
            ignores_changed: self.ignores_changed || next.ignores_changed,
            unsent: next.unsent,
            both_versions: next.both_versions,
            left_out: next.left_out,
            ..self
        }
    }

    pub(super) fn did_something(&self) -> bool {
        !self.sent.is_empty()
            || !self.received.is_empty()
            || self.ignores_changed
            || self.earlier.is_some()
    }
}

/// Where this project is synced, for `ntv status`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SyncStatus {
    pub place: String,
    /// Saves not sent yet; `None` when only a sync can tell.
    pub unsent: Option<usize>,
    /// As in `SyncReport`.
    pub both_versions: Vec<String>,
    /// As in `SyncReport`, when this was last synced.
    pub left_out: Vec<u64>,
}

/// Adds to `line` the saves whose changes a sync combined into one on it:
/// the project did not go on without those.
fn include_combined(line: &mut BTreeSet<Uuid>, records: &[(u64, Operation)]) {
    let made_from: BTreeMap<Uuid, Option<Uuid>> = records
        .iter()
        .filter_map(|(_, op)| Some((op.resulting_state?, op.base_state)))
        .filter(|(save, from)| Some(*save) != *from)
        .collect();
    // Newest first: a combined save can itself be combined later.
    for (_, op) in records.iter().rev() {
        if !op.resulting_state.is_some_and(|id| line.contains(&id)) {
            continue;
        }
        let mut cursor = op.combined;
        while let Some(id) = cursor
            && line.insert(id)
        {
            cursor = made_from.get(&id).copied().flatten();
        }
    }
}

impl Context {
    /// From what this computer remembers; the other side is not asked.
    /// `None`: not synced, or not the owner's directory.
    pub fn sync_status(&self) -> Result<Option<SyncStatus>> {
        if !self.is_owner() {
            return Ok(None);
        }
        // Another copy of this project may be the one synced from there.
        self.require_its_data_directory()?;
        let (settings, unfinished) = crate::sync::peek(self.project.id)?;
        let unfinished = self.finished_since(unfinished)?;
        let Some(settings) = crate::sync::continued(settings, unfinished.as_ref()) else {
            return Ok(None);
        };
        let sent = settings.position.map(|p| p.head);
        let unsent = self.saves_after(sent)?;
        Ok(Some(SyncStatus {
            place: settings.place.label(),
            unsent,
            both_versions: match unsent {
                None | Some(0) => Vec::new(),
                Some(n) => {
                    let line = self.line_of_saves()?;
                    self.still_marked(&line, line.len() - n)?
                }
            },
            left_out: settings.left_out,
        }))
    }

    /// `noted`, when what it announced has been done: a change that stops
    /// half way is finished by whichever command comes next.
    pub(super) fn finished_since(&self, noted: Option<Unfinished>) -> Result<Option<Unfinished>> {
        let Some(noted) = noted else {
            return Ok(None);
        };
        if noted.number >= self.store.state()?.next_operation {
            return Ok(None);
        }
        let last = fs::read(self.operation_file(noted.number))?;
        Ok((blake3::hash(&last).to_hex().as_str() == noted.record).then_some(noted))
    }

    pub(super) fn operation_file(&self, number: u64) -> PathBuf {
        self.store
            .root
            .join(format!("operations/{number:020}.json"))
    }

    /// Numbers of the project's saves that its line goes on without: those
    /// `take_theirs` set aside, and those NTV made before an undo. Agents'
    /// saves in their own work are not among them.
    pub(super) fn left_out(&self) -> Result<Vec<u64>> {
        let mut line = self.store.main_lineage()?;
        let mut left = Vec::new();
        let mut records = Vec::new();
        for number in 1..self.store.state()?.next_operation {
            let op: Operation = serde_json::from_slice(&fs::read(self.operation_file(number))?)?;
            records.push((number, op));
        }
        include_combined(&mut line, &records);
        for (number, op) in records {
            let saved = op
                .resulting_state
                .filter(|_| op.resulting_state != op.base_state);
            let owned = op.attribution.is_none()
                && matches!(
                    op.action.as_str(),
                    "save" | "undo" | "redo" | "restore" | "combine"
                );
            if owned && saved.is_some_and(|id| !line.contains(&id)) {
                left.push(number);
            }
        }
        Ok(left)
    }

    /// How many saves follow `sent` on the project's line; `None` when
    /// `sent` is not on it.
    pub(super) fn saves_after(&self, sent: Option<Uuid>) -> Result<Option<usize>> {
        let mut cursor = Some(self.store.state()?.head);
        let mut count = 0;
        while let Some(id) = cursor
            && cursor != sent
        {
            cursor = self.store.snapshot(id)?.parent;
            count += 1;
        }
        Ok(cursor.map(|_| count))
    }

    /// What to tell people about `saves` made or already recorded here.
    pub(super) fn told(&self, saves: &[Snapshot]) -> Result<Vec<SyncedSave>> {
        saves
            .iter()
            .map(|s| {
                let changed = match s.parent {
                    Some(parent) => self
                        .store
                        .manifest_changes(&self.store.snapshot(parent)?.manifest, &s.manifest)?
                        .len(),
                    None => self.store.manifest(&s.manifest)?.entries.len(),
                };
                Ok(SyncedSave {
                    number: s.sequence,
                    time: s.created_at.clone(),
                    intent: s.intent.clone(),
                    by: s.actor.clone(),
                    changed,
                })
            })
            .collect()
    }
}
