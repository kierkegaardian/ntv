use super::navigation_preview::{NavigationPreview, preview};
use super::*;
use crate::navigation::Step;

pub(super) struct NavigationInputs {
    pub(super) original: Uuid,
    pub(super) nav: crate::navigation::Navigation,
    pub(super) scan: ScanResult,
    pub(super) dirty: Vec<String>,
}

pub(super) struct NavigationStep {
    pub(super) step: Step,
    pub(super) scoped_dirty: bool,
    pub(super) desired: Manifest,
}

impl Context {
    pub fn undo(&mut self) -> Result<SaveResult> {
        self.navigate(false, None)
    }
    pub fn redo(&mut self) -> Result<SaveResult> {
        self.navigate(true, None)
    }
    /// Apply undo/redo only if it still matches a preview the user accepted.
    pub fn navigate_previewed(
        &mut self,
        redo: bool,
        accepted: &NavigationPreview,
    ) -> Result<SaveResult> {
        self.navigate(redo, Some(accepted))
    }
    fn navigate(&mut self, redo: bool, accepted: Option<&NavigationPreview>) -> Result<SaveResult> {
        let result = self.navigate_inner(redo, accepted);
        if result.is_err() && self.store.internal_navigation_request.get() {
            let _lock = self.store.lock_for_replay()?;
            if matches!(self.store.recovery_pending(), Ok(false))
                && matches!(self.store.request_progress(), Ok(None))
            {
                self.store.request.borrow_mut().take();
                self.store.internal_navigation_request.set(false);
            }
        }
        result
    }
    fn navigate_inner(
        &mut self,
        redo: bool,
        accepted: Option<&NavigationPreview>,
    ) -> Result<SaveResult> {
        let command = if redo { "redo" } else { "undo" };
        self.authorize_command(command)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.require_writable()?;
        if self.store.request.borrow().is_none() {
            self.request(
                command,
                Uuid::new_v4(),
                &serde_json::json!({"navigation":command}),
            )?;
            self.store.internal_navigation_request.set(true);
        }
        if self
            .store
            .request
            .borrow()
            .as_ref()
            .is_some_and(|r| r.command != command)
        {
            return Err(Error::RequestMismatch);
        }
        let live = self.store.view(self.view.id)?;
        if live.version != self.view.version {
            return Err(Error::StaleView);
        }
        if self.view.kind == ViewKind::Owner {
            if self.store.state()?.head_version != self.view.version {
                return Err(Error::StaleView);
            }
        } else {
            let s = self.store.session(
                self.view
                    .work_name
                    .as_deref()
                    .ok_or(Error::InvalidLocator)?,
            )?;
            if s.version != self.view.version {
                return Err(Error::StaleView);
            }
            if s.status != SessionStatus::Active {
                return Err(Error::Conflicted);
            }
        }
        let inputs = self.navigation_inputs()?;
        let progress = self.store.request_progress()?;
        let mut capture = None;
        if let Some(p) = progress {
            if !matches!(p.action.as_str(), "save" | "save_work")
                || p.base_state != Some(inputs.original)
            {
                return Err(Error::RecoveryPending);
            }
            let id = p.resulting_state.ok_or(Error::RecoveryPending)?;
            let policy = self.view_policy()?;
            let captured = policy.without_dropped(project(
                &self.store.snapshot_manifest(id)?,
                &policy,
                &self.project.owner,
                &self.view.principal,
            ));
            if captured != inputs.scan.manifest {
                return Err(Error::RecoveryPending);
            }
            capture = Some(id);
        }
        let planned = self.navigation_step(&inputs, redo)?;
        if let Some(a) = accepted
            && *a != preview(&inputs, &planned, redo)?
        {
            return Err(Error::StaleView);
        }
        let NavigationInputs {
            original,
            mut nav,
            scan,
            ..
        } = inputs;
        let NavigationStep {
            mut step,
            scoped_dirty,
            ..
        } = planned;
        if !redo && scoped_dirty {
            let id = match capture {
                Some(id) => id,
                None => self.capture_navigation(&scan, original)?,
            };
            step.work_after = Some(self.store.snapshot(id)?.manifest);
            if step.unsaved {
                step.after = id;
            }
        }
        let target = if redo && !step.unsaved {
            step.after
        } else {
            step.before
        };
        let work = if redo {
            match &step.work_after {
                Some(m) => self.store.manifest(m)?,
                None => self.store.snapshot_manifest(step.after)?,
            }
        } else {
            self.store.snapshot_manifest(step.before)?
        };
        if redo {
            nav.future.pop();
            if !step.unsaved {
                nav.past.push(step.clone());
            }
        } else {
            if !step.unsaved {
                nav.past.pop();
            }
            nav.future.push(step.clone());
        }
        self.apply_navigation(target, &work, step.paths.as_deref(), nav, scan, redo)
    }
}

impl Context {
    pub(super) fn navigation_inputs(&self) -> Result<NavigationInputs> {
        let original = self.navigation_head()?;
        let nav = self.navigation_history(original)?;
        let scan = self.scan_view_mutation_readonly()?;
        let saved = self.current_projected_manifest()?;
        let dirty = changed_paths(&saved, &scan.manifest);
        if self.view.kind == ViewKind::Work {
            let policy = self.view_policy()?;
            let known: std::collections::HashSet<&str> =
                saved.entries.iter().map(|e| e.path.as_str()).collect();
            for path in &dirty {
                crate::namespace_authorization::require_change(
                    &policy,
                    &self.project.owner,
                    &self.view.principal,
                    &saved,
                    path,
                    !known.contains(path.as_str()),
                )?;
            }
        }
        Ok(NavigationInputs {
            original,
            nav,
            scan,
            dirty,
        })
    }

    pub(super) fn navigation_step(
        &self,
        inputs: &NavigationInputs,
        redo: bool,
    ) -> Result<NavigationStep> {
        let NavigationInputs {
            original,
            nav,
            scan,
            dirty,
        } = inputs;
        let original = *original;
        let step = if redo {
            nav.future.last().cloned().ok_or(Error::NoRedo)?
        } else if nav.past.last().is_some_and(|s| s.paths.is_some()) {
            nav.past.last().cloned().ok_or(Error::NoEarlierChange)?
        } else if !dirty.is_empty() {
            Step {
                before: original,
                after: original,
                paths: None,
                work_after: None,
                unsaved: true,
            }
        } else {
            nav.past.last().cloned().ok_or(Error::NoEarlierChange)?
        };
        let scoped_dirty = dirty.iter().any(|p| {
            step.paths
                .as_ref()
                .is_none_or(|paths| paths.iter().any(|s| crate::path::rule_covers(s, p)))
        });
        if redo && scoped_dirty {
            return Err(Error::UnsavedChanges);
        }
        let preview_target = if redo && !step.unsaved {
            step.after
        } else {
            step.before
        };
        let target_manifest = self.store.snapshot_manifest(preview_target)?;
        let work_manifest = if redo {
            match &step.work_after {
                Some(m) => self.store.manifest(m)?,
                None => self.store.snapshot_manifest(step.after)?,
            }
        } else {
            target_manifest
        };
        let policy = self.view_policy()?;
        let desired = super::navigation_apply::replace(
            &scan.manifest,
            &policy.without_dropped(project(
                &work_manifest,
                &policy,
                &self.project.owner,
                &self.view.principal,
            )),
            step.paths.as_deref(),
        );
        crate::path::validate_live_manifest(&desired)?;
        self.precheck_materialization(&scan.manifest, &desired)?;
        Ok(NavigationStep {
            step,
            scoped_dirty,
            desired,
        })
    }
}
