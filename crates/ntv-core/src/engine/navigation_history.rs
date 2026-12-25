use super::*;
use crate::navigation::{Navigation, Step};

impl Context {
    pub(super) fn navigation_head(&self) -> Result<Uuid> {
        Ok(match self.view.kind {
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
        })
    }
    pub(super) fn navigation_history(&self, head: Uuid) -> Result<Navigation> {
        let boundary = if self.view.kind == ViewKind::Work {
            let s = self.store.session(
                self.view
                    .work_name
                    .as_deref()
                    .ok_or(Error::InvalidLocator)?,
            )?;
            Some(s.undo_boundary.unwrap_or(s.base_snapshot))
        } else {
            None
        };
        let policy = self.view_policy()?;
        let dropped = |path: &str| self.is_owner() && policy.dropped(path);
        let mut cursor = head;
        let mut later = Vec::new();
        let mut nav = None;
        // The walk stops at the window: older changes stay in history but
        // leave the undo window, rather than failing every later undo.
        for _ in 0..2 * crate::navigation::STEPS {
            if later.len() >= crate::navigation::STEPS {
                nav = Some(Navigation::empty(cursor));
                break;
            }
            if Some(cursor) == boundary {
                nav = Some(Navigation::empty(cursor));
                break;
            }
            let snap = self.store.snapshot(cursor)?;
            if let Some(found) = self.store.navigation_record(&snap)? {
                nav = Some(found);
                break;
            }
            if matches!(
                snap.recovery_record,
                Some(crate::model::RecoveryRecordKind::SelectedPreparation)
            ) {
                self.store.require_selective_record(cursor)?;
                let record: super::selective_records::Pending = self
                    .store
                    .read_json(format!("recovery/selected-plan-{cursor}.json"))?;
                record.validate(&self.store, cursor)?;
            }
            let Some(parent) = snap.parent else {
                nav = Some(Navigation::empty(cursor));
                break;
            };
            let prior = self.store.snapshot(parent)?;
            let op: Operation = self
                .store
                .read_json(format!("operations/{:020}.json", snap.sequence))?;
            if prior.sequence >= snap.sequence
                || op.resulting_state != Some(cursor)
                || op.base_state != Some(parent)
            {
                return Err(Error::Integrity("invalid navigation ancestry".into()));
            }
            if matches!(op.action.as_str(), "undo" | "undo_work") {
                nav = Some(Navigation::empty(cursor));
                break;
            }
            if !matches!(
                snap.recovery_record,
                Some(crate::model::RecoveryRecordKind::SelectedPreparation)
            ) {
                let paths = if matches!(
                    snap.recovery_record,
                    Some(crate::model::RecoveryRecordKind::SelectedResult)
                ) {
                    self.store.require_selective_record(cursor)?;
                    let r: super::selective_records::SelectiveResult = self
                        .store
                        .read_json(format!("recovery/selected-result-{cursor}.json"))?;
                    r.validate(&self.store, cursor)?;
                    Some(r.paths)
                } else {
                    None
                };
                let changes = self
                    .store
                    .manifest_changes(&prior.manifest, &snap.manifest)?;
                // Undo brings nothing back that the project may not have any
                // more, so a save of only that is no step.
                if changes.iter().any(|path| !dropped(path)) {
                    later.push(Step {
                        before: parent,
                        after: cursor,
                        paths,
                        work_after: None,
                        unsaved: false,
                    });
                }
            }
            cursor = parent;
        }
        let mut nav = nav.unwrap_or_else(|| Navigation::empty(cursor));
        for step in later.into_iter().rev() {
            nav.past.push(step);
            nav.future.clear();
            nav.trim();
        }
        nav.head = head;
        Ok(nav)
    }
}
