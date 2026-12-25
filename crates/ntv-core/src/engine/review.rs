//! `ntv review`: finished work with what a reviewer needs to decide it:
//! intent, author labels, files, the latest reported check, conflicts,
//! attached evidence and earlier review notes. Read-only. A work view sees
//! only its own work, and only attachments whose project path it may read.
use super::*;
use serde::Serialize;

/// Who did the work, as NTV recorded it. Labels, not verified identity.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Author {
    pub name: String,
    pub kind: &'static str,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub executor: Option<String>,
    pub client: Option<String>,
    pub program: Option<String>,
    pub verified: bool,
}

/// The newest check result reported with attached evidence.
#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    pub status: &'static str,
    pub save: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvidenceFile {
    /// The save it came with (null for an unchanged save).
    pub save: Option<u64>,
    /// Its history entry number (`review attachment --save #N`), saves and
    /// unchanged saves alike; null where this view's history omits it.
    pub entry: Option<u64>,
    /// Its position in this list (`review attachment FILE --ref N`), always
    /// set, also where the view's history omits the save.
    #[serde(rename = "ref")]
    pub reference: u64,
    pub name: String,
    pub size: u64,
    pub check: Option<&'static str>,
    pub time: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewNote {
    pub decision: &'static str,
    pub note: String,
    pub time: String,
    pub by: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewItem {
    pub name: String,
    pub intent: String,
    pub state: &'static str,
    pub author: Author,
    pub files: Vec<Change>,
    pub saves: usize,
    pub last_save: Option<String>,
    /// The work's newest save, by the number this view uses.
    pub last_save_number: Option<u64>,
    pub test: CheckReport,
    pub conflicts: Vec<String>,
    pub attachments: Vec<EvidenceFile>,
    pub notes: Vec<ReviewNote>,
    /// The newest decision sent it back and its agent has not saved since
    /// (whatever else `state` reports, such as a needed refresh).
    pub sent_back: bool,
    pub next_action: String,
}

pub(super) use super::review_evidence::{Numbers, entry_number, review_of, sent_back};

impl Context {
    /// Open work (or every work with `all`) this view may review.
    pub fn review_queue(&self, all: bool) -> Result<Vec<ReviewItem>> {
        self.authorize_command("review")?;
        self.review_format()?;
        let mut sessions = Vec::new();
        for w in self.works()? {
            if all || matches!(w.status, SessionStatus::Active | SessionStatus::Conflicted) {
                sessions.push(self.visible_session(&w.name)?);
            }
        }
        let numbers = self.save_numbers()?;
        let ops = self.operations_by_work(&sessions)?;
        sessions
            .iter()
            .zip(ops)
            .map(|(s, ops)| self.build_item(s, ops, &numbers))
            .collect()
    }

    /// One work this view may see, as `review` lists it.
    pub fn review_item(&self, name: &str, _detail: bool) -> Result<ReviewItem> {
        self.authorize_command("review")?;
        self.review_format()?;
        let s = self.visible_session(name)?;
        let ops = self.work_operations(&s)?;
        self.build_item(&s, ops, &self.save_numbers()?)
    }

    fn build_item(
        &self,
        s: &Session,
        ops: Vec<Operation>,
        numbers: &Numbers,
    ) -> Result<ReviewItem> {
        let name = s.name.as_str();
        let info = self.inspect(name)?;
        let policy = self.view_policy()?;
        let entry = |op: &Operation| entry_number(numbers, op);
        let number = |op: &Operation| {
            let saved = op.resulting_state.is_some() && op.resulting_state != op.base_state;
            entry(op).filter(|_| saved)
        };
        // What this view may know of: decisions, others' records, the
        // records its history shows, and those with an attachment it may see.
        let shown = |op: &Operation| {
            numbers.is_none()
                || review_of(op).is_some()
                || op.actor != s.principal
                || entry(op).is_some()
                || op.evidence.as_ref().is_some_and(|e| {
                    e.attachments
                        .iter()
                        .any(|a| self.attachment_visible(&policy, a))
                })
        };
        let known: Vec<Operation> = ops.iter().filter(|op| shown(op)).cloned().collect();
        let mut author = Author {
            name: s.principal.clone(),
            kind: match self.store.policy()?.principals.get(&s.principal) {
                Some(p) if p.kind == PrincipalKind::Human => "human",
                _ => "agent",
            },
            ..Default::default()
        };
        if let Some(id) = info.session_id {
            let identity = self.store.execution(id)?.identity;
            author.model = identity.model;
            author.provider = identity.provider;
            author.executor = identity.executor;
        }
        let mut item = ReviewItem {
            name: s.name.clone(),
            intent: s.intent.clone(),
            state: "ready",
            author,
            files: self.work_changes(s, &policy)?,
            saves: 0,
            last_save: None,
            last_save_number: None,
            test: CheckReport {
                status: "not_recorded",
                save: None,
            },
            conflicts: self
                .conflicts(name)?
                .into_iter()
                .filter(|c| !c.resolved)
                .map(|c| c.path)
                .collect(),
            attachments: Vec::new(),
            notes: Vec::new(),
            sent_back: matches!(s.status, SessionStatus::Active | SessionStatus::Conflicted)
                && sent_back(&known, s),
            next_action: String::new(),
        };
        let mut recorded = crate::authorization::AuditIdentity::default();
        for op in &ops {
            if let Some(r) = review_of(op) {
                if r.assignment != s.id {
                    continue;
                }
                item.notes.push(ReviewNote {
                    decision: r.decision.label(),
                    note: r.note.clone(),
                    time: op.time.clone(),
                    by: op.actor.clone(),
                });
                continue;
            }
            if op.actor != s.principal {
                continue;
            }
            if !shown(op) {
                continue;
            }
            // An unchanged save counts when it recorded evidence.
            if crate::evidence::is_save(&op.action)
                && (op.action != "save_receipt" || op.evidence.is_some())
            {
                item.saves += 1;
                item.last_save = Some(op.time.clone());
            }
            if let Some(n) = number(op).filter(|_| crate::evidence::is_save(&op.action)) {
                item.last_save_number = Some(n);
            }
            if let Some(a) = op.attribution.as_ref().map(|a| &a.identity) {
                for (have, value) in [
                    (&mut recorded.model, &a.model),
                    (&mut recorded.provider, &a.provider),
                    (&mut recorded.executor, &a.executor),
                ] {
                    if value.is_some() {
                        *have = value.clone();
                    }
                }
            }
            let Some(e) = op
                .evidence
                .as_ref()
                .filter(|_| crate::evidence::is_save(&op.action))
            else {
                continue;
            };
            self.collect_evidence(&mut item, e, op, (number(op), entry(op)), &policy);
        }
        // Without current access, the labels its saves recorded.
        for (have, value) in [
            (&mut item.author.model, recorded.model),
            (&mut item.author.provider, recorded.provider),
            (&mut item.author.executor, recorded.executor),
        ] {
            if have.is_none() {
                *have = value;
            }
        }
        item.state = match s.status {
            _ if info.pending_handoff.is_some() => "decision_needed",
            // Every conflict decided: what is left is a refresh or acceptance.
            SessionStatus::Conflicted if !item.conflicts.is_empty() => "conflicts",
            SessionStatus::Conflicted if info.refresh_required => "refresh_needed",
            SessionStatus::Conflicted => "ready",
            SessionStatus::Combined => "accepted",
            SessionStatus::Closed
                if item.notes.last().is_some_and(|n| n.decision == "discarded") =>
            {
                "discarded"
            }
            SessionStatus::Closed => "closed",
            SessionStatus::Active if info.refresh_required => "refresh_needed",
            SessionStatus::Active if item.sent_back => "sent_back",
            SessionStatus::Active if item.saves == 0 && item.files.is_empty() => "awaiting_save",
            SessionStatus::Active if item.files.is_empty() => "no_changes",
            SessionStatus::Active => "ready",
        };
        item.next_action = self.review_next(&item, s.status == SessionStatus::Conflicted);
        Ok(item)
    }
}
