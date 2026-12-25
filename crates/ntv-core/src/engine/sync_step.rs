//! One look at a project and what was read from its sync folder, under the
//! project's lock: bring saves in, or prepare what the folder lacks.
use super::sync::{Outgoing, position_after};
use super::sync_combine::Ended;
use super::sync_incoming::Incoming;
use super::*;
use crate::sync::{
    Pack, PackProject, PackSave, Position, Relation, Settings, SyncFiles, SyncPlace, Unfinished,
    merge_ignores, relate,
};

pub(super) enum Step {
    /// Nothing left to do; remember this position.
    Done(Position),
    /// Saves came in; look at the folder again.
    Again(Position),
    /// What this computer remembered does not fit: read from the beginning.
    Reread,
    Send(Box<Outgoing>),
    /// This many saves could be sent, and may not.
    Hold(Option<Position>, usize),
}

impl Context {
    /// The project's line of saves, oldest first.
    pub(super) fn line_of_saves(&self) -> Result<Vec<Snapshot>> {
        let mut line = Vec::new();
        let mut cursor = Some(self.store.state()?.head);
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            cursor = snapshot.parent;
            line.push(snapshot);
        }
        line.reverse();
        Ok(line)
    }

    pub(super) fn sync_step(
        &mut self,
        files: &SyncFiles,
        settings: &Settings,
        packs: &[Pack],
        project: &PackProject,
        options: &SyncOptions,
        report: &mut SyncReport,
    ) -> Result<Step> {
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let state = self.store.state()?;
        if self.store.view(self.view.id)?.version != self.view.version
            || state.head_version != self.view.version
        {
            return Err(Error::StaleView);
        }
        let before = settings.position.as_ref();
        let line = self.line_of_saves()?;
        let here: Vec<_> = line.iter().map(|s| (s.id, &s.manifest)).collect();
        let saves: Vec<&PackSave> = packs.iter().flat_map(|p| &p.header.saves).collect();
        let there: Vec<_> = saves.iter().map(|s| (s.id, &s.manifest)).collect();
        let position = position_after(before, packs);
        let ours = self.store.policy()?.ignores;
        let theirs = position.as_ref().map_or(&[][..], |p| &p.ignores);
        let merged = merge_ignores(before.map_or(&[][..], |p| &p.ignores), &ours, theirs);
        let relation = relate(&here, before.map(|p| &p.head), &there);
        if let Relation::Send { from } | Relation::Both { here: from, .. } = relation
            && !options.unfinished
            && !options.take_theirs
        {
            let marked = self.still_marked(&line, from)?;
            if !marked.is_empty() {
                report.both_versions = marked;
                // What is new there comes in once this is one version again.
                return Ok(Step::Hold(before.cloned(), line.len() - from));
            }
        }
        let mut both = None;
        let (from, set_aside) = match relation {
            Relation::Send { from }
                if from < line.len()
                    && match options.send {
                        SyncSend::All => false,
                        SyncSend::None => true,
                        SyncSend::Through(last) => last != state.head,
                    } =>
            {
                return Ok(Step::Hold(position, line.len() - from));
            }
            Relation::Send { from } => {
                let tip = self.store.snapshot_manifest(state.head)?;
                let merged = self.usable_ignores(&ours, merged, (&tip, &tip))?;
                return match position {
                    Some(position) if from == line.len() && merged == theirs => {
                        let from = (&settings.place, &position);
                        self.sync_ignores(files, from, &ours, &merged, report)?;
                        Ok(Step::Done(position))
                    }
                    // The list here changes once this has arrived there.
                    position => Ok(Step::Send(Box::new(self.outgoing(
                        project,
                        position,
                        &line[from..],
                        ours,
                        merged,
                    )?))),
                };
            }
            Relation::Receive { from } => {
                self.refuse_returning(&saves[from..], settings)?;
                (from, Vec::new())
            }
            Relation::Both { here, there } => {
                self.refuse_returning(&saves[there..], settings)?;
                if options.take_theirs {
                    (there, self.told(&line[here..])?)
                } else {
                    // Something precedes both, or the two would be apart.
                    let base = &line[here.checked_sub(1).ok_or(Error::Unavailable)?];
                    both = Some((base, &line[here..]));
                    (there, Vec::new())
                }
            }
            Relation::Apart | Relation::Broken if before.is_some() => return Ok(Step::Reread),
            Relation::Broken => {
                return Err(Error::SyncDamaged(
                    "its saves contradict the ones here".into(),
                ));
            }
            Relation::Apart => {
                return Err(Error::Message(format!(
                    "{} holds unrelated saves of this project; choose another folder",
                    settings.place.label()
                )));
            }
        };
        // The position exists: saves to receive came from somewhere.
        let position = position.ok_or(Error::Unavailable)?;
        let incoming = Incoming::check(
            &self.store,
            self.project.format,
            packs,
            saves[from..].to_vec(),
        )?;
        let combined = match both {
            None => None,
            Some((base, mine)) => {
                let before = before.map_or(&[][..], |p| &p.ignores);
                let rules = position.ignores.iter();
                let new = rules.filter(|rule| !before.contains(rule));
                let ended = Ended::new(self, new.cloned())?;
                Some(self.combine_incoming(&incoming, (base, mine), &ended, options, settings)?)
            }
        };
        let newest = incoming.manifests.last().ok_or(Error::Unavailable)?;
        let newest = combined.as_ref().map_or(newest, |c| &c.manifest);
        let here = self.store.snapshot_manifest(state.head)?;
        let merged = self.usable_ignores(&ours, merged, (&here, newest))?;
        let same_there = merged == position.ignores;
        let mut about = Unfinished {
            place: settings.place.clone(),
            position: position.clone(),
            // Known once the saves have their numbers.
            number: 0,
            record: String::new(),
            report: report.clone(),
        };
        about.report.ignores_changed |= merged != ours;
        about.report.set_aside.extend(set_aside);
        let sends = combined.is_some();
        *report = self.receive(&incoming, combined, merged, about, files)?;
        Ok(if same_there && !sends {
            Step::Done(position)
        } else {
            Step::Again(position)
        })
    }

    /// Saves the project here went on without keep the numbers they have:
    /// they do not come in a second time.
    fn refuse_returning(&self, saves: &[&PackSave], settings: &Settings) -> Result<()> {
        let next = self.store.state()?.next_operation;
        let mut numbers = Vec::new();
        for save in saves {
            let path = format!("snapshots/{}.json", save.id);
            if !self.store.has_path(&path)? {
                continue;
            }
            let known: Snapshot = self.store.read_json(path)?;
            // One left by an interrupted sync has no history record yet.
            if known.sequence < next {
                let op: Operation =
                    serde_json::from_slice(&fs::read(self.operation_file(known.sequence))?)?;
                if op.resulting_state == Some(known.id) {
                    numbers.push(known.sequence);
                }
            }
        }
        match numbers.is_empty() {
            true => Ok(()),
            false => Err(Error::SyncReturns(settings.place.label(), numbers)),
        }
    }

    /// After `sent` arrived: its ignore list takes effect here too, beside
    /// changes made here meanwhile. Those, and newer saves, are for the next
    /// sync.
    pub(super) fn settle_sent(
        &self,
        files: &SyncFiles,
        place: &SyncPlace,
        sent: &Outgoing,
        report: &mut SyncReport,
    ) -> Result<()> {
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let now = self.store.policy()?.ignores;
        let merged = merge_ignores(&sent.ours, &now, &sent.position.ignores);
        let tip = self.store.snapshot_manifest(self.store.state()?.head)?;
        let merged = self.usable_ignores(&now, merged, (&tip, &tip))?;
        self.sync_ignores(files, (place, &sent.position), &now, &merged, report)?;
        report.unsent = self.saves_after(Some(sent.position.head))?.unwrap_or(0);
        Ok(())
    }
}
