//! Checks a review decision passes before anything is shown, asked or
//! written (preview, the question and `--yes` alike).
use super::review::ReviewItem;
use super::*;
use crate::model::ReviewDecision;

impl Context {
    /// Decide-time checks shared by preview and the change itself.
    pub fn review_decidable(&self, name: &str, decision: ReviewDecision) -> Result<ReviewItem> {
        self.require_owner()?;
        let item = self.review_item(name, false)?;
        // Conflicted work cannot save until it is combined, so it is never
        // sent back, decided or not.
        let conflicted = self.store.session(name)?.status == SessionStatus::Conflicted;
        let refused = match (decision, item.state) {
            (ReviewDecision::SendBack, _) if conflicted => {
                Some("it has conflicts: decide them and accept, or discard it")
            }
            (_, "accepted") => Some("this work was already accepted (combined)"),
            (_, "closed" | "discarded") => Some("this work is already closed"),
            (_, "decision_needed") => {
                Some("decide its access replacement first: ntv work handoff inspect")
            }
            (ReviewDecision::SendBack, "conflicts") => {
                Some("it has conflicts to decide first: ntv work show, then ntv work resolve")
            }
            _ => None,
        };
        match refused {
            Some(why) => Err(Error::Message(why.into())),
            None => Ok(item),
        }
    }

    /// Accept's checks, before anything is shown, asked or written: those
    /// of every decision, and no refresh pending (combine would refuse it,
    /// possibly after a safety save).
    pub fn review_acceptable(&self, name: &str) -> Result<ReviewItem> {
        let item = self.review_decidable(name, ReviewDecision::Discard)?;
        let task = self.store.session(name)?;
        self.store.require_refreshed_history(&task)?;
        if item.state == "refresh_needed" {
            return Err(Error::RefreshRequired);
        }
        if task.status == SessionStatus::Conflicted {
            let set: ConflictSet = self.store.read_json(format!("conflicts/{name}.json"))?;
            if set.project_snapshot != self.store.state()?.head {
                return Err(Error::StaleWork);
            }
        }
        // Accept shows exactly what it will do: with unsaved edits here,
        // combine would first save them and merge against that, so they
        // must be saved (or undone) first. (`work combine` still saves them
        // automatically.)
        let current = self.store.snapshot_manifest(self.store.state()?.head)?;
        if !changed_paths(&current, &self.scan_view_readonly()?.manifest).is_empty() {
            return Err(Error::Message(
                "you have unsaved changes here; save or undo them first, then accept".into(),
            ));
        }
        Ok(item)
    }

    /// What accepting would do to the project's files, computed as
    /// `combine` merges (decided conflicts included), writing nothing:
    /// (changes to the current files, paths that would conflict).
    pub fn accept_plan(&self, name: &str) -> Result<(Vec<Change>, Vec<String>)> {
        self.require_owner()?;
        let s = self.store.session(name)?;
        let head = self.store.state()?.head;
        let current = self.store.snapshot_manifest(head)?;
        self.store.plan_only.set(true);
        let planned = self.merged_with(&s);
        self.store.plan_only.set(false);
        let (merged, conflicts) = planned?;
        if !conflicts.is_empty() {
            return Ok((Vec::new(), conflicts.into_iter().map(|c| c.path).collect()));
        }
        let changes = classify_changes(&current, &merged)
            .into_iter()
            .map(|(path, kind)| Change { path, kind })
            .collect();
        Ok((changes, Vec::new()))
    }
}
