//! Store side of save evidence: the evidence a save in progress records,
//! its content objects, and the checks `verify` makes of recorded evidence.
use crate::model::{Attachment, Evidence, Operation};
use crate::store::Store;
use crate::{Error, Result};
use std::collections::BTreeSet;

/// Most attachments on one save.
pub const MAX_ATTACHMENTS: usize = 16;
/// Largest attachment (bytes).
pub const MAX_ATTACHMENT_BYTES: u64 = 16 * 1024 * 1024;
/// Most attachment bytes on one save.
pub const MAX_ATTACHMENTS_BYTES: u64 = 64 * 1024 * 1024;
/// Longest label (attachment name, client, program), in bytes.
pub const MAX_LABEL: usize = 255;

/// Evidence for the save in progress, with the attachment bytes to store.
pub(crate) struct Pending {
    pub evidence: Evidence,
    pub blobs: Vec<(String, Vec<u8>)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PinRecord {
    format: u32,
    operation: u64,
    objects: Vec<String>,
}

fn pins_path(sequence: u64) -> String {
    format!("recovery/evidence-pins-{sequence:020}.json")
}

/// The actions a save records (owner, work, unchanged).
pub fn is_save(action: &str) -> bool {
    matches!(action, "save" | "save_work" | "save_receipt")
}

/// A label as recorded: control characters removed, at most `MAX_LABEL` bytes.
pub fn label(value: &str) -> Option<String> {
    let mut text: String = value.chars().filter(|c| !c.is_control()).collect();
    text = text.trim().to_owned();
    while text.len() > MAX_LABEL {
        text.pop();
    }
    (!text.is_empty()).then_some(text)
}

/// An attachment name as recorded: its project path (`tied`) or a file
/// name; no control character, at most 4096 bytes. Checked when attaching
/// and by verify alike.
pub fn valid_name(name: &str, tied: bool) -> bool {
    let shape = if tied {
        crate::path::is_canonical_relative(name)
    } else {
        crate::path::validate_component(name).is_ok() && !name.contains('/')
    };
    shape && name.len() <= 4096 && !name.chars().any(char::is_control)
}

fn valid_attachment(a: &Attachment) -> bool {
    valid_name(&a.name, a.path.is_some())
        && a.path.as_ref().is_none_or(|p| *p == a.name)
        && a.blob.len() == 64
        && a.blob
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The pin record (path and bytes) operation `sequence` needs for
/// `evidence`, or `None` without attachments (see `Store::install_pins`).
pub(crate) fn pin_record(sequence: u64, evidence: &Evidence) -> Result<Option<(String, Vec<u8>)>> {
    if evidence.attachments.is_empty() {
        return Ok(None);
    }
    let record = PinRecord {
        format: 1,
        operation: sequence,
        objects: evidence
            .attachments
            .iter()
            .map(|a| a.blob.clone())
            .collect(),
    };
    Ok(Some((
        pins_path(sequence),
        serde_json::to_vec_pretty(&record)?,
    )))
}

impl Store {
    /// Take the pending evidence for the operation being written: store its
    /// attachment objects (listed as transaction prerequisites) and return
    /// what the operation records. `None` when nothing is pending.
    pub(crate) fn take_evidence(
        &self,
        sequence: u64,
        required: &mut Vec<String>,
    ) -> Result<Option<Evidence>> {
        let Some(pending) = self.pending_evidence.borrow_mut().take() else {
            return Ok(None);
        };
        for (digest, bytes) in &pending.blobs {
            required.push(self.install_blob(digest, bytes)?);
        }
        required.extend(self.install_pins(sequence, &pending.evidence)?);
        Ok((!pending.evidence.is_empty()).then_some(pending.evidence))
    }

    /// `recovery/evidence-pins-N.json`: the attachment objects of operation
    /// N. Releases that predate evidence (0.6.8) keep every object named in
    /// a `recovery` record out of history archiving, so their archive runs
    /// never move or delete attachment bytes.
    fn install_pins(&self, sequence: u64, evidence: &Evidence) -> Result<Option<String>> {
        let Some((relative, bytes)) = pin_record(sequence, evidence)? else {
            return Ok(None);
        };
        crate::fsutil::atomic_write(&self.root.join(&relative), &bytes, 0o600)?;
        Ok(Some(relative))
    }

    /// Recorded evidence is well formed and every attachment is present,
    /// intact and of its recorded size. Adds the attachment objects to `blobs`.
    pub(crate) fn verify_evidence(
        &self,
        op: &Operation,
        blobs: &mut BTreeSet<String>,
    ) -> Result<()> {
        self.check_evidence(op)?;
        let Some(evidence) = &op.evidence else {
            return Ok(());
        };
        for a in &evidence.attachments {
            if self.verified_blob_size(&a.blob)? != a.size {
                return Err(Error::Integrity("attachment size mismatch".into()));
            }
            blobs.insert(a.blob.clone());
        }
        if !evidence.attachments.is_empty() {
            let pins: PinRecord = self
                .read_json(pins_path(op.sequence))
                .map_err(|_| Error::Integrity("attachment pin record is missing".into()))?;
            // Exactly what `install_pins` writes.
            let expected: Vec<_> = evidence.attachments.iter().map(|a| &a.blob).collect();
            if pins.format != 1
                || pins.operation != op.sequence
                || pins.objects.iter().collect::<Vec<_>>() != expected
            {
                return Err(Error::Integrity("attachment pin record is invalid".into()));
            }
        }
        Ok(())
    }

    /// The record checks of `verify_evidence` that need no content: run on
    /// every evidence record any command reads, so a record no NTV writer
    /// makes (in a store a release without these checks restored) fails
    /// closed before its paths meet policy or its note reaches any work.
    pub(crate) fn check_evidence(&self, op: &Operation) -> Result<()> {
        if chrono::DateTime::parse_from_rfc3339(&op.time).is_err() {
            return Err(Error::Integrity("invalid history timestamp".into()));
        }
        let Some(evidence) = &op.evidence else {
            return Ok(());
        };
        // Saves carry attachments and labels; review decisions carry a
        // decision only; an empty member is never written.
        let save_fields = !evidence.attachments.is_empty()
            || evidence.check.is_some()
            || evidence.client.is_some()
            || evidence.program.is_some();
        let fits = match &evidence.review {
            Some(_) => !save_fields,
            None => save_fields && is_save(&op.action),
        };
        // Labels exactly as the writer records them.
        let canonical = [&evidence.client, &evidence.program]
            .into_iter()
            .flatten()
            .all(|v| label(v).as_deref() == Some(v.as_str()));
        if !fits || !canonical {
            return Err(Error::Integrity("evidence on the wrong record".into()));
        }
        let mut names = BTreeSet::new();
        if evidence.attachments.len() > MAX_ATTACHMENTS {
            return Err(Error::Integrity("too many attachments on one save".into()));
        }
        if evidence.check.is_some() && evidence.attachments.is_empty() {
            return Err(Error::Integrity("check result without evidence".into()));
        }
        let mut total = 0_u64;
        for a in &evidence.attachments {
            total = total.saturating_add(a.size);
            if !valid_attachment(a)
                || !names.insert(a.name.as_str())
                || a.size > MAX_ATTACHMENT_BYTES
                || total > MAX_ATTACHMENTS_BYTES
            {
                return Err(Error::Integrity("invalid attachment record".into()));
            }
        }
        if let Some(review) = &evidence.review {
            let owner = self.project()?.owner;
            let action = match review.decision {
                crate::model::ReviewDecision::SendBack => "send-back",
                crate::model::ReviewDecision::Discard => "discard",
                crate::model::ReviewDecision::Other => op.action.as_str(),
            };
            if matches!(
                review.decision,
                crate::model::ReviewDecision::SendBack | crate::model::ReviewDecision::Discard
            ) && crate::engine::check_note(
                &review.note,
                review.decision == crate::model::ReviewDecision::SendBack,
            )
            .ok()
                != Some(review.note.clone())
            {
                return Err(Error::Integrity("invalid review note".into()));
            }
            let named = self.session(&review.work).map(|s| s.id).ok();
            // Owners record decisions unattributed: one work per record.
            if named != Some(review.assignment)
                || op.actor != owner
                || op.action != action
                || op.attribution.is_some()
            {
                return Err(Error::Integrity("invalid review decision record".into()));
            }
        }
        Ok(())
    }

    /// Every piece of work has its own identity (review records and
    /// attribution name work by it).
    pub(crate) fn verify_unique_work(&self) -> Result<()> {
        let dir = self.root.join("sessions");
        if !self.has_path(&dir)? {
            return Ok(());
        }
        let mut seen = BTreeSet::new();
        for path in self.data_files(&dir, false)? {
            if path
                .file_name()
                .and_then(|p| p.to_str())
                .is_some_and(|p| p.starts_with(".ntv-tmp-"))
            {
                continue;
            }
            let s: crate::model::Session = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if !seen.insert(s.id) {
                return Err(Error::Integrity(
                    "two pieces of work share an identity".into(),
                ));
            }
        }
        Ok(())
    }

    /// Every object an attachment refers to (kept by history archiving).
    pub(crate) fn attachment_blobs(&self) -> Result<BTreeSet<String>> {
        let mut result = BTreeSet::new();
        for path in self.data_files(&self.root.join("operations"), false)? {
            if path
                .file_name()
                .and_then(|p| p.to_str())
                .is_some_and(|p| p.starts_with(".ntv-tmp-"))
            {
                continue;
            }
            let op: Operation = serde_json::from_slice(&self.read_bytes(&path)?)?;
            if let Some(evidence) = op.evidence {
                result.extend(evidence.attachments.into_iter().map(|a| a.blob));
            }
        }
        Ok(result)
    }
}
