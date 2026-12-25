//! The conversation and the check of a synced project travel by themselves,
//! apart from its saves: a word to the others does not wait until the work
//! it is about can go to them.
use super::*;
use crate::checks::CheckFile;
use crate::model::MessageOrigin;
use crate::sync::{Page, SyncPlace, TeamCheck, TeamFiles, TeamMessage, TeamPrivate, TeamState};
use std::collections::HashSet;

/// Times somebody else may add something while this is going on.
const ATTEMPTS: usize = 10;

/// What came of talking to the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamNews {
    pub place: String,
    pub received: usize,
    pub sent: usize,
    /// The check here is now this one, which somebody else chose.
    pub check: Option<TeamCheck>,
    /// Paths that are private here from now on, because they are for others.
    pub private: Vec<TeamPrivate>,
}

/// The files added after `known`, newest first, each with its checksum.
fn pages_after(
    place: &SyncPlace,
    project: Uuid,
    known: u64,
    newest: u64,
) -> Result<Vec<(Page, String)>> {
    let mut pages = Vec::new();
    let mut next = Some(newest);
    while let Some(number) = next.filter(|n| *n > known) {
        let (page, digest) = Page::read(place, project, number)?;
        next = page.older;
        pages.push((page, digest));
    }
    Ok(pages)
}

impl Context {
    /// Brings in what the others said and sends what was said here. `None`:
    /// this project is not synced. Whoever may speak here may do this.
    pub fn talk(&self) -> Result<Option<TeamNews>> {
        self.authorize_command("say")?;
        self.require_writable()?;
        self.require_its_data_directory()?;
        let Some(place) = crate::sync::peek(self.project.id)?.0.map(|s| s.place) else {
            return Ok(None);
        };
        let files = TeamFiles::open(self.project.id)?;
        let known = files.load()?.filter(|s| s.place == place);
        let mut state = known.unwrap_or_else(|| TeamState::new(place.clone()));
        let mut news = TeamNews {
            place: place.label(),
            ..TeamNews::default()
        };
        let folder = place.team();
        for _ in 0..ATTEMPTS {
            let latest = folder.latest(Some(&state.digest))?;
            let newest = latest.as_ref().map_or(0, |l| l.number);
            let seen = latest.as_ref().map_or("", |l| l.digest.as_str());
            // It was emptied, replaced or put back to an older copy.
            if newest < state.number || (newest == state.number && seen != state.digest) {
                state = TeamState::new(place.clone());
            }
            let mut pages = pages_after(&folder, self.project.id, state.number, newest)?;
            if pages.first().is_some_and(|(_, digest)| digest != seen) {
                return Err(Error::SyncDamaged("in team: checksum mismatch".into()));
            }
            let (mine, upto) = self.settle_messages(&pages, state.told, &mut news)?;
            let seen = std::mem::take(&mut state.private);
            state.private = match pages.first() {
                Some((page, _)) => page.private.clone(),
                None => seen.clone(),
            };
            let private = self.settle_private(&seen, &mut state, &mut news)?;
            if let Some((page, digest)) = pages.first() {
                state.number = page.number;
                state.digest.clone_from(digest);
                state.check.clone_from(&page.check);
            }
            let chosen = self.settle_check(state.check.as_ref(), &mut news)?;
            if mine.is_empty() && chosen.is_none() && private == state.private {
                state.told = upto;
                files.save(&state)?;
                return Ok(Some(news));
            }
            // What is added repeats the newest file.
            let last = match pages.is_empty() && state.number > 0 {
                true => Some(Page::read(&folder, self.project.id, state.number)?.0),
                false => pages.drain(..).next().map(|(page, _)| page),
            };
            let check = chosen.clone().or(state.check.clone());
            let next = self.next_page(last, &mine, check, private);
            let previous = (state.number > 0).then_some(state.digest.as_str());
            let Some(digest) = next.add(&folder, previous)? else {
                continue;
            };
            let sent = mine.len().min(crate::sync::FULL);
            news.sent += sent;
            state.number = next.number;
            state.digest = digest;
            state.check = next.check;
            state.private = next.private;
            state.told = match mine.get(sent) {
                None => upto,
                Some(_) => mine[sent - 1].0,
            };
            files.save(&state)?;
            if let Some(chosen) = chosen {
                self.check_was_told(&chosen.command)?;
            }
            if sent == mine.len() {
                return Ok(Some(news));
            }
        }
        Err(Error::Message(
            "the others kept talking at the same time; run the same command again".into(),
        ))
    }

    /// Records the messages in `pages` that are not known here, and returns
    /// those said here, by record number, that the folder lacks; with the
    /// last record looked at.
    fn settle_messages(
        &self,
        pages: &[(Page, String)],
        told: u64,
        news: &mut TeamNews,
    ) -> Result<(Vec<(u64, TeamMessage)>, u64)> {
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut known = HashSet::new();
        let mut mine = Vec::new();
        for op in self.all_operations()? {
            let Some(message) = op.message else { continue };
            known.insert(message.id);
            if message.from.is_none() && op.sequence > told {
                let said = TeamMessage {
                    id: message.id,
                    time: op.time,
                    by: op.actor,
                    from: self.project.owner.clone(),
                    text: op.intent,
                };
                mine.push((op.sequence, said));
            }
        }
        for message in pages.iter().rev().flat_map(|(page, _)| &page.messages) {
            mine.retain(|(_, m)| m.id != message.id);
            if known.insert(message.id) {
                let origin = MessageOrigin {
                    id: message.id,
                    from: Some(message.from.clone()),
                };
                let time = message.time.clone();
                self.record_message(&message.by, &message.text, time, origin)?;
                news.received += 1;
            }
        }
        Ok((mine, self.store.state()?.next_operation - 1))
    }

    fn next_page(
        &self,
        last: Option<Page>,
        mine: &[(u64, TeamMessage)],
        check: Option<TeamCheck>,
        private: Vec<TeamPrivate>,
    ) -> Page {
        let mine: Vec<_> = mine.iter().map(|(_, m)| m.clone()).collect();
        let mine = &mine[..mine.len().min(crate::sync::FULL)];
        let number = last.as_ref().map_or(0, |p| p.number) + 1;
        let (older, mut messages) = match last {
            Some(p) if p.messages.len() + mine.len() > crate::sync::FULL => {
                (Some(p.number), Vec::new())
            }
            Some(p) => (p.older, p.messages),
            None => (None, Vec::new()),
        };
        messages.extend_from_slice(mine);
        Page {
            project: self.project.id,
            number,
            older,
            check,
            private,
            messages,
        }
    }

    /// Keeps private here what others do, and returns the list that all of
    /// them should have. `state.private` is the one they have; `seen` is what
    /// it was when this computer last looked.
    ///
    /// A path taken off the list by somebody else stays private here: what
    /// this person has in it is not for others because one of them says so.
    fn settle_private(
        &self,
        seen: &[TeamPrivate],
        state: &mut TeamState,
        news: &mut TeamNews,
    ) -> Result<Vec<TeamPrivate>> {
        let has = |list: &[TeamPrivate], path: &str| list.iter().any(|p| p.path == path);
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut policy = self.store.policy()?;
        let theirs = state.private.clone();
        let shared = |path: &str| crate::policy::covered(&policy.not_private, path);
        state.own.retain(|p| policy.private.contains(p));
        let mut all = theirs.clone();
        all.retain(|p| !(shared(&p.path) && has(seen, &p.path)));
        for path in &policy.private {
            if has(&theirs, path) || state.own.contains(path) {
                continue;
            }
            if has(seen, path) {
                state.own.push(path.clone());
                continue;
            }
            all.push(TeamPrivate {
                path: path.clone(),
                by: self.project.owner.clone(),
            });
        }
        all.sort_by(|a, b| a.path.cmp(&b.path));
        let now = self.store.state()?;
        let tip = self.store.snapshot_manifest(now.head)?;
        // One that is still saved here becomes private with the save that
        // leaves it out.
        let new: Vec<_> = theirs
            .into_iter()
            .filter(|p| !policy.private.contains(&p.path) && !shared(&p.path))
            .filter(|p| !super::sync_ignores::hides(&p.path, &tip))
            .collect();
        if new.is_empty() {
            return Ok(all);
        }
        let paths: Vec<_> = new.iter().map(|p| p.path.clone()).collect();
        policy.keep_private(paths.clone());
        let (resulting_state, required_files) = self.install_metadata_operation(
            &now,
            &self.project.owner,
            "private",
            "private for everybody who has the project",
            paths,
        )?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: now.transaction_version,
            resulting_state,
            required_files,
            updates: vec![Store::mutable_update(
                "policies/current.json".into(),
                &policy,
            )?],
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })?;
        news.private.extend(new);
        Ok(all)
    }

    /// One check for the whole team: the last one somebody chose. Returns the
    /// one chosen here that the others do not know of yet. A computer whose
    /// owner did not ask for a check runs none.
    fn settle_check(
        &self,
        theirs: Option<&TeamCheck>,
        news: &mut TeamNews,
    ) -> Result<Option<TeamCheck>> {
        let Some(here) = crate::checks::peek(self.project.id)? else {
            return Ok(None);
        };
        // Nobody takes a check away for others, so none means none yet.
        if here.untold || theirs.is_none() {
            return Ok(Some(TeamCheck {
                command: here.command,
                by: self.project.owner.clone(),
            }));
        }
        let Some(theirs) = theirs.filter(|t| t.command != here.command) else {
            return Ok(None);
        };
        // While a check runs, its settings stay; the next time will do.
        let file = match CheckFile::open(self.project.id, false) {
            Err(Error::Busy) => return Ok(None),
            other => other?,
        };
        if file.load()?.is_some_and(|s| !s.untold) {
            file.save(&crate::checks::Settings::new(theirs.command.clone()))?;
            news.check = Some(theirs.clone());
        }
        Ok(None)
    }

    fn check_was_told(&self, command: &[String]) -> Result<()> {
        let file = match CheckFile::open(self.project.id, false) {
            // It is told once more the next time.
            Err(Error::Busy) => return Ok(()),
            other => other?,
        };
        match file.load()? {
            Some(mut settings) if settings.command == command => {
                settings.untold = false;
                file.save(&settings)
            }
            _ => Ok(()),
        }
    }

    /// Runs the team's check here from now on.
    pub fn take_offered_check(&self) -> Result<Option<TeamCheck>> {
        let Some(offered) = self.check_offered()? else {
            return Ok(None);
        };
        let file = CheckFile::open(self.project.id, false)?;
        file.save(&crate::checks::Settings::new(offered.command.clone()))?;
        Ok(Some(offered))
    }

    /// The team's check, as last seen, where this computer runs none.
    pub fn check_offered(&self) -> Result<Option<TeamCheck>> {
        if !self.is_owner() || crate::checks::peek(self.project.id)?.is_some() {
            return Ok(None);
        }
        Ok(crate::sync::peek_team(self.project.id)?.and_then(|s| s.check))
    }
}
