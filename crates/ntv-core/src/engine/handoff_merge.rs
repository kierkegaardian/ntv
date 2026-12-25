use super::*;
use crate::handoff::HandoffRecord;

impl Context {
    pub(super) fn merge_handoff(&self, h: &mut HandoffRecord) -> Result<()> {
        let task = self.store.session(&h.work_name)?;
        let a = task.authorization.as_ref().ok_or(Error::UpgradeRequired)?;
        if a.pending_handoff != Some(h.id)
            || a.active_session.is_some()
            || task.current_snapshot != h.source_snapshot
            || matches!(task.status, SessionStatus::Closed | SessionStatus::Combined)
        {
            return Err(Error::StaleWork);
        }
        let state = self.store.state()?;
        let policy = self.store.task_policy(&task, None)?;
        let base = self.store.snapshot_manifest(h.source_base)?;
        let proposed = self.store.snapshot_manifest(h.source_snapshot)?;
        let permitted = permitted_delta(
            &base,
            &proposed,
            &policy,
            &self.project.owner,
            &task.principal,
        )?;
        let current = self.store.snapshot_manifest(state.head)?;
        let (saved, saved_conflicts) =
            merge_preserving_choices(&self.store, &base, &current, &permitted, &h.saved_conflicts)?;
        h.saved_conflicts = saved_conflicts;
        h.project_snapshot = Some(state.head);
        h.task_revision = a.revision;
        h.target.scope = h.target.scope.intersection(&a.scope);
        h.target.task_revision = a.revision;
        h.target.policy_revision = *policy.revisions.get(&task.principal).unwrap_or(&0);
        h.saved_manifest = Some(self.store.install_manifest(&saved)?.0);
        if h.saved_conflicts.iter().any(|c| c.resolution.is_none()) {
            h.desired_manifest = None;
            return Ok(());
        }
        let effective = self.store.task_policy(&task, Some(&h.target.scope))?;
        let before = self.store.manifest(&h.source_delivered)?;
        let captured = self.store.manifest(
            h.capture_manifest
                .as_deref()
                .ok_or(Error::RecoveryPending)?,
        )?;
        let carried = permitted_delta(
            &before,
            &captured,
            &effective,
            &self.project.owner,
            &task.principal,
        )?;
        let projected = |m: &Manifest| {
            let files = delivered_project(m, &effective, &self.project.owner, &task.principal);
            effective.without_dropped(files)
        };
        let saved_projection = projected(&saved);
        let (desired, conflicts) = merge_preserving_choices(
            &self.store,
            &projected(&before),
            &saved_projection,
            &projected(&carried),
            &h.unsaved_conflicts,
        )?;
        h.unsaved_conflicts = conflicts;
        h.target.delivered_manifest = self.store.install_manifest(&saved_projection)?.0;
        h.desired_manifest = Some(self.store.install_manifest(&desired)?.0);
        Ok(())
    }
}

fn permitted_delta(
    base: &Manifest,
    changed: &Manifest,
    policy: &Policy,
    owner: &str,
    principal: &str,
) -> Result<Manifest> {
    let mut result = entry_map(base);
    let values = entry_map(changed);
    for path in changed_paths(base, changed) {
        if allowed(policy, owner, principal, &path, Access::Read)
            && allowed(policy, owner, principal, &path, Access::Write)
        {
            match values.get(&path) {
                Some(value) => {
                    result.insert(path, value.clone());
                }
                None => {
                    result.remove(&path);
                }
            }
        }
    }
    let manifest = Manifest {
        format: crate::model::MANIFEST_FORMAT_VERSION,
        entries: result
            .into_iter()
            .map(|(path, (blob, size, executable, mode))| ManifestEntry {
                path,
                blob,
                size,
                executable,
                mode,
            })
            .collect(),
    };
    crate::path::validate_manifest(&manifest)?;
    Ok(manifest)
}

fn merge_preserving_choices(
    store: &Store,
    base: &Manifest,
    project: &Manifest,
    work: &Manifest,
    previous: &[Conflict],
) -> Result<(Manifest, Vec<Conflict>)> {
    let (_, mut inputs) = merge_manifests(
        store,
        base,
        project,
        work,
        None,
        "refreshed project",
        "captured work",
    )?;
    for c in &mut inputs {
        if let Some(old) = previous.iter().find(|old| {
            old.path == c.path
                && old.base_entries == c.base_entries
                && old.project_entries == c.project_entries
                && old.work_entries == c.work_entries
        }) {
            c.resolution = old.resolution.clone();
        }
    }
    let (merged, _) = merge_manifests(
        store,
        base,
        project,
        work,
        Some(&inputs),
        "refreshed project",
        "captured work",
    )?;
    Ok((merged, inputs))
}
