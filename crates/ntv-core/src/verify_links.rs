use crate::model::{ConflictSet, Session, Snapshot, ViewKind, ViewRecord};
use crate::store::Store;
use crate::{Error, Result};
use std::{collections::BTreeMap, fs};

impl Store {
    pub(crate) fn verify_links(&self, snapshots: &BTreeMap<uuid::Uuid, Snapshot>) -> Result<()> {
        let project = self.project()?;
        let bad = || Error::Integrity("invalid work or view history reference".into());
        let mut sessions = BTreeMap::new();
        for path in self.json_files(&self.root.join("sessions"))? {
            let s: Session = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if s.format != 1
                || path.file_stem().and_then(|p| p.to_str()) != Some(&s.name)
                || !snapshots.contains_key(&s.base_snapshot)
                || !snapshots.contains_key(&s.current_snapshot)
                || s.undo_boundary
                    .is_some_and(|id| !snapshots.contains_key(&id))
            {
                return Err(bad());
            }
            for id in [s.base_snapshot, s.current_snapshot] {
                self.navigation_record(&self.snapshot(id)?)?;
            }
            self.manifest(&s.base_projection_manifest)?;
            if let Some(digest) = &s.delivered_manifest {
                self.manifest(digest)?;
            }
            let view = self.view(s.view_id)?;
            if view.kind != ViewKind::Work
                || view.work_name.as_ref() != Some(&s.name)
                || view.root != s.root
                || view.principal != s.principal
                || view.version != s.version
            {
                return Err(bad());
            }
            sessions.insert(s.name.clone(), s);
        }
        let mut owner_views = 0;
        for path in self.json_files(&self.root.join("views"))? {
            let v: ViewRecord = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if v.format != 1
                || v.project_id != project.id
                || path.file_stem().and_then(|p| p.to_str()) != Some(&v.id.to_string())
            {
                return Err(bad());
            }
            if v.kind == ViewKind::Work {
                if v.work_name
                    .as_ref()
                    .and_then(|n| sessions.get(n))
                    .is_none_or(|s| {
                        if s.view_id == v.id {
                            return false;
                        }
                        if project.format < 3 {
                            return true;
                        }
                        if v.execution_session.is_none() {
                            return !self.retained_legacy_view(&v, s.id).unwrap_or(false);
                        }
                        v.execution_session
                            .and_then(|id| self.execution(id).ok())
                            .is_none_or(|e| {
                                e.assignment_id != s.id || e.view_id != v.id || e.root != v.root
                            })
                    })
                {
                    return Err(bad());
                }
            } else if v.principal != project.owner {
                return Err(bad());
            } else {
                owner_views += 1;
            }
        }
        if owner_views == 0 {
            return Err(bad());
        }
        for path in self.json_files(&self.root.join("conflicts"))? {
            let c: ConflictSet = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if c.format != 1
                || !sessions.contains_key(&c.work_name)
                || [c.base_snapshot, c.project_snapshot, c.work_snapshot]
                    .iter()
                    .any(|id| !snapshots.contains_key(id))
            {
                return Err(bad());
            }
            for conflict in c.conflicts {
                for entry in conflict
                    .base_entries
                    .iter()
                    .chain(&conflict.project_entries)
                    .chain(&conflict.work_entries)
                {
                    crate::path::normalize_relative(std::path::Path::new(&entry.path), false)?;
                    if self.verified_blob_size(&entry.blob)? != entry.size {
                        return Err(bad());
                    }
                }
                if let Some(crate::model::ConflictResolution::Content { blob, size, .. }) =
                    conflict.resolution
                    && self.verified_blob_size(&blob)? != size
                {
                    return Err(bad());
                }
            }
        }
        self.verify_authorization(&sessions)?;
        self.verify_handoffs(&sessions, snapshots)?;
        Ok(())
    }
}

pub(crate) fn json_files(directory: &std::path::Path) -> Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_symlink() {
            return Err(Error::Integrity("symlink in protected metadata".into()));
        }
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.ends_with(".json") && !s.starts_with(".ntv-tmp-"))
        {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}
