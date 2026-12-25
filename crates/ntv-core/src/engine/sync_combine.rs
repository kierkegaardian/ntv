//! Both computers have new saves: one more save that has the changes of
//! both. It follows the saves there, so the line in the folder only grows.
//! The saves made here stay in this computer's history, off the line.
use super::merge::TEXT_LIMIT;
use super::sync_incoming::{Incoming, Record};
use super::*;
use crate::sync::Settings;

pub(super) struct Combined {
    pub manifest: Manifest,
    /// Files whose text was merged from both.
    pub merged: Vec<String>,
    /// The last save made here, whose changes are in it.
    ours: Uuid,
    intent: String,
}

/// Rules that end the saving of files, here or there: a file they cover that
/// one side no longer has is not brought back by what the other did to it.
pub(super) struct Ended {
    /// Private for everybody: also a file that one side saved meanwhile.
    team: Vec<String>,
    rules: Vec<String>,
}

impl Ended {
    /// `ignored`: rules that came with the saves there.
    pub fn new(context: &Context, ignored: impl Iterator<Item = String>) -> Result<Self> {
        let policy = context.store.policy()?;
        let team = context.team_private(&policy)?;
        let mut rules: Vec<_> = ignored.collect();
        rules.extend(policy.private.iter().chain(&policy.stopped).cloned());
        Ok(Self { team, rules })
    }

    fn apply(&self, base: &mut Manifest, ours: &mut Manifest, theirs: &mut Manifest) {
        let paths = |m: &Manifest| -> BTreeSet<String> {
            m.entries.iter().map(|e| e.path.clone()).collect()
        };
        let (was, here, there) = (paths(base), paths(ours), paths(theirs));
        let over = |path: &str| {
            !(here.contains(path) && there.contains(path))
                && (crate::policy::covered(&self.team, path)
                    || was.contains(path) && crate::policy::covered(&self.rules, path))
        };
        for files in [base, ours, theirs] {
            files.entries.retain(|e| !over(&e.path));
        }
    }
}

/// Ends the description of a combined save.
const COMBINED: &str = " (combined)";
/// Descriptions named in the combined save's own.
const NAMED: usize = 5;

/// Names the saves made here: on other computers this is all that is said
/// about them.
fn describe(saves: &[SyncedSave]) -> String {
    let named = saves.iter().rev().take(NAMED);
    let mut words: Vec<&str> = named
        .map(|s| s.intent.strip_suffix(COMBINED).unwrap_or(&s.intent))
        .collect();
    words.reverse();
    let more = match saves.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!("{n} earlier; "),
    };
    format!("{more}{}{COMBINED}", words.join("; "))
}

/// Who last changed `path` in `saves`, oldest first, and what for.
fn last_change(path: &str, base: &Manifest, saves: &[(&str, &str, &Manifest)]) -> String {
    let of = |m: &Manifest| m.entries.iter().find(|e| e.path == path).cloned();
    let mut before = of(base);
    let mut last = saves.last().map(|(by, intent, _)| (*by, *intent));
    for (by, intent, files) in saves {
        let now = of(files);
        if now != before {
            last = Some((by, intent));
        }
        before = now;
    }
    last.map_or(String::new(), |(by, intent)| {
        super::both_versions::label(by, intent)
    })
}

/// What happened to a file, as a person would say it.
fn what(c: &Conflict) -> &'static str {
    match (
        c.base_entries.is_empty(),
        c.project_entries.is_empty(),
        c.work_entries.is_empty(),
    ) {
        _ if c.reason == "namespace" => "a file on one computer, a folder on the other",
        (_, true, false) => "deleted here, changed there",
        (_, false, true) => "changed here, deleted there",
        (true, ..) => "added on both",
        _ if c.reason == "binary_or_text_limit" => "changed on both, and not text",
        _ if c.reason != "content" => "permissions changed on both",
        _ => "changed on both",
    }
}

impl Context {
    /// The files both sides end up with. Refuses, changing nothing, when a
    /// file needs a decision that `options` does not give.
    pub(super) fn combine_incoming(
        &self,
        incoming: &Incoming<'_>,
        (base, line): (&Snapshot, &[Snapshot]),
        ended: &Ended,
        options: &SyncOptions,
        settings: &Settings,
    ) -> Result<Combined> {
        let ours = self.store.state()?.head;
        let mut project = self.store.snapshot_manifest(ours)?;
        let mut theirs = incoming
            .manifests
            .last()
            .cloned()
            .ok_or(Error::Unavailable)?;
        let mut base = self.store.manifest(&base.manifest)?;
        ended.apply(&mut base, &mut project, &mut theirs);
        let theirs = &theirs;
        let here: BTreeSet<String> = changed_paths(&base, &project).into_iter().collect();
        let both: BTreeSet<String> = changed_paths(&base, theirs)
            .into_iter()
            .filter(|p| here.contains(p))
            .collect();
        // Text is merged from the store: what is needed for that goes there
        // first. Nothing names it until the save is made.
        let texts = theirs.entries.iter();
        let texts = texts.filter(|e| e.size <= TEXT_LIMIT && both.contains(&e.path));
        incoming.install_objects(&self.store, texts.map(|e| e.blob.as_str()))?;
        let merge = |decided: Option<&[Conflict]>| {
            merge_manifests(&self.store, &base, &project, theirs, decided, "", "")
        };
        let (mut manifest, mut conflicts) = merge(None)?;
        let covers = |rules: &[String], path: &str| {
            let covers = |r: &String| crate::path::rule_covers(r, path);
            rules.iter().any(covers)
        };
        for rule in options.mine.iter().chain(&options.theirs) {
            if !conflicts
                .iter()
                .any(|c| crate::path::rule_covers(rule, &c.path))
            {
                return Err(Error::Message(format!(
                    "{rule} needs no decision: it is not among the files both computers changed in the same place. Nothing was changed"
                )));
            }
        }
        for c in &mut conflicts {
            c.resolution = match (
                covers(&options.mine, &c.path),
                covers(&options.theirs, &c.path),
            ) {
                (true, true) => {
                    return Err(Error::Message(format!(
                        "choose one version of {}, not both. Nothing was changed",
                        c.path
                    )));
                }
                (true, false) => Some(ConflictResolution::Project),
                (false, true) => Some(ConflictResolution::Work),
                (false, false) => None,
            };
        }
        let mut both_versions = Vec::new();
        let mut undecided = Vec::new();
        let files = line.iter().map(|s| self.store.manifest(&s.manifest));
        let files = files.collect::<Result<Vec<_>>>()?;
        let ours_in: Vec<_> = line
            .iter()
            .zip(&files)
            .map(|(s, files)| (s.actor.as_str(), s.intent.as_str(), files))
            .collect();
        let theirs_in: Vec<_> = incoming
            .saves
            .iter()
            .zip(&incoming.manifests)
            .map(|(s, files)| (s.actor.as_str(), s.intent.as_str(), files))
            .collect();
        for c in conflicts.iter_mut().filter(|c| c.resolution.is_none()) {
            let ours = last_change(&c.path, &base, &ours_in);
            let theirs = last_change(&c.path, &base, &theirs_in);
            match self.both_versions(c, &ours, &theirs)? {
                Some(entry) => {
                    c.resolution = Some(ConflictResolution::Content {
                        blob: entry.blob.clone(),
                        size: entry.size,
                        executable: entry.executable.unwrap_or(false),
                    });
                    both_versions.push(entry);
                }
                None => undecided.push(SyncOverlap {
                    path: c.path.clone(),
                    what: what(c).into(),
                }),
            }
        }
        let mine = self.told(line)?;
        if !undecided.is_empty() {
            let theirs = incoming.saves.iter().map(|s| s.intent.clone()).collect();
            let place = settings.place.label();
            return Err(Error::SyncBoth(place, mine, theirs, undecided));
        }
        if !conflicts.is_empty() {
            let left;
            (manifest, left) = merge(Some(&conflicts))?;
            if !left.is_empty() {
                return Err(Error::Message(
                    "these choices do not fit together: a file on one computer is a folder on the other. Choose the same side for both. Nothing was changed"
                        .into(),
                ));
            }
        }
        for entry in &both_versions {
            for e in manifest.entries.iter_mut().filter(|e| e.path == entry.path) {
                e.mode = entry.mode;
            }
        }
        let blob = |m: &Manifest, path: &str| {
            let entry = m.entries.iter().find(|e| e.path == path);
            entry.map(|e| e.blob.clone())
        };
        let merged = both.into_iter().filter(|p| {
            let result = blob(&manifest, p);
            result != blob(&project, p)
                && result != blob(theirs, p)
                && !both_versions.iter().any(|e| e.path == *p)
        });
        let merged = merged.collect();
        Ok(Combined {
            merged,
            manifest,
            ours,
            intent: describe(&mine),
        })
    }

    /// The history records of the combined save, what to tell about it, and
    /// its file list. `after` is the newest save there, with `before`.
    pub(super) fn combined_records(
        &self,
        combined: &Combined,
        sequence: u64,
        after: Uuid,
        before: &Manifest,
        state: &State,
    ) -> Result<(Uuid, Vec<Record>, SyncedSave, String)> {
        debug_assert_eq!(state.head, combined.ours);
        let (manifest, list) = self.store.install_manifest(&combined.manifest)?;
        let snapshot = Snapshot {
            navigation: None,
            recovery_record: None,
            format: FORMAT_VERSION,
            id: Uuid::new_v4(),
            sequence,
            manifest,
            parent: Some(after),
            actor: self.view.principal.clone(),
            intent: combined.intent.clone(),
            created_at: Store::now(),
        };
        let operation = Operation {
            combined: Some(combined.ours),
            message: None,
            navigation: None,
            evidence: None,
            attribution: None,
            format: FORMAT_VERSION,
            sequence,
            actor: snapshot.actor.clone(),
            action: "combine".into(),
            intent: snapshot.intent.clone(),
            time: snapshot.created_at.clone(),
            affected_paths: changed_paths(before, &combined.manifest),
            base_state: Some(after),
            resulting_state: Some(snapshot.id),
        };
        let told = SyncedSave {
            number: sequence,
            time: snapshot.created_at.clone(),
            intent: snapshot.intent.clone(),
            by: snapshot.actor.clone(),
            changed: operation.affected_paths.len(),
        };
        let records = vec![
            (
                format!("snapshots/{}.json", snapshot.id),
                serde_json::to_vec_pretty(&snapshot)?,
            ),
            (
                format!("operations/{sequence:020}.json"),
                serde_json::to_vec_pretty(&operation)?,
            ),
        ];
        Ok((snapshot.id, records, told, list))
    }
}
