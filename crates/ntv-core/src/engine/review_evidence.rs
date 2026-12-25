//! Evidence as `review` shows it: attachments a view may see, the newest
//! reported check, the labels saves recorded, and history entry numbers.
use super::review::{CheckReport, EvidenceFile, ReviewItem};
use super::*;
use crate::model::Evidence;

/// History entry numbers as this view shows them (operation sequence →
/// number); `None` for the owner, whose numbers are the sequences.
pub(super) type Numbers = Option<std::collections::HashMap<u64, u64>>;

impl Context {
    pub(super) fn collect_evidence(
        &self,
        item: &mut ReviewItem,
        e: &Evidence,
        op: &Operation,
        (save, entry): (Option<u64>, Option<u64>),
        policy: &Policy,
    ) {
        if e.client.is_some() {
            item.author.client = e.client.clone();
        }
        if e.program.is_some() {
            item.author.program = e.program.clone();
        }
        let visible: Vec<_> = e
            .attachments
            .iter()
            .filter(|a| self.attachment_visible(policy, a))
            .collect();
        // A check whose evidence this view may not see is not shown either.
        let all_visible = !visible.is_empty() && visible.len() == e.attachments.len();
        let check = e.check.filter(|_| all_visible).map(|c| c.label());
        if let Some(status) = check {
            item.test = CheckReport { status, save };
        }
        for a in visible {
            item.attachments.push(EvidenceFile {
                reference: item.attachments.len() as u64 + 1,
                save,
                entry,
                name: a.name.clone(),
                size: a.size,
                check,
                time: op.time.clone(),
            });
        }
    }
}

/// The number this view's history gives `op`.
pub(super) fn entry_number(numbers: &Numbers, op: &Operation) -> Option<u64> {
    match numbers {
        None => Some(op.sequence),
        Some(map) => map.get(&op.sequence).copied(),
    }
}

/// Whether the newest review decision about the work sent it back and its
/// agent has not saved since (`ops` oldest first). Other operations of the
/// agent, such as undo, do not answer it.
pub(super) fn sent_back(ops: &[Operation], s: &Session) -> bool {
    for op in ops.iter().rev() {
        match review_of(op) {
            Some(r) if r.assignment != s.id => {}
            Some(r) => return r.decision == crate::model::ReviewDecision::SendBack,
            None if op.actor == s.principal && crate::evidence::is_save(&op.action) => {
                return false;
            }
            None => {}
        }
    }
    false
}

/// The attachments `review` lists for work `s`, in its order: the agent's
/// operations, oldest first, each one's attachments this view may see.
pub(super) fn listed<'a>(
    ops: &'a [Operation],
    s: &Session,
    policy: &Policy,
    c: &Context,
) -> Vec<&'a crate::model::Attachment> {
    ops.iter()
        .filter(|op| review_of(op).is_none() && op.actor == s.principal)
        .filter(|op| crate::evidence::is_save(&op.action))
        .filter_map(|op| op.evidence.as_ref())
        .flat_map(|e| e.attachments.iter())
        .filter(|a| c.attachment_visible(policy, a))
        .collect()
}

impl Context {
    /// Published operations of each of `works`, oldest first: one pass over
    /// the operation records whatever the number of works.
    pub(super) fn operations_by_work(&self, works: &[Session]) -> Result<Vec<Vec<Operation>>> {
        let next = self.store.state()?.next_operation;
        let legacy = self.project.format < 3;
        let mut result = vec![Vec::new(); works.len()];
        if works.is_empty() {
            return Ok(result);
        }
        // Records name work by identity: refuse a store where two share one,
        // whichever of them this view may see.
        self.store.verify_unique_work()?;
        // Route each record by its assignment; only legacy unattributed
        // records are matched by principal.
        let mut by_id = std::collections::HashMap::new();
        let mut by_principal: std::collections::HashMap<&str, Vec<usize>> = Default::default();
        for (i, s) in works.iter().enumerate() {
            if by_id.insert(s.id, i).is_some() {
                return Err(Error::Integrity(
                    "two pieces of work share an identity".into(),
                ));
            }
            by_principal
                .entry(s.principal.as_str())
                .or_default()
                .push(i);
        }
        for sequence in 1..next {
            let op: Operation = self
                .store
                .read_json(format!("operations/{sequence:020}.json"))?;
            self.store.check_evidence(&op)?;
            let mut targets = Vec::new();
            // A review decision belongs to the work it names, only.
            let id = match review_of(&op) {
                Some(r) => Some(r.assignment),
                None => op.attribution.as_ref().map(|a| a.assignment_id),
            };
            targets.extend(id.and_then(|id| by_id.get(&id).copied()));
            if legacy && op.attribution.is_none() && review_of(&op).is_none() {
                targets.extend(by_principal.get(op.actor.as_str()).into_iter().flatten());
            }
            targets.sort_unstable();
            targets.dedup();
            // Every record review reads is audit data: its time must be valid.
            if !targets.is_empty() && chrono::DateTime::parse_from_rfc3339(&op.time).is_err() {
                return Err(Error::Integrity("invalid history timestamp".into()));
            }
            for i in targets {
                if of_work(&op, &works[i], legacy) {
                    result[i].push(op.clone());
                }
            }
        }
        Ok(result)
    }

    /// Before format 3 a work's records carry no identity, so its review
    /// cannot be told apart from other work of the same agent: work
    /// directories review after an upgrade only.
    pub(super) fn review_format(&self) -> Result<()> {
        if !self.is_owner() && self.project.format < 3 {
            return Err(Error::UpgradeRequired);
        }
        Ok(())
    }

    pub(super) fn work_operations(&self, s: &Session) -> Result<Vec<Operation>> {
        Ok(self
            .operations_by_work(std::slice::from_ref(s))?
            .pop()
            .unwrap_or_default())
    }

    pub(super) fn attachment_bytes(&self, a: &crate::model::Attachment) -> Result<Vec<u8>> {
        // Never more than an attachment may hold, whatever a record says.
        if a.size > crate::evidence::MAX_ATTACHMENT_BYTES
            || self.store.verified_blob_size(&a.blob)? != a.size
        {
            return Err(Error::Integrity("attachment size mismatch".into()));
        }
        self.store.blob(&a.blob)
    }

    pub(super) fn all_operations(&self) -> Result<Vec<Operation>> {
        let next = self.store.state()?.next_operation;
        (1..next)
            .map(|n| {
                let op: Operation = self.store.read_json(format!("operations/{n:020}.json"))?;
                self.store.check_evidence(&op)?;
                Ok(op)
            })
            .collect()
    }
}

/// Whether `op` belongs to the work `s`: made in it (attributed to its
/// assignment, or by its agent before attribution existed) or a review
/// decision about it.
pub(super) fn of_work(op: &Operation, s: &Session, legacy: bool) -> bool {
    match review_of(op) {
        Some(r) => r.assignment == s.id,
        None => {
            op.attribution
                .as_ref()
                .is_some_and(|a| a.assignment_id == s.id)
                || (legacy && op.attribution.is_none() && op.actor == s.principal)
        }
    }
}

pub(super) fn review_of(op: &Operation) -> Option<&crate::model::ReviewRecord> {
    op.evidence.as_ref().and_then(|e| e.review.as_ref())
}
