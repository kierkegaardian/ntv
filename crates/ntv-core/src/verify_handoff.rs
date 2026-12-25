use crate::authorization::ExecutionStatus;
use crate::handoff::HandoffRecord;
use crate::model::{Session, Snapshot};
use crate::store::Store;
use crate::{Error, Result};
use std::collections::BTreeMap;

impl Store {
    pub(crate) fn retained_legacy_view(
        &self,
        view: &crate::model::ViewRecord,
        task: uuid::Uuid,
    ) -> Result<bool> {
        let directory = self.root.join("handoffs");
        if !self.has_path(&directory)? {
            return Ok(false);
        }
        for path in self.data_files(&directory, true)? {
            if path.extension().is_some_and(|e| e == "json") {
                let h: HandoffRecord = serde_json::from_slice(&self.read_bytes(path.as_path())?)?;
                if h.source_view == view.id
                    && h.source_root == view.root
                    && h.target.assignment_id == task
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn verify_handoffs(
        &self,
        tasks: &BTreeMap<String, Session>,
        snapshots: &BTreeMap<uuid::Uuid, Snapshot>,
    ) -> Result<()> {
        if self.project()?.format < 3 {
            return Ok(());
        }
        let bad = || Error::Integrity("invalid handoff recovery reference".into());
        let mut pending = BTreeMap::new();
        let directory = self.root.join("handoffs");
        if self.has_path(&directory)? {
            for path in self.data_files(&directory, true)? {
                if path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .starts_with(".ntv-tmp-")
                {
                    continue;
                }
                let h: HandoffRecord = serde_json::from_slice(&self.read_bytes(path.as_path())?)?;
                if h.format != 1
                    || (h.completed && h.cancelled)
                    || path.as_path()
                        != directory
                            .join(h.owner_view.to_string())
                            .join(format!("{}.json", h.id))
                    || self.view(h.owner_view)?.kind != crate::model::ViewKind::Owner
                {
                    return Err(bad());
                }
                let task = tasks.get(&h.work_name).ok_or_else(bad)?;
                let source_view = self.view(h.source_view)?;
                if source_view.root != h.source_root
                    || source_view.work_name.as_ref() != Some(&h.work_name)
                    || source_view.execution_session != h.source_session
                {
                    return Err(bad());
                }
                let authorization = task.authorization.as_ref().ok_or_else(bad)?;
                if h.target.format != 1
                    || h.target.status != ExecutionStatus::Active
                    || h.target.revision != 1
                    || h.target.task_revision == 0
                    || h.target.task_revision > authorization.revision
                    || h.task_revision == 0
                    || h.task_revision > authorization.revision
                    || h.target.instance_id != h.instance_id
                    || h.target.identity != h.options.identity
                    || h.target.root == h.source_root
                    || !h.target.root.is_absolute()
                    || h.source_session == Some(h.target.id)
                    || h.target.assignment_id != task.id
                    || h.target.work_name != task.name
                {
                    return Err(bad());
                }
                h.target.scope.validate()?;
                for id in [
                    Some(h.source_snapshot),
                    Some(h.source_base),
                    h.capture_snapshot,
                    h.project_snapshot,
                ]
                .into_iter()
                .flatten()
                {
                    if !snapshots.contains_key(&id) {
                        return Err(bad());
                    }
                }
                if let Some(id) = h.source_session
                    && self.execution(id)?.assignment_id != task.id
                {
                    return Err(bad());
                }
                for digest in [
                    Some(&h.source_delivered),
                    Some(&h.target.delivered_manifest),
                    h.capture_manifest.as_ref(),
                    h.saved_manifest.as_ref(),
                    h.desired_manifest.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    self.manifest(digest)?;
                }
                if let Some(id) = h.capture_snapshot
                    && snapshots[&id].manifest != *h.capture_manifest.as_ref().ok_or_else(bad)?
                {
                    return Err(bad());
                }
                if h.completed {
                    let execution = self.execution(h.target.id)?;
                    // Status, scope, projection and revisions can subsequently
                    // change; issued identity and directory bindings cannot.
                    if execution.assignment_id != task.id
                        || execution.view_id != h.target.view_id
                        || execution.root != h.target.root
                        || execution.instance_id != h.target.instance_id
                        || execution.identity != h.target.identity
                        || execution.created_at != h.target.created_at
                        || h.saved_manifest.is_none()
                        || h.desired_manifest.is_none()
                    {
                        return Err(bad());
                    }
                } else if !h.cancelled
                    && Some(h.instance_id) == self.project()?.instance_id
                    && pending.insert(task.id, h.id).is_some()
                {
                    return Err(bad());
                }
                for c in h.saved_conflicts.iter().chain(&h.unsaved_conflicts) {
                    for e in c
                        .base_entries
                        .iter()
                        .chain(&c.project_entries)
                        .chain(&c.work_entries)
                    {
                        crate::path::normalize_relative(std::path::Path::new(&e.path), false)?;
                        if self.verified_blob_size(&e.blob)? != e.size {
                            return Err(bad());
                        }
                    }
                    if let Some(crate::model::ConflictResolution::Content { blob, size, .. }) =
                        &c.resolution
                        && self.verified_blob_size(blob)? != *size
                    {
                        return Err(bad());
                    }
                }
            }
        }
        for task in tasks.values() {
            let a = task.authorization.as_ref().ok_or_else(bad)?;
            if a.pending_handoff != pending.get(&task.id).copied()
                || (a.pending_handoff.is_some() && a.active_session.is_some())
            {
                return Err(bad());
            }
        }
        Ok(())
    }
}
