//! `ntv check`: whether the project works, told by a command its owner
//! chose, in a private copy of the saved files. An agent's work is tried
//! together with everybody else's changes before it goes in; if that breaks
//! a project that works, the agent gets it back with those changes in it.
use super::merge::merge_manifests;
use super::tryout::Tryout;
use super::*;
use crate::checks::{CheckFile, Settings, Tested};
use serde::Serialize;

/// Saves named between the last one that works and a broken one.
const NAMED: usize = 10;
/// The most of a command's output that goes into a note.
const NOTE_OUTPUT: usize = 1500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckedSave {
    pub number: u64,
    pub time: String,
    pub intent: String,
}

/// What the check says about the project's last save, or about work together
/// with it.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectCheck {
    pub command: String,
    pub save: CheckedSave,
    /// `None`: it has not been run on these files.
    pub works: Option<bool>,
    pub ending: String,
    pub output: String,
    pub seconds: u64,
    /// When broken: the newest save known to work.
    pub worked_at: Option<CheckedSave>,
    /// When broken: the saves after that one (all of them, or the last few),
    /// oldest first.
    pub since: Vec<CheckedSave>,
    pub since_count: usize,
    /// When broken: private files of the project that are not on this
    /// computer, which can be the reason.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Nobody else has the project yet, so it was compared with its own
    /// earlier saves.
    #[serde(skip)]
    pub nobody_else: bool,
}

/// The exact files that were tried together: work goes in only while both
/// sides are still these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub(crate) project: Uuid,
    pub(crate) work: Uuid,
}

/// Work and the project as they would be together, to be tried.
#[derive(Debug)]
pub struct Together {
    name: String,
    fit: Fit,
    save: Snapshot,
    before: Manifest,
    digest: String,
    merged: Manifest,
}

/// Whether changes may go in. `F` names exactly what was tried.
#[derive(Debug)]
pub enum Verdict<F> {
    /// There is no check.
    NotTried,
    Works(F, ProjectCheck),
    /// It fails with the changes, but without them it does not work either.
    BrokenBefore(F, ProjectCheck),
    Breaks(ProjectCheck),
}

/// What became of work that was kept out.
#[derive(Debug, Clone, Serialize)]
pub struct KeptOut {
    /// Files its agent (or the owner) has to decide, because unsaved edits
    /// in the work overlap changes that came in meanwhile.
    pub conflicts: Vec<String>,
    /// The agent was shown the command's output. It is not when that could
    /// tell about files outside its reach.
    pub output_shown: bool,
}

/// One check at a time: the settings, and the folder files are tried in.
struct Running {
    file: CheckFile,
    settings: Settings,
    place: Tryout,
}

impl Running {
    /// How the check ends on `files`. A success is known from before, as
    /// long as nothing else that counts has changed.
    fn test(
        &mut self,
        store: &Store,
        (digest, files): (&str, &Manifest),
        on: &str,
        again: bool,
    ) -> Result<Tested> {
        let around = self.place.around();
        if let Some(known) = self.settings.of(digest)
            && known.works
            && known.around == around
            && !again
        {
            return Ok(known.clone());
        }
        {
            let _lock = store.lock()?;
            self.place.put_files(store, files)?;
        }
        let started = std::time::Instant::now();
        let tried = self.place.run(&self.settings.command, on)?;
        let tested = Tested {
            files: digest.to_owned(),
            around,
            works: tried.works,
            ending: tried.ending,
            output: match tried.works {
                true => String::new(),
                false => tried.output,
            },
            seconds: started.elapsed().as_secs(),
        };
        self.file.note(&mut self.settings, tested.clone())?;
        Ok(tested)
    }
}

fn named(s: &Snapshot) -> CheckedSave {
    CheckedSave {
        number: s.sequence,
        time: s.created_at.clone(),
        intent: s.intent.clone(),
    }
}

/// The end of `text`, at most `limit` bytes, from the beginning of a line.
fn tail(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut from = text.len() - limit;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let cut = &text[from..];
    cut.split_once('\n').map_or(cut, |(_, rest)| rest)
}

impl Context {
    /// The project's check, for its owner. Agents are not told what it is:
    /// a command can name files they may not know of.
    pub fn check_command(&self) -> Result<Option<Vec<String>>> {
        if !self.is_owner() {
            return Ok(None);
        }
        Ok(crate::checks::peek(self.project.id)?.map(|s| s.command))
    }

    /// Sets the check, for a whole team if there is one, or with `None`
    /// removes it and its folder from this computer.
    pub fn set_check(&self, command: Option<Vec<String>>) -> Result<()> {
        self.require_owner()?;
        let file = CheckFile::open(self.project.id, false)?;
        let Some(command) = command else {
            file.remove()?;
            return Tryout::kept(self)?.finish();
        };
        let same = |s: &Settings| s.command == command;
        // Settings that cannot be read are replaced.
        if !file.load().is_ok_and(|s| s.as_ref().is_some_and(same)) {
            let mut settings = Settings::new(command);
            settings.untold = true;
            file.save(&settings)?;
        }
        Ok(())
    }

    fn running(&self, wait: bool) -> Result<Option<Running>> {
        self.require_owner()?;
        let file = CheckFile::open(self.project.id, wait)?;
        let Some(settings) = file.load()? else {
            return Ok(None);
        };
        Ok(Some(Running {
            place: Tryout::kept(self)?,
            settings,
            file,
        }))
    }

    /// What is known about `save` without running anything.
    fn report(
        &self,
        settings: &Settings,
        save: &Snapshot,
        tested: Option<&Tested>,
    ) -> Result<ProjectCheck> {
        let mut check = ProjectCheck {
            command: settings.shown(),
            save: named(save),
            works: tested.map(|t| t.works),
            ending: tested.map_or(String::new(), |t| t.ending.clone()),
            output: tested.map_or(String::new(), |t| t.output.clone()),
            seconds: tested.map_or(0, |t| t.seconds),
            worked_at: None,
            since: Vec::new(),
            since_count: 0,
            missing: Vec::new(),
            nobody_else: false,
        };
        if check.works != Some(false) {
            return Ok(check);
        }
        check.missing = self.missing_private()?;
        let mut cursor = Some(save.clone());
        while let Some(at) = cursor {
            if settings.of(&at.manifest).is_some_and(|t| t.works) {
                check.worked_at = Some(named(&at));
                break;
            }
            check.since_count += 1;
            if check.since.len() < NAMED {
                check.since.push(named(&at));
            }
            cursor = at.parent.map(|id| self.store.snapshot(id)).transpose()?;
        }
        check.since.reverse();
        if check.worked_at.is_none() {
            check.since.clear();
            check.since_count = 0;
        }
        Ok(check)
    }

    /// For `ntv status`: nothing is run. `None`: no check, or not the owner.
    pub fn check_known(&self) -> Result<Option<ProjectCheck>> {
        if !self.is_owner() {
            return Ok(None);
        }
        let Some(settings) = crate::checks::peek(self.project.id)? else {
            return Ok(None);
        };
        let _lock = self.read_guard()?;
        let save = self.store.snapshot(self.store.state()?.head)?;
        let tested = settings.of(&save.manifest);
        self.report(&settings, &save, tested).map(Some)
    }

    /// Runs the check on the last save (`again`: also when it is known to
    /// work). `None`: there is no check. `Busy`: another one runs, and
    /// `wait` is not set.
    pub fn check_saved(&self, again: bool, wait: bool) -> Result<Option<ProjectCheck>> {
        let Some(mut run) = self.running(wait)? else {
            return Ok(None);
        };
        let (save, files) = {
            let _lock = self.read_guard()?;
            let save = self.store.snapshot(self.store.state()?.head)?;
            let files = self.store.manifest(&save.manifest)?;
            (save, files)
        };
        let on = format!("#{} \"{}\"", save.sequence, save.intent);
        let tested = run.test(&self.store, (&save.manifest, &files), &on, again)?;
        let _lock = self.read_guard()?;
        self.report(&run.settings, &save, Some(&tested)).map(Some)
    }

    /// The project's files with those of `s`, as `combine` merges them, or
    /// the conflicts that are left.
    pub(super) fn merged_with(&self, s: &Session) -> Result<(Manifest, Vec<Conflict>)> {
        let policy = self.store.policy()?;
        let files = |id| Ok::<_, Error>(policy.without_dropped(self.store.snapshot_manifest(id)?));
        let conflicted = s.status == SessionStatus::Conflicted;
        let set: Option<ConflictSet> = match conflicted {
            true => Some(self.store.read_json(format!("conflicts/{}.json", s.name))?),
            false => None,
        };
        let (base, project, work) = match &set {
            Some(set) => (set.base_snapshot, set.project_snapshot, set.work_snapshot),
            None => (
                s.base_snapshot,
                self.store.state()?.head,
                s.current_snapshot,
            ),
        };
        let decided = set.as_ref().map(|set| set.conflicts.as_slice());
        merge_manifests(
            &self.store,
            &files(base)?,
            &files(project)?,
            &files(work)?,
            decided,
            "",
            "",
        )
    }

    /// `name` together with the project as last saved. `None`: there is no
    /// check or nothing to try, or combining will say what is in the way.
    pub fn work_to_try(&self, name: &str) -> Result<Option<Together>> {
        self.require_owner()?;
        if crate::checks::peek(self.project.id)?.is_none() {
            return Ok(None);
        }
        let _lock = self.read_guard()?;
        // Whatever else stops this work, combining says it.
        match self.review_acceptable(name) {
            Err(Error::Message(why)) if why.starts_with("you have unsaved") => {
                return Err(Error::Message(why));
            }
            Err(_) => return Ok(None),
            Ok(_) => {}
        }
        let session = self.store.session(name)?;
        let (merged, conflicts) = self.merged_with(&session)?;
        let save = self.store.snapshot(self.store.state()?.head)?;
        let before = self.store.manifest(&save.manifest)?;
        if !conflicts.is_empty() || changed_paths(&before, &merged).is_empty() {
            return Ok(None);
        }
        Ok(Some(Together {
            name: name.to_owned(),
            digest: self.store.install_manifest(&merged)?.0,
            fit: Fit {
                project: save.id,
                work: session.current_snapshot,
            },
            save,
            before,
            merged,
        }))
    }

    /// Runs the check on work together with the project, and if that fails
    /// on the project alone.
    pub fn check_with_work(&self, together: &Together, wait: bool) -> Result<Verdict<Fit>> {
        let Some(mut run) = self.running(wait)? else {
            return Ok(Verdict::NotTried);
        };
        let Together {
            name, fit, save, ..
        } = together;
        let on = format!("the project with `{name}`");
        let files = (together.digest.as_str(), &together.merged);
        let with = run.test(&self.store, files, &on, false)?;
        let mut told = ProjectCheck {
            works: Some(with.works),
            ending: with.ending.clone(),
            output: with.output.clone(),
            seconds: with.seconds,
            ..self.report(&run.settings, save, None)?
        };
        if with.works {
            return Ok(Verdict::Works(*fit, told));
        }
        let on = format!("#{} \"{}\"", save.sequence, save.intent);
        let files = (save.manifest.as_str(), &together.before);
        let without = run.test(&self.store, files, &on, false)?;
        if !without.works {
            return Ok(Verdict::BrokenBefore(*fit, told));
        }
        // What came in since the work began: the change it does not fit is
        // in the work, in one of these, or in both together.
        let _lock = self.read_guard()?;
        let since = self.store.session(name)?.base_snapshot;
        let mut cursor = save.clone();
        while cursor.id != since {
            told.since_count += 1;
            if told.since.len() < NAMED {
                told.since.push(named(&cursor));
            }
            match cursor.parent {
                Some(parent) => cursor = self.store.snapshot(parent)?,
                None => break,
            }
        }
        told.since.reverse();
        told.worked_at = Some(told.save.clone());
        Ok(Verdict::Breaks(told))
    }

    /// Whether the project as last saved here may go to the others: it works,
    /// or what they have does not work either. If they have nothing yet, one
    /// that has worked here has to work.
    pub fn check_to_send(&self, wait: bool) -> Result<Verdict<Uuid>> {
        let Some(mut run) = self.running(wait)? else {
            return Ok(Verdict::NotTried);
        };
        let there = crate::sync::peek(self.project.id)?.0;
        let there = there.and_then(|s| s.position).map(|p| p.head);
        let (save, files, theirs) = {
            let _lock = self.read_guard()?;
            let save = self.store.snapshot(self.store.state()?.head)?;
            let theirs = there.map(|id| {
                let theirs = self.store.snapshot(id)?;
                Ok::<_, Error>((self.store.manifest(&theirs.manifest)?, theirs))
            });
            let files = self.store.manifest(&save.manifest)?;
            (save, files, theirs.transpose()?)
        };
        let on = |s: &Snapshot| format!("#{} \"{}\"", s.sequence, s.intent);
        let mine = run.test(&self.store, (&save.manifest, &files), &on(&save), false)?;
        let without = match &theirs {
            Some((files, theirs)) if !mine.works => {
                let files = (theirs.manifest.as_str(), files);
                Some(run.test(&self.store, files, &on(theirs), false)?.works)
            }
            _ => None,
        };
        let _lock = self.read_guard()?;
        let mut told = self.report(&run.settings, &save, Some(&mine))?;
        told.nobody_else = theirs.is_none();
        let without = without.unwrap_or(told.worked_at.is_some());
        Ok(match (mine.works, without) {
            (true, _) => Verdict::Works(save.id, told),
            (false, false) => Verdict::BrokenBefore(save.id, told),
            (false, true) => Verdict::Breaks(told),
        })
    }

    /// Combine only while the project and the work are still what was tried.
    pub fn combine_only(&self, fit: Fit) {
        self.store.fit.set(Some(fit));
    }

    /// Gives work that breaks the check back to its agent: with everybody
    /// else's changes in its directory, and a note that says what failed.
    pub fn keep_out(&self, name: &str, check: &ProjectCheck) -> Result<KeptOut> {
        self.require_owner()?;
        let output_shown = self.reads_everything(name)?;
        let conflicts = match self.refresh(name)? {
            CombineResult::Conflicts { paths } => paths,
            CombineResult::Combined { .. } => Vec::new(),
        };
        if !conflicts.is_empty() {
            return Ok(KeptOut {
                conflicts,
                output_shown: false,
            });
        }
        self.send_back(name, &note(check, output_shown))?;
        Ok(KeptOut {
            conflicts,
            output_shown,
        })
    }

    /// Whether the work's agent may read every saved file, and those that
    /// came and went since the work began.
    fn reads_everything(&self, name: &str) -> Result<bool> {
        let _lock = self.read_guard()?;
        let session = self.store.session(name)?;
        let policy = self.store.task_policy(&session, None)?;
        let reads = |path: &str| {
            let owner = &self.project.owner;
            allowed(&policy, owner, &session.principal, path, Access::Read)
        };
        let mut at = self.store.snapshot(self.store.state()?.head)?;
        let full = self.store.manifest(&at.manifest)?;
        if !full.entries.iter().all(|e| reads(&e.path)) {
            return Ok(false);
        }
        while at.id != session.base_snapshot
            && let Some(parent) = at.parent
        {
            let before = self.store.snapshot(parent)?;
            let changes = self
                .store
                .manifest_changes(&before.manifest, &at.manifest)?;
            if !changes.iter().all(|path| reads(path)) {
                return Ok(false);
            }
            at = before;
        }
        Ok(true)
    }
}

/// What the agent reads. Without `everything`, nothing in it depends on files
/// it cannot see.
fn note(check: &ProjectCheck, everything: bool) -> String {
    const BEGIN: &str = "This breaks the project's check together with what others changed, so it did not go in yet. Their changes are in your directory now.";
    if !everything {
        return format!(
            "{BEGIN} The check's output may be about files outside this work, so ask for it: ntv say \"...\""
        );
    }
    let command: String = check.command.chars().take(200).collect();
    let mut text = format!("{BEGIN}\nThe check: {command} ({})", check.ending);
    if !check.since.is_empty() {
        text.push_str("\nCame in since this work began:");
        for s in &check.since {
            let intent: String = s.intent.chars().take(60).collect();
            text.push_str(&format!("\n  {intent}"));
        }
    }
    if !check.output.is_empty() {
        let output = tail(&check.output, NOTE_OUTPUT);
        text.push_str(&format!("\nIt said last:\n{output}"));
    }
    text.push_str(
        "\nFix it here without undoing what they did, and save. To talk to them: ntv say \"...\"",
    );
    text.replace('\0', "")
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn the_end_of_the_output_begins_with_a_whole_line() {
        assert_eq!(tail("one\ntwo\n", 100), "one\ntwo\n");
        assert_eq!(tail("one\ntwo\nthree", 8), "three");
        assert_eq!(tail("ééé\nü", 5), "ü");
        assert_eq!(tail("abcdef", 3), "def");
    }
}
