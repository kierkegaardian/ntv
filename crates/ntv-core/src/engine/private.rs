//! `ntv private`: files that stay on this computer, such as `.env`. They are
//! never saved, so they are never sent and no agent gets them; everybody who
//! has the project is told which ones they need. Files that look private are
//! treated so by themselves.
use super::*;
use crate::policy::covered;
use crate::same_file::FileId;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrivatePath {
    pub path: String,
    /// There is something at it on this computer.
    pub here: bool,
    /// Who keeps it private too, if that was somebody else first.
    pub by: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PrivateFiles {
    pub paths: Vec<PrivatePath>,
    /// Files that look private and are saved with the project.
    pub saved: Vec<String>,
}

/// Rules for what a scan of `root` leaves out: ignored and private paths, and
/// what looks private or is one of the files `known`, and is not in `saved`.
pub(super) fn left_out(
    root: &Path,
    policy: &Policy,
    known: &BTreeSet<FileId>,
    saved: impl Fn() -> Result<Manifest>,
) -> Result<Vec<String>> {
    let mut rules = policy.left_out();
    rules.extend(looking_private(root, policy, known, saved)?);
    Ok(rules)
}

/// Files and folders below `root` that are private though no rule says so.
fn looking_private(
    root: &Path,
    policy: &Policy,
    known: &BTreeSet<FileId>,
    saved: impl Fn() -> Result<Manifest>,
) -> Result<Vec<String>> {
    // Hardly ever needed.
    let mut manifest = None;
    crate::secrets::found(root, policy, known, &mut |path| {
        let saved = match &mut manifest {
            Some(saved) => saved,
            none => none.insert(saved()?),
        };
        let mut paths = saved.entries.iter().map(|e| &e.path);
        Ok(paths.any(|p| crate::path::rule_covers(path, p)))
    })
}

/// The files at `rules` below `root`, those in folders too. Links are named,
/// not followed.
fn files_at(root: &Path, rules: &[String]) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for rule in rules {
        for entry in WalkDir::new(root.join(rule)).follow_links(false) {
            let entry = match entry {
                Err(e) if e.depth() == 0 => break,
                other => other.map_err(|e| Error::Message(e.to_string()))?,
            };
            let path = crate::path::below(root, entry.path()).and_then(|p| p.to_str());
            if let Some(path) = path
                && !entry.file_type().is_dir()
            {
                files.push(path.to_owned());
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// The private files of a project whose owner works in `root`, whatever they
/// are called now.
pub(super) fn known(project: Uuid, root: &Path, policy: &Policy) -> Result<BTreeSet<FileId>> {
    let seen = crate::same_file::seen(project)?.files.into_iter();
    let seen = seen.filter(|(path, _)| !covered(&policy.not_private, path));
    let now = policy.private.iter().filter_map(|path| {
        let about = fs::symlink_metadata(root.join(path)).ok()?;
        FileId::of(&about)
    });
    Ok(seen.map(|(_, id)| id).chain(now).collect())
}

/// Remembers which files are at `rules`, so that they are known by any name.
pub(super) fn remember(project: Uuid, root: &Path, rules: &[String]) -> Result<()> {
    let known = |path: String| {
        let about = fs::symlink_metadata(root.join(&path)).ok()?;
        Some((path, FileId::of(&about)?))
    };
    let files = files_at(root, rules)?;
    crate::same_file::remember(project, files.into_iter().filter_map(known).collect())
}

/// Sorted, once each.
fn add(list: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    list.extend(more);
    list.sort();
    list.dedup();
}

impl Policy {
    /// Keeps `paths` private from now on.
    pub(super) fn keep_private(&mut self, paths: impl IntoIterator<Item = String>) {
        add(&mut self.private, paths);
    }
}

impl Context {
    /// Rules for what is left out here, whatever command looks.
    pub(super) fn leaves_out(&self) -> Result<Vec<String>> {
        let policy = self.view_policy()?;
        left_out(&self.root, &policy, &self.known_private()?, || {
            self.current_projected_manifest()
        })
    }

    /// This computer's private files, whatever they are called now. Nothing
    /// for an agent: what the owner keeps private it does not learn.
    pub(super) fn known_private(&self) -> Result<BTreeSet<FileId>> {
        if self.view.kind == ViewKind::Work {
            return Ok(BTreeSet::new());
        }
        known(self.project.id, &self.root, &self.store.policy()?)
    }

    /// Before a save, so that a private file that gets another name after it
    /// is still known.
    pub(super) fn remember_private(&self, new: &[String]) -> Result<()> {
        let rules = [&self.store.policy()?.private, new].concat();
        match rules.is_empty() {
            true => Ok(()),
            false => remember(self.project.id, &self.root, &rules),
        }
    }

    /// Files here that look private and are not saved, for the message after
    /// a save. An agent is told about files it made, by their names alone;
    /// what the owner keeps private it does not learn.
    pub(super) fn newly_private(&self) -> Result<Vec<String>> {
        let mut policy = self.view_policy()?;
        if self.view.kind == ViewKind::Work {
            policy.private.clear();
        }
        looking_private(&self.root, &policy, &self.known_private()?, || {
            self.current_projected_manifest()
        })
    }

    /// Whether a file is private, for a command that would put its content
    /// into history. `inside` is its path in this directory, if it is there.
    pub(super) fn is_private(
        &self,
        absolute: &Path,
        inside: Option<&str>,
        content: &[u8],
    ) -> Result<bool> {
        let policy = self.view_policy()?;
        if inside.is_some_and(|path| covered(&policy.not_private, path)) {
            return Ok(false);
        }
        let path = inside.map_or_else(|| absolute.to_string_lossy(), Into::into);
        if crate::secrets::private_path(&path, || Some(content)) {
            return Ok(true);
        }
        // An agent has been refused by what it may read.
        Ok(self.is_owner()
            && (inside.is_some_and(|path| covered(&policy.private, path)) || {
                let id = FileId::of(&fs::symlink_metadata(absolute)?);
                match id {
                    Some(id) => self.known_private()?.contains(&id),
                    None => false,
                }
            }))
    }

    pub fn private_files(&self) -> Result<PrivateFiles> {
        self.require_owner()?;
        let _lock = self.read_guard()?;
        let policy = self.store.policy()?;
        let tip = self.store.snapshot_manifest(self.store.state()?.head)?;
        let team = crate::sync::peek_team(self.project.id)?;
        let team = team.map_or(Vec::new(), |t| t.private);
        let mut paths = policy.private.clone();
        add(&mut paths, self.newly_private()?);
        let paths = paths.into_iter().map(|path| PrivatePath {
            here: fs::symlink_metadata(self.root.join(&path)).is_ok(),
            by: team
                .iter()
                .find(|t| t.path == path && t.by != self.project.owner)
                .map(|t| t.by.clone()),
            path,
        });
        let saved = tip.entries.iter().filter(|e| {
            !covered(&policy.not_private, &e.path)
                && crate::secrets::private_path(&e.path, || {
                    Some(self.store.verified_reader(&e.blob).ok()?.0)
                })
        });
        Ok(PrivateFiles {
            paths: paths.collect(),
            saved: saved.map(|e| e.path.clone()).collect(),
        })
    }

    /// What everybody who has the project keeps private, apart from what this
    /// computer's owner wants saved.
    pub(super) fn team_private(&self, policy: &Policy) -> Result<Vec<String>> {
        let team = crate::sync::peek_team(self.project.id)?;
        let paths = team.into_iter().flat_map(|t| t.private).map(|p| p.path);
        Ok(paths.filter(|p| !covered(&policy.not_private, p)).collect())
    }

    /// The private files that are here, those in private folders too.
    pub(super) fn files_kept_private(&self) -> Result<Vec<String>> {
        let mut rules = self.store.policy()?.private;
        add(&mut rules, self.newly_private()?);
        files_at(&self.root, &rules)
    }

    /// Private files that somebody else has and this computer does not.
    pub(super) fn missing_private(&self) -> Result<Vec<String>> {
        let policy = self.store.policy()?;
        let missing = |p: &String| fs::symlink_metadata(self.root.join(p)).is_err();
        Ok(policy.private.into_iter().filter(missing).collect())
    }

    /// Keeps a file or folder on this computer from now on. If it was saved,
    /// one more save is without it, and the number of its files is returned:
    /// earlier saves still have them.
    pub fn make_private(&mut self, path: &Path) -> Result<usize> {
        let path = self.rule_to_change(path)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut policy = self.store.policy()?;
        let tip = self.store.snapshot_manifest(self.store.state()?.head)?;
        if fs::symlink_metadata(self.root.join(&path)).is_err()
            && !super::sync_ignores::hides(&path, &tip)
            && !policy.private.contains(&path)
        {
            return Err(Error::Message(format!(
                "there is no {path} here, so there is nothing to keep private"
            )));
        }
        policy
            .not_private
            .retain(|p| !crate::path::rule_covers(&path, p));
        policy.keep_private([path.clone()]);
        self.remember_private(std::slice::from_ref(&path))?;
        self.leave_out(&path, policy, ("private", "keep it on this computer"))
    }

    /// Lets a private file or folder be saved with the project.
    pub fn make_shared(&mut self, path: &Path) -> Result<()> {
        let path = self.rule_to_change(path)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut policy = self.store.policy()?;
        let within = |rule: &String| crate::path::rule_covers(&path, rule);
        // It may be in an agent's directory only, or not be there yet.
        let known = policy.private.iter().any(within) || crate::secrets::by_name(&path);
        if !known && !self.newly_private()?.iter().any(within) {
            let around = policy
                .private
                .iter()
                .find(|rule| crate::path::rule_covers(rule, &path));
            return Err(Error::Message(match around {
                Some(rule) => format!(
                    "{path} is private because {rule} is. Nothing was changed; for all of it: ntv private {rule} --remove"
                ),
                None => format!("{path} is not private. Nothing was changed"),
            }));
        }
        policy.private.retain(|rule| !within(rule));
        add(&mut policy.not_private, [path.clone()]);
        self.leave_out(&path, policy, ("shared", "save it with the project"))
            .map(|_| ())
    }

    fn rule_to_change(&self, path: &Path) -> Result<String> {
        self.require_owner()?;
        self.require_writable()?;
        normalize_relative(path, false)
    }

    /// Makes `policy` the policy. Files it does not let the project have any
    /// more are left out of it by one more save, and stay on the disk.
    /// Returns how many those are.
    pub(super) fn leave_out(
        &mut self,
        path: &str,
        policy: Policy,
        (action, intent): (&str, &str),
    ) -> Result<usize> {
        let state = self.store.state()?;
        let mut updates = vec![Store::mutable_update(
            "policies/current.json".into(),
            &policy,
        )?];
        let before = self.store.snapshot_manifest(state.head)?;
        let after = policy.without_dropped(before.clone());
        let gone = changed_paths(&before, &after);
        if gone.is_empty() {
            let (resulting_state, required_files) = self.install_metadata_operation(
                &state,
                &self.project.owner,
                action,
                intent,
                vec![path.to_owned()],
            )?;
            self.store.apply_transaction(JournalPayload {
                format: FORMAT_VERSION,
                base_transaction_version: state.transaction_version,
                resulting_state,
                required_files,
                updates,
                materialization: None,
                locator_updates: Vec::new(),
                publication: None,
            })?;
            return Ok(0);
        }
        let mut view = self.store.view(self.view.id)?;
        if state.head_version != self.view.version || view.version != self.view.version {
            return Err(Error::StaleView);
        }
        *self.store.request_data.borrow_mut() =
            Some(serde_json::json!({"stopped_saving": gone.len()}));
        let count = gone.len();
        let (_, resulting_state, more, required_files) = self.prepare_snapshot_transaction(
            &state,
            SnapshotRequest {
                recovery_record: None,
                parent: state.head,
                actor: &self.project.owner,
                intent: &format!("stop saving {path}"),
                action: "save",
                paths: gone,
                scan: ScanResult {
                    manifest: after,
                    blobs: BTreeMap::new(),
                },
                advance_head: true,
            },
        )?;
        view.version = resulting_state.head_version;
        updates.extend(more);
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files,
            updates,
            materialization: None,
            locator_updates: vec![self.locator_update(&view)],
            publication: None,
        })?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(count)
    }
}
