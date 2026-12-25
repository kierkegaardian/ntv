//! Owner review decisions and reading attached evidence. Accepting is
//! `combine` itself. Sending back records a note and changes nothing else;
//! discarding closes the work. Neither removes a save, an object or a
//! directory: each appends one operation record.
use super::review::{ReviewItem, ReviewNote};
use super::*;
use crate::model::{Evidence, ReviewDecision, ReviewRecord};

enum Wanted {
    Sequence(u64),
    Entry(u64),
}

/// Longest review note (bytes).
pub const MAX_NOTE: usize = 4096;

/// A review note as recorded (send-back requires one).
pub fn check_note(note: &str, required: bool) -> Result<String> {
    let note = note.trim();
    if required && note.is_empty() {
        return Err(Error::Message(
            "say what to change: --note \"what to fix\"".into(),
        ));
    }
    if note.len() > MAX_NOTE || note.contains('\0') {
        return Err(Error::Message(format!(
            "a review note is at most {MAX_NOTE} bytes of text"
        )));
    }
    Ok(note.to_owned())
}

impl Context {
    fn review_evidence(
        &self,
        name: &str,
        decision: ReviewDecision,
        note: String,
    ) -> Result<Evidence> {
        Ok(Evidence {
            review: Some(ReviewRecord {
                work: name.to_owned(),
                assignment: self.store.session(name)?.id,
                decision,
                note,
            }),
            ..Default::default()
        })
    }

    /// Send work back with a note. The work, its saves and its directory
    /// stay as they are; its agent sees the note in status, work show and
    /// review, and may keep saving.
    pub fn send_back(&self, name: &str, note: &str) -> Result<()> {
        self.authorize_command("send-back")?;
        self.require_owner()?;
        self.require_writable()?;
        let note = check_note(note, true)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        self.review_decidable(name, ReviewDecision::SendBack)?;
        let state = self.store.state()?;
        let evidence = self.review_evidence(name, ReviewDecision::SendBack, note)?;
        *self.store.request_data.borrow_mut() =
            Some(serde_json::json!({"work":{"name":name,"state":"sent_back"}}));
        let (resulting_state, required_files) = self.install_recorded_operation(
            &state,
            &self.project.owner,
            "send-back",
            &format!("sent work `{name}` back for changes"),
            Vec::new(),
            Some(evidence),
            Vec::new(),
        )?;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files,
            updates: Vec::new(),
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })
    }

    /// Discard work: close it, recording the decision. Its saves stay in
    /// history (readable and restorable by save number) and its directory
    /// is kept.
    pub fn discard(&self, name: &str, note: &str) -> Result<()> {
        self.authorize_command("discard")?;
        self.require_owner()?;
        self.require_writable()?;
        let note = check_note(note, false)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let item = self.review_decidable(name, ReviewDecision::Discard)?;
        let evidence = self.review_evidence(name, ReviewDecision::Discard, note)?;
        *self.store.request_data.borrow_mut() = Some(serde_json::json!({"work":{"name":name,
            "state":"discarded","last_save":item.last_save_number}}));
        self.close_locked(
            name,
            "discard",
            &format!("discarded work `{name}`; its saves stay in history"),
            Some(evidence),
        )
    }

    /// The bytes of an attachment this view may see: the newest one named
    /// `file` among `work`'s saves (default: this directory's own), or on
    /// save `save`. Anything else, including attachments this view may not
    /// see, is simply unavailable.
    pub fn attachment(
        &self,
        file: &str,
        work: Option<&str>,
        save: Option<&str>,
        reference: Option<u64>,
    ) -> Result<Vec<u8>> {
        self.authorize_command("review")?;
        self.review_format()?;
        let session = match (work, &self.view.work_name) {
            (Some(name), _) => Some(self.visible_session(name)?),
            (None, Some(own)) => Some(self.visible_session(own)?),
            (None, None) => None,
        };
        let ops = match &session {
            Some(s) => self.work_operations(s)?,
            None => self.all_operations()?,
        };
        if let Some(k) = reference {
            // The k-th attachment `review` lists for this work.
            let s = session.ok_or_else(|| {
                Error::Message("--ref names an attachment of a work: add --work NAME".into())
            })?;
            let policy = self.view_policy()?;
            let a = super::review_evidence::listed(&ops, &s, &policy, self)
                .into_iter()
                .nth(k.checked_sub(1).ok_or(Error::Unavailable)? as usize)
                .filter(|a| a.name == file)
                .ok_or(Error::Unavailable)?;
            return self.attachment_bytes(a);
        }
        let numbers = self.save_numbers()?;
        // `#N` names a history entry (unchanged saves included); anything
        // else a save, as everywhere.
        let digits = save.map(|s| s.trim().trim_start_matches('#'));
        let wanted = match (save, digits) {
            (Some(_), Some(d)) if !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) => {
                Some(Wanted::Entry(d.parse().map_err(|_| Error::Unavailable)?))
            }
            (Some(s), _) => Some(Wanted::Sequence(
                self.store.snapshot(self.resolve_state(s)?)?.sequence,
            )),
            _ => None,
        };
        let policy = self.view_policy()?;
        for op in ops.iter().rev() {
            let matches = match wanted {
                None => true,
                Some(Wanted::Sequence(n)) => op.sequence == n,
                Some(Wanted::Entry(n)) => super::review::entry_number(&numbers, op) == Some(n),
            };
            if !matches {
                continue;
            }

            let Some(e) = &op.evidence else { continue };
            if let Some(a) = e
                .attachments
                .iter()
                .find(|a| a.name == file && self.attachment_visible(&policy, a))
            {
                return self.attachment_bytes(a);
            }
        }
        Err(Error::Unavailable)
    }

    /// In a work directory: the note the work was sent back with, while it
    /// waits for a new save.
    pub fn review_notice(&self) -> Result<Option<ReviewNote>> {
        let Some(name) = self.view.work_name.clone() else {
            return Ok(None);
        };
        let item = match self.review_item(&name, false) {
            Ok(item) => item,
            Err(Error::OperationDenied | Error::UpgradeRequired) => return Ok(None),
            Err(e) => return Err(e),
        };
        Ok(if item.sent_back {
            item.notes.last().cloned()
        } else {
            None
        })
    }

    /// `conflicted`: decided conflicts (no send-back until combined).
    pub(super) fn review_next(&self, item: &ReviewItem, conflicted: bool) -> String {
        let name = &item.name;
        let owner = self.is_owner();
        match item.state {
            "awaiting_save" if owner => "waiting for the first save in the work".into(),
            "awaiting_save" if self.authorize_command("save").is_ok() => {
                "edit the files here, then ntv save \"what you did\"".into()
            }
            "awaiting_save" => "nothing is saved here yet; this access cannot save".into(),
            "ready" if owner && conflicted => {
                format!("ntv review accept {name} (or ntv review discard {name})")
            }
            "ready" if owner => format!(
                "ntv review accept {name} (or ntv review send-back {name} --note TEXT, or ntv review discard {name})"
            ),
            "ready" | "no_changes" if !owner => "wait for the owner to review it".into(),
            "no_changes" => format!("no saved file changes; ntv review discard {name} if unwanted"),
            "sent_back" if owner => "waiting for a new save in the work".into(),
            "sent_back" => "address the note, then save: ntv save \"what changed\"".into(),
            "conflicts" => {
                format!("decide each conflict: ntv work show {name}, then ntv work resolve")
            }
            "refresh_needed" if owner => format!("ntv work refresh {name}"),
            "refresh_needed" => format!("ask the owner to update it: ntv work refresh {name}"),
            "decision_needed" => format!("ntv work handoff inspect {name}"),
            _ => "nothing to decide".into(),
        }
    }
}

impl Context {
    /// Changed files of a work as `ntv diff --work` compares them.
    pub(super) fn work_changes(&self, s: &Session, policy: &Policy) -> Result<Vec<Change>> {
        let owner = &self.project.owner;
        let principal = &self.view.principal;
        let before = project(
            &self.store.snapshot_manifest(s.base_snapshot)?,
            policy,
            owner,
            principal,
        );
        let after = project(
            &self.store.snapshot_manifest(s.current_snapshot)?,
            policy,
            owner,
            principal,
        );
        Ok(classify_changes(&before, &after)
            .into_iter()
            .map(|(path, kind)| Change { path, kind })
            .collect())
    }

    /// Save numbers as this view's history shows them: `None` for the
    /// owner (every save is its own sequence number).
    pub(super) fn save_numbers(&self) -> Result<super::review::Numbers> {
        if self.is_owner() {
            return Ok(None);
        }
        let history = match self.history() {
            Ok(h) => h,
            Err(Error::OperationDenied) => Vec::new(),
            Err(e) => return Err(e),
        };
        Ok(Some(
            history
                .iter()
                .enumerate()
                .map(|(i, e)| (e.sequence, i as u64 + 1))
                .collect(),
        ))
    }
}
