use super::*;

impl Context {
    pub fn restore(&self, selector: &str, destination: &Path) -> Result<()> {
        self.restore_paths(selector, &[], destination)
    }

    pub fn restore_paths(
        &self,
        selector: &str,
        paths: &[String],
        destination: &Path,
    ) -> Result<()> {
        self.authorize_command("restore")?;
        let snapshot = self.resolve_state(selector)?;
        self.restore_snapshot_paths(snapshot, paths, destination)
    }

    /// Copy an already resolved save (resolving a time reference twice could
    /// name a different save on either side of midnight).
    pub(super) fn restore_snapshot_paths(
        &self,
        snapshot: Uuid,
        paths: &[String],
        destination: &Path,
    ) -> Result<()> {
        self.authorize_command("restore")?;
        let full = self.store.snapshot_manifest(snapshot)?;
        let mut projected = project(
            &full,
            &self.view_policy()?,
            &self.project.owner,
            &self.view.principal,
        );
        let paths = paths
            .iter()
            .map(|p| normalize_relative(Path::new(p), false))
            .collect::<Result<Vec<_>>>()?;
        for path in &paths {
            if !allowed(
                &self.view_policy()?,
                &self.project.owner,
                &self.view.principal,
                path,
                Access::Read,
            ) {
                return Err(Error::Unavailable);
            }
        }
        if !paths.is_empty() {
            projected.entries.retain(|e| {
                paths.iter().any(|p| {
                    e.path == *p || e.path.strip_prefix(p).is_some_and(|t| t.starts_with('/'))
                })
            });
        }
        self.check_restore_boundary(snapshot, &paths)?;
        self.store.check_history_boundary(
            self.store.snapshot(snapshot)?.sequence,
            &projected
                .entries
                .iter()
                .map(|e| e.path.clone())
                .collect::<Vec<_>>(),
        )?;
        materialize_new(&self.store, &projected, destination, false)
    }
}

impl Context {
    pub fn artifact(&self, destination: &Path) -> Result<()> {
        self.authorize_command("artifact")?;
        materialize_new(
            &self.store,
            &self.current_projected_manifest()?,
            destination,
            false,
        )
    }
}

impl Context {
    pub(super) fn resolve_state(&self, selector: &str) -> Result<Uuid> {
        let current = match self.view.kind {
            ViewKind::Owner => self.store.state()?.head,
            ViewKind::Work => {
                self.store
                    .session(
                        self.view
                            .work_name
                            .as_deref()
                            .ok_or(Error::InvalidLocator)?,
                    )?
                    .current_snapshot
            }
        };
        if selector == "current" {
            return Ok(current);
        }
        if selector == "previous" && !self.is_owner() {
            return self.visible_ago(current, 1, selector);
        }
        if selector == "previous" {
            return self
                .store
                .snapshot(current)?
                .parent
                .ok_or_else(|| Error::UnknownState(selector.into()));
        }
        if let Some(id) = self.resolve_save_ref(selector, current)? {
            return Ok(id);
        }
        let Ok(sequence) = selector.parse::<u64>() else {
            return self.resolve_intent(selector);
        };
        if self.is_owner() {
            for entry in fs::read_dir(self.store.root.join("snapshots"))? {
                let path = entry?.path();
                if path.is_file() {
                    let snapshot: Snapshot = serde_json::from_slice(&fs::read(path)?)?;
                    if snapshot.sequence == sequence {
                        return Ok(snapshot.id);
                    }
                }
            }
            return Err(Error::UnknownState(selector.into()));
        }
        let sequence = self
            .history()?
            .get(
                sequence
                    .checked_sub(1)
                    .ok_or_else(|| Error::UnknownState(selector.into()))? as usize,
            )
            .map(|entry| entry.sequence)
            .ok_or_else(|| Error::UnknownState(selector.into()))?;
        let mut cursor = Some(current);
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            if snapshot.sequence == sequence {
                return Ok(id);
            }
            cursor = snapshot.parent;
        }
        Err(Error::UnknownState(selector.into()))
    }
}

impl Context {
    pub(super) fn check_restore_boundary(&self, snapshot: Uuid, paths: &[String]) -> Result<()> {
        if !self.store.main_lineage()?.contains(&snapshot) {
            return Ok(());
        }
        let sequence = self.store.snapshot(snapshot)?.sequence;
        let policy = self.view_policy()?;
        for record in self.store.retention()?.archives.values() {
            if record.disposition == crate::retention::ArchiveDisposition::Restored {
                continue;
            }
            if let Some(state) = record
                .plan
                .entries
                .iter()
                .find(|s| s.state == snapshot && s.sequence == sequence)
            {
                for path in &state.paths {
                    let requested = paths.is_empty()
                        || paths.iter().any(|p| {
                            path == p || path.strip_prefix(p).is_some_and(|t| t.starts_with('/'))
                        });
                    if requested
                        && allowed(
                            &policy,
                            &self.project.owner,
                            &self.view.principal,
                            path,
                            Access::Read,
                        )
                    {
                        return Err(Error::HistoryArchived);
                    }
                }
            }
        }
        Ok(())
    }
}
