//! `ntv sync` for a project here: read what is new in the folder, bring it
//! in, send what is missing there. The network is only used while the
//! history store is unlocked; what was read is compared again under the lock.
use super::sync_report::{SyncOptions, SyncReport, SyncedSave};
use super::sync_step::Step;
use super::*;
use crate::fsutil::warn;
use crate::sync::{
    Pack, PackProject, Position, Settings, SyncFiles, SyncPlace, continued, scratch,
};
use std::io::{Seek, SeekFrom};
use std::rc::Rc;

/// Times another computer may add a file while this one syncs.
const ATTEMPTS: usize = 5;

pub(super) struct Outgoing {
    pub file: fs::File,
    pub size: u64,
    pub saves: Vec<SyncedSave>,
    /// The ignore list here when this was made; `position` has the one sent.
    pub ours: Vec<String>,
    pub ignores_changed: bool,
    pub position: Position,
}

/// Reads the files after `position`, checking that they are numbered and
/// linked without a gap and belong to `project` (`None`: any one project).
pub(super) fn read_new(
    place: &SyncPlace,
    position: Option<&Position>,
    newest: u64,
    project: Option<&PackProject>,
) -> Result<Vec<Pack>> {
    let mut packs: Vec<Pack> = Vec::new();
    let file = Rc::new(scratch()?);
    for number in position.map_or(0, |p| p.number) + 1..=newest {
        let begin = (&*file).seek(SeekFrom::End(0))?;
        place.read(number, &file)?;
        let pack = Pack::open(&file, begin)?;
        let last = packs.last();
        let previous = last.map(|p| &p.digest).or(position.map(|p| &p.digest));
        if pack.header.number != number || pack.header.previous.as_ref() != previous {
            return Err(Error::SyncDamaged(
                "its files do not follow each other".into(),
            ));
        }
        let owner = project.or(last.map(|p| &p.header.project));
        if owner.is_some_and(|p| *p != pack.header.project) {
            return Err(Error::Message(format!(
                "{} holds a different project; choose another folder",
                place.label()
            )));
        }
        packs.push(pack);
    }
    // Saves continue across files, and none comes twice.
    let mut newest = position.map(|p| p.head);
    let mut seen: BTreeSet<Uuid> = newest.into_iter().collect();
    for save in packs.iter().flat_map(|p| &p.header.saves) {
        if save.parent != newest || !seen.insert(save.id) {
            return Err(Error::SyncDamaged(
                "its saves do not follow each other".into(),
            ));
        }
        newest = Some(save.id);
    }
    Ok(packs)
}

/// Where the folder stands once `packs`, read after `before`, are known.
pub(super) fn position_after(before: Option<&Position>, packs: &[Pack]) -> Option<Position> {
    let last = match packs.last() {
        Some(last) => last,
        None => return before.cloned(),
    };
    let head = packs
        .iter()
        .flat_map(|p| &p.header.saves)
        .last()
        .map(|s| s.id)
        .or(before.map(|p| p.head))?;
    Some(Position {
        number: last.header.number,
        digest: last.digest.clone(),
        head,
        ignores: last.header.ignores.clone(),
    })
}

/// What a sync that failed leaves for the next one and for status.
fn after_failure(files: &SyncFiles, settings: &Settings, error: &Error) -> Result<()> {
    let Some(mut known) = files.load()? else {
        return Ok(());
    };
    // The folder is not what was remembered: until a sync has compared
    // everything, nobody can say what it has.
    if known.place == settings.place
        && known.position.is_some()
        && (settings.position.is_none() || matches!(error, Error::SyncDamaged(_)))
    {
        known.position = None;
        files.save(&known)?;
    }
    // Told now, and in the settings.
    match files.unfinished()? {
        Some(noted) if known.includes.as_ref() == Some(&noted.record) => files.forget_unfinished(),
        _ => Ok(()),
    }
}

impl Context {
    pub fn sync(&mut self, options: &SyncOptions) -> Result<SyncReport> {
        self.require_owner()?;
        self.require_writable()?;
        self.require_its_data_directory()?;
        let files = SyncFiles::open(self.project.id)?;
        let known = match files.load() {
            // A folder given now replaces settings that cannot be read.
            Err(_) if options.to.is_some() => None,
            other => other?,
        };
        let finished = self.finished_since(files.unfinished()?)?;
        let known = continued(known, finished.as_ref());
        if let (Some(known), Some(_)) = (&known, &finished) {
            files.save(known)?;
        }
        let mut settings = match (&options.to, known) {
            (Some(place), Some(known)) if known.place == *place => known,
            (Some(place), known) => Settings::moved(place.clone(), known),
            (None, Some(known)) => known,
            (None, None) => return Err(Error::SyncNotSet),
        };
        settings
            .place
            .require_outside(&[&self.root, &self.store.root, &data_root()?])?;
        let mut report = SyncReport {
            place: settings.place.label(),
            earlier: finished.map(|f| Box::new(f.report)),
            ..SyncReport::default()
        };
        let result = self
            .sync_rounds(&files, &mut settings, options, &mut report)
            .and_then(|()| files.forget_unfinished());
        report.left_out = settings.left_out.clone();
        let Err(error) = result else {
            return Ok(report);
        };
        if let Err(e) = after_failure(&files, &settings, &error) {
            warn(format_args!("the next sync may tell this again: {e}"));
        }
        // What was done stays done, so it is told.
        Err(match report.did_something() {
            true => Error::SyncPartly(Box::new(report), Box::new(error)),
            false => error,
        })
    }

    /// Saves `settings` with what the history here shows by now.
    fn remember(&self, files: &SyncFiles, settings: &mut Settings) -> Result<()> {
        if let Some(done) = self.finished_since(files.unfinished()?)? {
            settings.includes = Some(done.record);
        }
        settings.left_out = self.left_out()?;
        files.save(settings)
    }

    fn sync_rounds(
        &mut self,
        files: &SyncFiles,
        settings: &mut Settings,
        options: &SyncOptions,
        report: &mut SyncReport,
    ) -> Result<()> {
        let project = PackProject {
            id: self.project.id,
            owner: match &self.project.shared_owner {
                Some(owner) => owner.clone(),
                None => self.project.owner.clone(),
            },
            created_at: self.project.created_at.clone(),
        };
        for _ in 0..ATTEMPTS {
            let known = settings.position.as_ref().map(|p| p.digest.as_str());
            let latest = settings.place.latest(known)?;
            let newest = latest.as_ref().map_or(0, |l| l.number);
            // The folder was emptied, replaced or put back to an older copy.
            if settings.position.as_ref().is_some_and(|p| {
                p.number > newest
                    || (p.number == newest && latest.as_ref().is_some_and(|l| l.digest != p.digest))
            }) {
                settings.position = None;
            }
            let read = read_new(
                &settings.place,
                settings.position.as_ref(),
                newest,
                Some(&project),
            );
            let packs = match read {
                // Files that do not fit what was seen before: read them all.
                Err(Error::SyncDamaged(_)) if settings.position.is_some() => {
                    settings.position = None;
                    continue;
                }
                other => other?,
            };
            let step = self.sync_step(files, settings, &packs, &project, options, report)?;
            match step {
                Step::Reread => settings.position = None,
                Step::Done(position) => {
                    settings.position = Some(position);
                    return self.remember(files, settings);
                }
                Step::Hold(position, held) => {
                    settings.position = position;
                    report.unsent = held;
                    return self.remember(files, settings);
                }
                Step::Again(position) => {
                    settings.position = Some(position);
                    self.remember(files, settings)?;
                }
                Step::Send(out) => {
                    let last = packs.last().map(|p| &p.digest);
                    let previous = last.or(settings.position.as_ref().map(|p| &p.digest));
                    if settings.place.add(
                        out.position.number,
                        previous.map(String::as_str),
                        &out.file,
                        out.size,
                    )? {
                        report.sent.extend(out.saves.iter().cloned());
                        report.ignores_changed |= out.ignores_changed;
                        crate::fault::point("sync_sent")?;
                        // The position goes last: without it, the list here
                        // would look like a change made here since.
                        self.settle_sent(files, &settings.place, &out, report)?;
                        settings.position = Some(out.position);
                        return self.remember(files, settings);
                    }
                }
            }
        }
        Err(Error::Message(
            "another computer kept syncing at the same time; run the same command again".into(),
        ))
    }
}
