use super::*;

impl Context {
    pub fn list(&self, prefix: Option<&Path>) -> Result<Vec<String>> {
        self.authorize_command("list")?;
        let prefix = prefix
            .map(|path| normalize_relative(path, true))
            .transpose()?
            .unwrap_or_default();
        let manifest = self.current_projected_manifest()?;
        Ok(manifest
            .entries
            .into_iter()
            .filter(|entry| {
                prefix.is_empty()
                    || entry.path == prefix
                    || entry
                        .path
                        .strip_prefix(&prefix)
                        .is_some_and(|tail| tail.starts_with('/'))
            })
            .map(|entry| entry.path)
            .collect())
    }
}

impl Context {
    pub fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.authorize_command("read")?;
        let path = normalize_relative(path, false)?;
        let policy = self.view_policy()?;
        if !allowed(
            &policy,
            &self.project.owner,
            &self.view.principal,
            &path,
            Access::Read,
        ) {
            return Err(Error::Unavailable);
        }
        let manifest = self.current_full_manifest()?;
        let entry = manifest
            .entries
            .iter()
            .find(|entry| entry.path == path)
            .ok_or(Error::Unavailable)?;
        self.store.blob(&entry.blob).map_err(|error| match error {
            Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound => Error::Unavailable,
            other => other,
        })
    }
}

impl Context {
    pub fn search(&self, needle: &str) -> Result<Vec<(String, usize, String)>> {
        self.authorize_command("search")?;
        let manifest = self.current_projected_manifest()?;
        let mut matches = Vec::new();
        for entry in manifest.entries {
            let bytes = self.store.blob(&entry.blob)?;
            if let Ok(text) = std::str::from_utf8(&bytes) {
                for (index, line) in text.lines().enumerate() {
                    if line.contains(needle) {
                        matches.push((entry.path.clone(), index + 1, line.to_owned()));
                    }
                }
            }
        }
        Ok(matches)
    }
}

impl Context {
    pub fn diff(&self) -> Result<Vec<Change>> {
        self.authorize_command("diff")?;
        let (before, after) = match self.view.kind {
            ViewKind::Owner => {
                let state = self.store.state()?;
                let current_snapshot = self.store.snapshot(state.head)?;
                let current = self.store.manifest(&current_snapshot.manifest)?;
                let previous = match current_snapshot.parent {
                    Some(parent) => self.store.snapshot_manifest(parent)?,
                    None => Manifest {
                        format: FORMAT_VERSION,
                        entries: Vec::new(),
                    },
                };
                (previous, current)
            }
            ViewKind::Work => {
                let session = self.store.session(
                    self.view
                        .work_name
                        .as_deref()
                        .ok_or(Error::InvalidLocator)?,
                )?;
                (
                    project(
                        &self.store.manifest(&session.base_projection_manifest)?,
                        &self.view_policy()?,
                        &self.project.owner,
                        &self.view.principal,
                    ),
                    project(
                        &self.store.snapshot_manifest(session.current_snapshot)?,
                        &self.view_policy()?,
                        &self.project.owner,
                        &self.view.principal,
                    ),
                )
            }
        };
        Ok(classify_changes(&before, &after)
            .into_iter()
            .map(|(path, kind)| Change { path, kind })
            .collect())
    }
}

impl Context {
    pub fn history(&self) -> Result<Vec<HistoryEntry>> {
        self.authorize_command("history")?;
        let policy = self.view_policy()?;
        let mut paths = fs::read_dir(self.store.root.join("operations"))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        let mut entries = Vec::new();
        let next_operation = self.store.state()?.next_operation;
        let lineage = self.reachable_sequences()?;
        // Saves that others on the team made reach a work as the owner's do.
        let of_the_team = |op: &Operation| {
            let line = lineage.as_ref();
            line.is_some_and(|line| line.contains(&op.sequence))
        };
        for path in paths {
            let operation: Operation = serde_json::from_slice(&fs::read(path)?)?;
            // Preserved, unpublished pre-journal operation (as in verify).
            if operation.sequence >= next_operation {
                continue;
            }
            self.store.check_evidence(&operation)?;
            if !self.is_owner() {
                if self.project.format >= 3 {
                    let task = self
                        .store
                        .session(self.view.work_name.as_deref().ok_or(Error::Unavailable)?)?;
                    if operation
                        .attribution
                        .as_ref()
                        .is_some_and(|a| a.assignment_id != task.id)
                        || (operation.attribution.is_none()
                            && ((operation.actor != self.project.owner
                                && !of_the_team(&operation))
                                || !matches!(
                                    operation.action.as_str(),
                                    "start" | "save" | "undo" | "combine"
                                )))
                    {
                        continue;
                    }
                    // Its own unchanged saves with evidence it may still see
                    // (0.6.9) are listed so their attachments can be named.
                    let own_evidence = operation.action == "save_receipt"
                        && operation.attribution.is_some()
                        && operation.evidence.as_ref().is_some_and(|e| {
                            e.attachments
                                .iter()
                                .any(|a| self.attachment_visible(&policy, a))
                        });
                    if operation.affected_paths.is_empty() && !own_evidence {
                        continue;
                    }
                }
                if operation.affected_paths.is_empty() {
                    if operation.actor != self.view.principal {
                        continue;
                    }
                } else if !operation.affected_paths.iter().all(|path| {
                    allowed(
                        &policy,
                        &self.project.owner,
                        &self.view.principal,
                        path,
                        Access::Read,
                    )
                }) {
                    continue;
                }
            }
            // Somebody on the team can have the name an agent has here.
            let own = operation.actor == self.view.principal
                && (self.is_owner() || self.project.format < 3 || operation.attribution.is_some());
            // Redacted entries show no evidence; others only what this view may read.
            let attachments = match &operation.evidence {
                Some(e) if self.is_owner() || own => e
                    .attachments
                    .iter()
                    .filter(|a| self.attachment_visible(&policy, a))
                    .map(|a| a.name.clone())
                    .collect(),
                _ => Vec::new(),
            };
            let mut archived_paths = Vec::new();
            for path in &operation.affected_paths {
                match self
                    .store
                    .check_history_boundary(operation.sequence, std::slice::from_ref(path))
                {
                    Ok(()) => {}
                    Err(Error::HistoryArchived) => archived_paths.push(path.clone()),
                    Err(error) => return Err(error),
                }
            }
            entries.push(HistoryEntry {
                // A save this view can refer to: it created a state, and (in a
                // work view) that state is on this view's own line of saves.
                saved: (operation.base_state.is_none()
                    || operation.resulting_state != operation.base_state)
                    && lineage
                        .as_ref()
                        .is_none_or(|l| l.contains(&operation.sequence)),
                archived_paths,
                sequence: operation.sequence,
                time: operation.time,
                actor: if self.is_owner() || own {
                    operation.actor
                } else {
                    "project".into()
                },
                action: operation.action,
                intent: if self.is_owner() || own {
                    operation.intent
                } else {
                    "authorized project change".into()
                },
                paths: operation.affected_paths,
                attachments,
            });
        }
        Ok(entries)
    }
}

impl Context {
    /// Work views resolve history numbers along their own line of saves only;
    /// the owner can refer to every save.
    fn reachable_sequences(&self) -> Result<Option<std::collections::HashSet<u64>>> {
        if self.is_owner() {
            return Ok(None);
        }
        let name = self.view.work_name.as_deref().ok_or(Error::Unavailable)?;
        let mut cursor = Some(self.store.session(name)?.current_snapshot);
        let mut sequences = std::collections::HashSet::new();
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            sequences.insert(snapshot.sequence);
            cursor = snapshot.parent;
        }
        Ok(Some(sequences))
    }
}
