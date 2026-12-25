use super::*;
use crate::handoff::{HandoffPhase, HandoffRecord};
use serde_json::{Value, json};

impl Context {
    fn handoff_record(&self, id: Uuid) -> Result<HandoffRecord> {
        self.require_owner()?;
        let path = format!("handoffs/{}/{id}.json", self.view.id);
        if !self.store.has_path(&path)? {
            return Err(Error::Unavailable);
        }
        // An existing owner record that cannot be read is damage, not absence.
        let h: HandoffRecord = self
            .store
            .read_json(path)
            .map_err(|e| Error::Integrity(format!("invalid access replacement record: {e}")))?;
        if h.owner_view != self.view.id || Some(h.instance_id) != self.project.instance_id {
            return Err(Error::Unavailable);
        }
        Ok(h)
    }
    pub fn inspect_handoff(&self, id: Uuid) -> Result<Value> {
        let h = self.handoff_record(id)?;
        let files = |entries: &[ManifestEntry]| -> Result<Vec<Value>> {
            entries.iter().map(|e|Ok(json!({"path":e.path,"executable":e.executable,
                "mode":super::content::octal(e.mode),
                "bytes_base64":base64::engine::general_purpose::STANDARD.encode(self.store.blob(&e.blob)?)}))).collect()
        };
        let mut conflicts = Vec::new();
        for (phase, entries) in [
            ("saved", &h.saved_conflicts),
            ("unsaved", &h.unsaved_conflicts),
        ] {
            for c in entries {
                conflicts.push(json!({"phase":phase,"path":c.path,"reason":c.reason,
                "resolved":c.resolution.is_some(),"base":files(&c.base_entries)?,
                "refreshed":files(&c.project_entries)?,"captured":files(&c.work_entries)?}));
            }
        }
        Ok(
            json!({"request_id":h.id,"work":h.work_name,"completed":h.completed,"cancelled":h.cancelled,
            "replacement_session":h.target.id,"conflicts":conflicts,
            "next_action":if h.cancelled {"issue access again with a new request ID: ntv work access issue NAME"} else if h.completed {"nothing to do: the replacement finished"} else {"decide or repair each pending file and repeat the original request; to change the options, cancel this replacement (ntv work handoff cancel) and issue access again"}}),
        )
    }

    /// Abandon issuance, never revocation or retained recovery history.
    pub fn cancel_handoff(&self, id: Uuid) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut h = self.handoff_record(id)?;
        if h.completed {
            return Err(Error::StaleWork);
        }
        if h.cancelled {
            return Ok(());
        }
        let mut task = self.store.session(&h.work_name)?;
        let a = task.authorization.as_mut().ok_or(Error::UpgradeRequired)?;
        if a.pending_handoff != Some(h.id) || a.active_session.is_some() {
            return Err(Error::StaleWork);
        }
        a.pending_handoff = None;
        h.cancelled = true;
        self.authorization_update(
            "handoff_cancel",
            vec![
                Store::mutable_update(format!("handoffs/{}/{id}.json", self.view.id), &h)?,
                Store::mutable_update(format!("sessions/{}.json", task.name), &task)?,
            ],
        )
    }

    pub fn resolve_handoff(
        &self,
        id: Uuid,
        phase: HandoffPhase,
        path: &Path,
        resolution: ConflictResolution,
    ) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        let normalized = normalize_relative(path, false)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let mut h = self.handoff_record(id)?;
        let task = self.store.session(&h.work_name)?;
        if h.completed
            || h.cancelled
            || h.project_snapshot != Some(self.store.state()?.head)
            || task.authorization.as_ref().map(|a| a.revision) != Some(h.task_revision)
        {
            return Err(Error::StaleWork);
        }
        let conflicts = match phase {
            HandoffPhase::Saved => &mut h.saved_conflicts,
            HandoffPhase::Unsaved => &mut h.unsaved_conflicts,
        };
        let c = conflicts
            .iter_mut()
            .find(|c| c.path == normalized)
            .ok_or(Error::Unavailable)?;
        if c.reason == "namespace" && matches!(resolution, ConflictResolution::Content { .. }) {
            return Err(Error::Unavailable);
        }
        if let ConflictResolution::Content { ref blob, size, .. } = resolution
            && self.store.verified_blob_size(blob)? != size
        {
            return Err(Error::Integrity("resolution size mismatch".into()));
        }
        c.resolution = Some(resolution);
        self.authorization_update(
            "handoff_resolve",
            vec![Store::mutable_update(
                format!("handoffs/{}/{id}.json", self.view.id),
                &h,
            )?],
        )
    }

    pub fn resolve_handoff_file(
        &self,
        id: Uuid,
        phase: HandoffPhase,
        path: &Path,
        file: &Path,
    ) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let normalized = normalize_relative(path, false)?;
        let h = self.handoff_record(id)?;
        let conflicts = match phase {
            HandoffPhase::Saved => &h.saved_conflicts,
            HandoffPhase::Unsaved => &h.unsaved_conflicts,
        };
        if !conflicts
            .iter()
            .any(|c| c.path == normalized && c.reason != "namespace")
        {
            return Err(Error::Unavailable);
        }
        let absolute = if file.is_absolute() {
            file.to_path_buf()
        } else {
            env::current_dir()?.join(file)
        };
        let bytes = crate::fsutil::read_regular_no_follow(
            absolute.parent().ok_or(Error::Unavailable)?,
            Path::new(absolute.file_name().ok_or(Error::Unavailable)?),
        )?;
        let executable = crate::fsutil::is_executable(&absolute)?;
        let blob = blake3::hash(&bytes).to_hex().to_string();
        self.store.install_blob(&blob, &bytes)?;
        self.resolve_handoff(
            id,
            phase,
            path,
            ConflictResolution::Content {
                blob,
                size: bytes.len() as u64,
                executable,
            },
        )
    }
}
