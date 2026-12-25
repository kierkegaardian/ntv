use super::*;
use crate::navigation::Navigation;

pub(super) fn replace(base: &Manifest, target: &Manifest, paths: Option<&[String]>) -> Manifest {
    let Some(paths) = paths else {
        return target.clone();
    };
    let covers = |p: &str| paths.iter().any(|s| crate::path::rule_covers(s, p));
    let mut entries = base
        .entries
        .iter()
        .filter(|e| !covers(&e.path))
        .cloned()
        .collect::<Vec<_>>();
    entries.extend(target.entries.iter().filter(|e| covers(&e.path)).cloned());
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Manifest {
        format: crate::model::MANIFEST_FORMAT_VERSION,
        entries,
    }
}
impl Context {
    pub(super) fn capture_navigation(&self, scan: &ScanResult, original: Uuid) -> Result<Uuid> {
        let full = self.current_full_manifest()?;
        let visible = self.current_projected_manifest()?;
        let mut merged = entry_map(&full);
        let after = entry_map(&scan.manifest);
        let paths = changed_paths(&visible, &scan.manifest);
        let work_check = if self.view.kind == ViewKind::Work {
            let known: std::collections::HashSet<String> =
                visible.entries.iter().map(|e| e.path.clone()).collect();
            Some((self.view_policy()?, known))
        } else {
            None
        };
        for p in &paths {
            if let Some((policy, known)) = &work_check {
                crate::namespace_authorization::require_change(
                    policy,
                    &self.project.owner,
                    &self.view.principal,
                    &visible,
                    p,
                    !known.contains(p.as_str()),
                )?;
            }
            match after.get(p) {
                Some(e) => {
                    merged.insert(p.clone(), e.clone());
                }
                None => {
                    merged.remove(p);
                }
            }
        }
        let manifest = Manifest {
            format: crate::model::MANIFEST_FORMAT_VERSION,
            entries: merged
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
        let state = self.store.state()?;
        let (snapshot, resulting_state, updates, required_files) = self
            .prepare_snapshot_transaction(
                &state,
                SnapshotRequest {
                    recovery_record: None,
                    parent: original,
                    actor: &self.view.principal,
                    intent: "automatic safety save before undo",
                    action: if self.is_owner() { "save" } else { "save_work" },
                    paths,
                    scan: ScanResult {
                        blobs: super::save::missing_content(&self.store, &manifest, &scan.blobs)?,
                        manifest,
                    },
                    advance_head: false,
                },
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
        crate::fault::point("navigation_captured")?;
        Ok(snapshot.id)
    }
    pub(super) fn apply_navigation(
        &mut self,
        target: Uuid,
        work_target: &Manifest,
        selections: Option<&[String]>,
        mut nav: Navigation,
        scan: ScanResult,
        redo: bool,
    ) -> Result<SaveResult> {
        let original = self.navigation_head()?;
        if original != nav.head {
            return Err(Error::StaleView);
        }
        self.check_restore_boundary(target, selections.unwrap_or(&[]))?;
        let full = self.current_full_manifest()?;
        let policy = self.view_policy()?;
        let mut saved = replace(&full, &self.store.snapshot_manifest(target)?, selections);
        if self.is_owner() {
            saved = policy.without_dropped(saved);
        }
        crate::path::validate_manifest(&saved)?;
        let visible = project(
            &saved,
            &self.view_policy()?,
            &self.project.owner,
            &self.view.principal,
        );
        self.store.check_history_boundary(
            self.store.snapshot(target)?.sequence,
            &visible
                .entries
                .iter()
                .map(|e| e.path.clone())
                .collect::<Vec<_>>(),
        )?;
        let paths = changed_paths(&full, &saved);
        let delivered = self.current_projected_manifest()?;
        if self.view.kind == ViewKind::Work {
            let policy = self.view_policy()?;
            let known: std::collections::HashSet<&str> =
                delivered.entries.iter().map(|e| e.path.as_str()).collect();
            for p in &paths {
                crate::namespace_authorization::require_change(
                    &policy,
                    &self.project.owner,
                    &self.view.principal,
                    &delivered,
                    p,
                    !known.contains(p.as_str()),
                )?;
            }
        }
        let desired = replace(
            &scan.manifest,
            &policy.without_dropped(project(
                work_target,
                &policy,
                &self.project.owner,
                &self.view.principal,
            )),
            selections,
        );
        crate::path::validate_live_manifest(&desired)?;
        let changed = changed_paths(&scan.manifest, &desired).len();
        let expected = scan.manifest.clone();
        let state = self.store.state()?;
        let mut view = self.store.view(self.view.id)?;
        if view.version != self.view.version {
            return Err(Error::StaleView);
        }
        let mut session = if self.view.kind == ViewKind::Work {
            Some(
                self.store.session(
                    self.view
                        .work_name
                        .as_deref()
                        .ok_or(Error::InvalidLocator)?,
                )?,
            )
        } else {
            None
        };
        if let Some(s) = &session {
            if s.version != view.version {
                return Err(Error::StaleView);
            }
            if s.status != SessionStatus::Active {
                return Err(Error::Conflicted);
            }
        } else if state.head_version != view.version {
            return Err(Error::StaleView);
        }
        nav.trim();
        *self.store.navigation.borrow_mut() = Some(nav);
        *self.store.request_data.borrow_mut() = Some(serde_json::json!({"changed":changed}));
        let (snapshot, resulting_state, mut updates, required_files) = self
            .prepare_snapshot_transaction(
                &state,
                SnapshotRequest {
                    recovery_record: None,
                    parent: original,
                    actor: &self.view.principal,
                    intent: if redo {
                        "redo the undone change"
                    } else {
                        "undo the last change"
                    },
                    action: if redo {
                        "redo"
                    } else if self.is_owner() {
                        "undo"
                    } else {
                        "undo_work"
                    },
                    paths,
                    scan: ScanResult {
                        manifest: saved.clone(),
                        blobs: super::save::missing_content(&self.store, &saved, &scan.blobs)?,
                    },
                    advance_head: self.is_owner(),
                },
            )?;
        if let Some(s) = session.as_mut() {
            s.current_snapshot = snapshot.id;
            s.version += 1;
            view.version = s.version;
            s.delivered_manifest = Some(
                self.store
                    .install_manifest(&delivered_project(
                        &saved,
                        &self.view_policy()?,
                        &self.project.owner,
                        &s.principal,
                    ))?
                    .0,
            );
            updates.push(Store::mutable_update(
                format!("sessions/{}.json", s.name),
                s,
            )?);
        } else {
            view.version = resulting_state.head_version;
        }
        updates.push(Store::mutable_update(
            format!("views/{}.json", view.id),
            &view,
        )?);
        let payload = JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files,
            updates,
            materialization: Some(crate::model::Materialization {
                namespace_protocol: Some(1),
                id: Uuid::new_v4(),
                root: self.root.clone(),
                expected,
                desired,
                ignores: self.leaves_out()?,
                locator: self.locator.clone(),
            }),
            locator_updates: vec![self.locator_update(&view)],
            publication: None,
        };
        // Set only around this journal's own application (review round 3).
        self.store.planned_materialization.set(true);
        let applied = self.store.apply_transaction(payload);
        self.store.planned_materialization.set(false);
        applied?;
        self.view = view;
        self.locator.view_version = self.view.version;
        Ok(SaveResult {
            private: Vec::new(),
            left_unsaved: None,
            changed,
            sequence: snapshot.sequence,
        })
    }
}
