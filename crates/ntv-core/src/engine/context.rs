use super::*;

impl Context {
    /// Discovery without a command, for owner tools and tests. A work view's
    /// commands go through `discover_for`/`discover_mutation_for`: here a
    /// pending owner operation fails `RecoveryPending` before any command
    /// check (the library runs with the caller's own file access; the
    /// command line and MCP tools always name the command).
    pub fn discover(from: &Path) -> Result<Self> {
        Self::discover_mode(from, false, false, false, false, None, None)
    }

    /// As `discover`, for running `command`: a work view is checked for that
    /// command before discovery looks at recovery state, so a denied caller
    /// cannot tell a settled store from one with an owner operation pending.
    pub fn discover_for(from: &Path, command: &str) -> Result<Self> {
        Self::discover_mode(from, false, false, false, false, None, Some(command))
    }

    /// As `discover_mutation`, authorized for `command` first (`discover_for`).
    pub fn discover_mutation_for(from: &Path, command: &str) -> Result<Self> {
        Self::discover_mode(from, true, false, false, false, None, Some(command))
    }

    /// As `discover_pinned`, authorized for `command` first (`discover_for`).
    pub fn discover_pinned_for(
        from: &Path,
        view: Uuid,
        mutation: bool,
        link: Option<&[u8]>,
        command: &str,
    ) -> Result<Self> {
        let pin = Some((view, link));
        Self::discover_mode(from, mutation, false, false, false, pin, Some(command))
    }

    /// Only `from/.ntv` itself (no parent is searched), naming `view`, read
    /// twice with identical bytes (equal to `link` if given): for a directory
    /// less-trusted code can write (the `work run --mcp` broker).
    pub fn discover_pinned(
        from: &Path,
        view: Uuid,
        mutation: bool,
        link: Option<&[u8]>,
    ) -> Result<Self> {
        let pin = Some((view, link));
        Self::discover_mode(from, mutation, false, false, false, pin, None)
    }

    pub fn discover_archive_cancel(from: &Path) -> Result<Self> {
        Self::discover_mode(from, true, true, false, false, None, None)
    }

    /// Explicit writable discovery may finish a prepared operation for an owner.
    pub fn discover_mutation(from: &Path) -> Result<Self> {
        Self::discover_mode(from, true, false, false, false, None, None)
    }
    pub(super) fn discover_resume(from: &Path) -> Result<Self> {
        Self::discover_mode(from, false, false, true, false, None, None)
    }
    /// As `discover_resume`, but fails `Busy` rather than waiting for the lock.
    pub(super) fn discover_resume_nonblocking(from: &Path) -> Result<Self> {
        Self::discover_mode(from, false, false, true, true, None, None)
    }
    fn discover_mode(
        from: &Path,
        recover: bool,
        cancel: bool,
        resume: bool,
        nonblocking: bool,
        pin: Option<(Uuid, Option<&[u8]>)>,
        command: Option<&str>,
    ) -> Result<Self> {
        let from = fs::canonicalize(from)?;
        let mut found = None;
        for ancestor in from.ancestors() {
            let locator = ancestor.join(".ntv");
            let here = match pin {
                Some(_) => fs::symlink_metadata(&locator).is_ok_and(|m| m.is_file()),
                None => locator.is_file(),
            };
            if here || pin.is_some() {
                found = here.then(|| (ancestor.to_path_buf(), locator));
                break;
            }
        }
        let (root, locator_path) = found.ok_or(Error::NotStarted)?;
        let first = crate::fsutil::read_regular_no_follow(&root, Path::new(".ntv"))?;
        let locator: Locator = serde_json::from_slice(&first).map_err(|_| Error::InvalidLocator)?;
        if locator.format != FORMAT_VERSION
            || pin.is_some_and(|(v, link)| v != locator.view_id || link.is_some_and(|l| l != first))
        {
            return Err(Error::InvalidLocator);
        }
        let store_path = match &locator.store_path {
            Some(path) => path.clone(),
            None => read_registry()?
                .projects
                .get(&locator.project_id)
                .cloned()
                .ok_or(Error::InvalidLocator)?,
        };
        let store = Store::new(store_path);
        store.defer_archive_deletion.set(cancel);
        store.nonblocking_lock.set(nonblocking);
        store.verify_permissions()?;
        let project = store.project()?;
        if project.id != locator.project_id {
            return Err(Error::InvalidLocator);
        }
        let view = store
            .view(locator.view_id)
            .map_err(|_| Error::InvalidLocator)?;
        if view.project_id != project.id
            || fs::canonicalize(&view.root).ok().as_ref() != Some(&root)
        {
            return Err(Error::InvalidLocator);
        }
        match view.kind {
            ViewKind::Owner if locator.store_path.as_ref() != Some(&store.root) => {
                return Err(Error::InvalidLocator);
            }
            ViewKind::Work if locator.store_path.is_some() => return Err(Error::InvalidLocator),
            _ => {}
        }
        if (cancel || resume) && view.kind != ViewKind::Owner {
            return Err(Error::OwnerOnly);
        }
        if let Some(command) = command {
            // The lock checks it (`lock_for_replay`) before anything below can
            // report RECOVERY_PENDING or finish an owner operation.
            *store.authorization.borrow_mut() = Some((view.id, command.into()));
        }
        {
            let _lock = store.lock()?;
            store.check_view_access(view.id, None)?;
            if recover && view.kind == ViewKind::Owner {
                store.recover()?;
            } else if !resume {
                store.require_settled()?;
            }
        }
        if pin.is_some() {
            crate::fault::point("pinned_discovery_reread")?;
        }
        let second = crate::fsutil::read_regular_no_follow(&root, Path::new(".ntv"))?;
        // Pinned: the validated bytes exactly, never a weaker reread.
        if pin.is_some() && second != first {
            return Err(Error::InvalidLocator);
        }
        let locator: Locator =
            serde_json::from_slice(&second).map_err(|_| Error::InvalidLocator)?;
        let view = store.view(locator.view_id)?;
        store.check_view_access(view.id, None)?;
        let project = store.project()?;
        Ok(Self {
            root,
            locator_path,
            locator,
            store,
            project,
            view,
        })
    }
}

impl Context {
    pub fn is_owner(&self) -> bool {
        self.view.kind == ViewKind::Owner && self.view.principal == self.project.owner
    }
}

impl Context {
    pub(super) fn require_owner(&self) -> Result<()> {
        if self.is_owner() {
            Ok(())
        } else {
            Err(Error::OwnerOnly)
        }
    }
}

impl Context {
    pub(super) fn current_full_manifest(&self) -> Result<Manifest> {
        match self.view.kind {
            ViewKind::Owner => self.store.snapshot_manifest(self.store.state()?.head),
            ViewKind::Work => {
                let name = self.view.work_name.as_ref().ok_or(Error::InvalidLocator)?;
                self.store
                    .snapshot_manifest(self.store.session(name)?.current_snapshot)
            }
        }
    }
}

impl Context {
    pub(super) fn current_projected_manifest(&self) -> Result<Manifest> {
        let full = if self.view.kind == ViewKind::Work && self.project.format >= 3 {
            let task = self.store.session(
                self.view
                    .work_name
                    .as_deref()
                    .ok_or(Error::InvalidLocator)?,
            )?;
            self.store.manifest(
                task.delivered_manifest
                    .as_deref()
                    .ok_or(Error::RefreshRequired)?,
            )?
        } else {
            self.current_full_manifest()?
        };
        // The owner reads everything (`policy::allowed`): no filtered copy.
        if self.view.principal == self.project.owner {
            return Ok(full);
        }
        let policy = self.view_policy()?;
        let files = project(&full, &policy, &self.project.owner, &self.view.principal);
        Ok(policy.without_dropped(files))
    }
}

impl Context {
    pub fn status(&self) -> Result<Vec<Change>> {
        self.authorize_command("status")?;
        let report = self.status_report()?;
        if report.incomplete {
            return Err(Error::Message(
                "status is incomplete; inspect unsupported entries with ntv status".into(),
            ));
        }
        Ok(report.changes)
    }
}

impl Context {
    pub(super) fn require_writable(&self) -> Result<()> {
        if !crate::model::writable_format(self.store.project()?.format) {
            return Err(Error::UpgradeRequired);
        }
        if self.view.kind == ViewKind::Work {
            let session = self.store.session(
                self.view
                    .work_name
                    .as_deref()
                    .ok_or(Error::InvalidLocator)?,
            )?;
            if session.policy_revision
                != Some(
                    *self
                        .store
                        .policy()?
                        .revisions
                        .get(&session.principal)
                        .unwrap_or(&0),
                )
            {
                return Err(Error::RefreshRequired);
            }
        }
        Ok(())
    }
    fn scan_scoped(&self, capture: bool) -> Result<ScanResult> {
        Ok(crate::scan::for_format(
            self.scan_scoped_raw(capture)?,
            self.project.format,
        ))
    }
    fn scan_scoped_raw(&self, capture: bool) -> Result<ScanResult> {
        let policy = self.view_policy()?;
        let left_out = self.leaves_out()?;
        if capture {
            return crate::scan::scan_tree_filtered(&self.root, &left_out).map_err(|e| {
                if self.view.kind == ViewKind::Work {
                    Error::Unavailable
                } else {
                    e
                }
            });
        }
        crate::scan::scan_tree_scoped(
            &self.root,
            &left_out,
            capture,
            &crate::scan_scope::Scope {
                policy: &policy,
                owner: &self.project.owner,
                principal: &self.view.principal,
            },
        )
    }
    pub(super) fn scan_view_mutation_readonly(&self) -> Result<ScanResult> {
        crate::scan::scan_tree_readonly(&self.root, &self.leaves_out()?)
            .map(|scan| crate::scan::for_format(scan, self.project.format))
            .map_err(|e| {
                if self.view.kind == ViewKind::Work {
                    Error::Unavailable
                } else {
                    e
                }
            })
    }
    pub(super) fn scan_view_readonly(&self) -> Result<ScanResult> {
        self.scan_scoped(false)
    }
    pub(super) fn scan_view(&self) -> Result<ScanResult> {
        self.scan_scoped(true)
    }
}

#[derive(Debug, serde::Serialize)]
pub struct StatusReport {
    pub changes: Vec<Change>,
    pub diagnostics: Vec<crate::scan_diagnostics::Diagnostic>,
    pub incomplete: bool,
    pub diagnostics_truncated: bool,
    /// Nested `.git`/`.ntv` entries that saves leave out (notices only).
    pub excluded: Vec<crate::scan_diagnostics::Diagnostic>,
}
impl Context {
    pub fn status_report(&self) -> Result<StatusReport> {
        self.authorize_command("status")?;
        let _guard = self.read_guard()?;
        self.store.require_settled()?;
        let mut policy = self.view_policy()?;
        policy.ignores = self.leaves_out()?;
        let scope = crate::scan_scope::Scope {
            policy: &policy,
            owner: &self.project.owner,
            principal: &self.view.principal,
        };
        let first = crate::scan_diagnostics::scan(&self.root, &scope, None)?;
        let report = crate::scan_diagnostics::scan(&self.root, &scope, Some(&first))?;
        if first.manifest != report.manifest
            || first.diagnostics != report.diagnostics
            || first.truncated != report.truncated
            || first.excluded != report.excluded
        {
            return Err(Error::StaleView);
        }
        let mut saved = self.current_projected_manifest()?;
        saved.entries.retain(|e| {
            !report
                .blocked
                .iter()
                .any(|p| Path::new(&e.path).starts_with(p))
        });
        let changes = classify_changes(&saved, &report.manifest)
            .into_iter()
            .map(|(path, kind)| Change { path, kind })
            .collect();
        Ok(StatusReport {
            changes,
            incomplete: !report.diagnostics.is_empty() || report.truncated,
            diagnostics: report.diagnostics,
            diagnostics_truncated: report.truncated,
            excluded: report.excluded,
        })
    }
}
