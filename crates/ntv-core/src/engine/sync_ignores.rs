//! The ignore list `ntv sync` leaves on this computer. The merge itself is
//! `crate::sync::merge_ignores`.
use super::*;
use crate::sync::{Position, SyncFiles, SyncPlace, Unfinished};

/// Whether `rule` covers a file of `list`.
pub(super) fn hides(rule: &str, list: &Manifest) -> bool {
    let mut entries = list.entries.iter();
    entries.any(|e| crate::path::rule_covers(rule, &e.path))
}

impl Context {
    /// Whether open agent work has files under `rule` that `tip` lacks.
    pub(super) fn added_in_work(&self, rule: &str, tip: &Manifest) -> Result<bool> {
        for path in self.store.json_files(&self.store.root.join("sessions"))? {
            let session: Session = self.store.read_json(path)?;
            if matches!(
                session.status,
                SessionStatus::Closed | SessionStatus::Combined
            ) {
                continue;
            }
            let mut work = self.store.snapshot_manifest(session.current_snapshot)?;
            work.entries
                .retain(|e| crate::path::rule_covers(rule, &e.path));
            if (work.entries.iter()).any(|e| !tip.entries.iter().any(|t| t.path == e.path)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `merged` without rules that would hide files somebody wants saved: in
    /// `tip`, the project's last save from now on; or, for added rules, in
    /// open agent work, made there after `before`, the last save here.
    pub(super) fn usable_ignores(
        &self,
        ours: &[String],
        mut merged: Vec<String>,
        (before, tip): (&Manifest, &Manifest),
    ) -> Result<Vec<String>> {
        merged.retain(|rule| !hides(rule, tip));
        let mut usable = Vec::new();
        for rule in merged {
            if ours.contains(&rule) || !self.added_in_work(&rule, before)? {
                usable.push(rule);
            }
        }
        Ok(usable)
    }

    /// Changes the list from `ours` to `ignores`, noting first what that
    /// changes and that `place` was read up to `position`.
    pub(super) fn sync_ignores(
        &self,
        files: &SyncFiles,
        (place, position): (&SyncPlace, &Position),
        ours: &[String],
        ignores: &[String],
        report: &mut SyncReport,
    ) -> Result<()> {
        if ignores == ours {
            return Ok(());
        }
        let state = self.store.state()?;
        let mut after = report.clone();
        after.ignores_changed = true;
        // Edits under an added rule would silently never be saved.
        if ignores.iter().any(|p| !ours.contains(p)) {
            let scan = crate::scan::scan_tree_readonly(&self.root, &self.leaves_out()?)?;
            let scan = crate::scan::for_format(scan, self.project.format);
            let saved = self.store.snapshot_manifest(state.head)?;
            let mut edits = changed_paths(&saved, &scan.manifest);
            edits.retain(|p| ignores.iter().any(|r| crate::path::rule_covers(r, p)));
            after.now_ignored.extend(edits);
        }
        let mut policy = self.store.policy()?;
        let changed = policy
            .ignores
            .iter()
            .filter(|p| !ignores.contains(p))
            .chain(ignores.iter().filter(|p| !policy.ignores.contains(p)))
            .cloned()
            .collect();
        policy.set_ignores(ignores.to_vec());
        let (resulting_state, required_files) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            "ignore",
            "ignored paths from another computer",
            changed,
        )?;
        let record = fs::read(self.operation_file(state.next_operation))?;
        files.note_unfinished(&Unfinished {
            place: place.clone(),
            position: position.clone(),
            number: state.next_operation,
            record: blake3::hash(&record).to_hex().to_string(),
            report: after.clone(),
        })?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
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
        *report = after;
        Ok(())
    }
}
