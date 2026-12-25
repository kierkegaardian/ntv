//! Bringing checked saves into this project: records, content and files in
//! one recoverable transaction.
use super::sync_combine::Combined;
use super::sync_incoming::Incoming;
use super::*;
use crate::sync::{SyncFiles, Unfinished};

/// Format 4 replaces a file as 0600 or 0700 and has no way to say so in its
/// history. Refuses when that would change who can use a file here.
fn keeps_permissions(here: &Manifest, newest: &Manifest, coming: &[String]) -> Result<()> {
    let next: BTreeMap<_, _> = newest.entries.iter().map(|e| (&e.path, e)).collect();
    let mut lost = here.entries.iter().filter(|e| {
        let own = |mode| crate::modes::tracked(mode) != crate::modes::private_mode(e);
        coming.contains(&e.path)
            && e.mode.is_some_and(own)
            && next
                .get(&e.path)
                .is_some_and(|n| !crate::modes::same_image(e, n))
    });
    let Some(first) = lost.next() else {
        return Ok(());
    };
    Err(Error::Message(format!(
        "the new saves change {} file(s) here whose permissions this project's older history format would lose, such as {}. Nothing was changed; run ntv admin upgrade here, then the same command again",
        1 + lost.count(),
        first.path
    )))
}

impl Context {
    /// Records the incoming saves and moves this folder to the newest, in
    /// one recoverable step. Unsaved changes stay; one in the way of an
    /// incoming change stops everything. `about` is what the sync has done
    /// so far; it is noted before anything changes and returned completed.
    pub(super) fn receive(
        &mut self,
        incoming: &Incoming<'_>,
        combined: Option<Combined>,
        ignores: Vec<String>,
        mut about: Unfinished,
        files: &SyncFiles,
    ) -> Result<SyncReport> {
        let state = self.store.state()?;
        let mut policy = self.store.policy()?;
        let old = self.store.snapshot_manifest(state.head)?;
        let last = incoming.manifests.last().ok_or(Error::Unavailable)?;
        let newest = combined.as_ref().map_or(last, |c| &c.manifest);
        let mut head = incoming.saves.last().ok_or(Error::Unavailable)?.id;
        let mut private = [policy.private.clone(), self.team_private(&policy)?].concat();
        private.retain(|rule| !super::sync_ignores::hides(rule, newest));
        private.sort();
        private.dedup();
        let left_out = [ignores.as_slice(), &private].concat();
        let already = policy.left_out();
        // A path left out before or after may hold files nobody saved: it is
        // looked at unless both leave it out. One that only looks private is
        // looked at when somebody saved a file there.
        let both: Vec<String> = self
            .leaves_out()?
            .into_iter()
            .filter(|p| match already.contains(p) {
                true => left_out.contains(p),
                false => !super::sync_ignores::hides(p, newest),
            })
            .collect();
        let scan = crate::scan::scan_tree_readonly(&self.root, &both)?;
        let mut coming = changed_paths(&old, newest);
        if !crate::model::records_modes(self.project.format) {
            keeps_permissions(&scan.manifest, newest, &coming)?;
        }
        let scan = crate::scan::for_format(scan, self.project.format);
        let unsaved = changed_paths(&old, &scan.manifest);
        let by_path = |m: &Manifest| -> BTreeMap<String, ManifestEntry> {
            let entries = m.entries.iter();
            entries.map(|e| (e.path.clone(), e.clone())).collect()
        };
        let (known, now, next) = (by_path(&old), by_path(&scan.manifest), by_path(newest));
        let hidden = crate::policy::covered;
        // Saved until now and left out from now on: what is here stays.
        coming.retain(|p| next.contains_key(p) || hidden(&already, p) || !hidden(&left_out, p));
        // Format 4 recorded no permissions, so between it and format 5
        // nobody can tell whether those here were chosen: a file keeps them.
        // One that still has what format 4 gave it (0600 or 0700) takes the
        // recorded ones.
        let mut own: BTreeMap<&str, u32> = BTreeMap::new();
        for e in &newest.entries {
            let (Some(k), Some(n)) = (known.get(&e.path), now.get(&e.path)) else {
                continue;
            };
            let Some(mode) = n.mode else {
                continue;
            };
            if (k.mode.is_some() && e.mode.is_some()) || unsaved.contains(&e.path) {
                continue;
            }
            let runs = e.executable.unwrap_or(false);
            if e.mode.is_none() || crate::modes::tracked(mode) != crate::modes::private_mode(n) {
                let kept = if n.executable.unwrap_or(false) == runs {
                    mode
                } else {
                    crate::modes::with_flag(mode, runs)
                };
                own.insert(&e.path, kept);
            } else if !crate::modes::same_mode(n.mode, e.mode) && !coming.contains(&e.path) {
                coming.push(e.path.clone());
            }
        }
        // A file deleted here comes back; one already the same stays.
        let differs = |p: &String| match (now.get(p), next.get(p)) {
            (None, _) => false,
            (Some(now), Some(next)) => !crate::modes::same_image(now, next),
            (Some(_), None) => true,
        };
        let in_the_way: Vec<String> = unsaved
            .iter()
            .filter(|p| differs(p))
            .filter(|p| {
                coming
                    .iter()
                    .any(|c| crate::path::rule_covers(c, p) || crate::path::rule_covers(p, c))
            })
            .cloned()
            .collect();
        if !in_the_way.is_empty() {
            return Err(Error::SyncUnsaved(in_the_way));
        }
        let mut desired = super::navigation_apply::replace(&scan.manifest, newest, Some(&coming));
        for e in &mut desired.entries {
            if let Some(mode) = own.get(e.path.as_str())
                && e.mode.map(crate::modes::tracked) != Some(crate::modes::tracked(*mode))
            {
                e.mode = Some(*mode);
            }
        }
        // Edits under a rule that came along would silently never be saved.
        let mut kept = changed_paths(newest, &desired);
        kept.retain(|p| !hidden(&already, p) || !hidden(&left_out, p));
        let (now_private, kept): (Vec<String>, Vec<String>) =
            kept.into_iter().partition(|p| hidden(&private, p));
        let (now_ignored, kept): (Vec<String>, Vec<String>) =
            kept.into_iter().partition(|p| hidden(&ignores, p));
        about.report.now_private.extend(now_private);
        about.report.now_ignored.extend(now_ignored);
        about.report.unsaved_kept = kept.len();
        let plan = crate::model::Materialization {
            namespace_protocol: Some(1),
            id: Uuid::new_v4(),
            root: self.root.clone(),
            expected: scan.manifest,
            desired,
            ignores: both,
            locator: self.locator.clone(),
        };
        crate::path::validate_live_manifest(&plan.desired)?;
        crate::materialization::precheck(&plan)?;

        // What each save changed is told against the one it was made from,
        // which is not the last one here when that was set aside.
        let parent = incoming.saves.first().and_then(|s| s.parent);
        let parent = parent.ok_or(Error::Unavailable)?;
        let parent = self.store.snapshot_manifest(parent)?;
        let (mut records, told) =
            incoming.records(&self.store, state.next_operation, Some(&parent))?;
        let mut made = told.len() as u64;
        let mut required_files = Vec::new();
        if let Some(combined) = &combined {
            let (id, own, save, path) =
                self.combined_records(combined, state.next_operation + made, head, last, &state)?;
            records.extend(own);
            about.report.combined.push(save);
            about.report.merged.extend(combined.merged.iter().cloned());
            required_files.push(path);
            head = id;
            made += 1;
        }
        let last_record = records.last().ok_or(Error::Unavailable)?;
        let last_record = blake3::hash(&last_record.1).to_hex().to_string();
        // The journal writes these records itself: one left at a number by an
        // interrupted save is kept aside.
        for sequence in state.next_operation..state.next_operation + made {
            self.store.set_aside_operation(sequence)?;
        }
        required_files.extend(incoming.install(&self.store)?);
        crate::fault::point("sync_content_installed")?;
        let mut resulting_state = state.clone();
        resulting_state.transaction_version += made;
        resulting_state.next_operation += made;
        resulting_state.head_version += 1;
        resulting_state.head = head;
        let mut view = self.store.view(self.view.id)?;
        view.version = resulting_state.head_version;
        let mut updates: Vec<MutableUpdate> = records
            .into_iter()
            .map(|(relative_path, bytes)| MutableUpdate {
                relative_path,
                bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            })
            .collect();
        if policy.ignores != ignores || policy.private != private {
            let new = ignores.iter().filter(|rule| !policy.ignores.contains(rule));
            let ends = |rule: &&String| super::sync_ignores::hides(rule, &old);
            let ended: Vec<_> = new.filter(ends).cloned().collect();
            policy.stopped.extend(ended);
            policy.set_ignores(ignores);
            policy.private = private;
            updates.push(Store::mutable_update(
                "policies/current.json".into(),
                &policy,
            )?);
        }
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        about.number = resulting_state.next_operation - 1;
        about.record = last_record;
        about.report.received.extend(told);
        files.note_unfinished(&about)?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files,
            updates,
            materialization: Some(plan),
            locator_updates: vec![self.locator_update(&view)],
            publication: None,
        })?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(about.report)
    }
}
