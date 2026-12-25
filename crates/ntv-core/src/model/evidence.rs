//! Evidence and review decisions recorded on operation records (0.6.9).
//!
//! Additive and optional: operation records are immutable, and releases that
//! predate this field read, verify, back up and restore the records without
//! it (unknown members are ignored and records are copied byte for byte).
//! Attachment bytes are ordinary content objects.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Evidence {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// The check result the saver reported with its attachments (a label).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckResult>,
    /// MCP client name and version as the client stated them (a label).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// The program `ntv work run` started before this save (a label).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewRecord>,
}

impl Evidence {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// One attached file. `path`: the project path it was attached from, whose
/// read permission governs it; without one it is visible to the owner only.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub blob: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckResult {
    Passed,
    Failed,
    /// A value from a later release.
    #[serde(other)]
    Other,
}

impl CheckResult {
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Other => "unknown",
        }
    }
}

/// An owner's review decision about one piece of work.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewRecord {
    pub work: String,
    pub assignment: Uuid,
    pub decision: ReviewDecision,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    SendBack,
    Discard,
    /// A value from a later release.
    #[serde(other)]
    Other,
}

impl ReviewDecision {
    pub fn label(self) -> &'static str {
        match self {
            Self::SendBack => "sent_back",
            Self::Discard => "discarded",
            Self::Other => "other",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Operation;

    fn operation(evidence: Option<Evidence>) -> Operation {
        Operation {
            combined: None,
            message: None,
            navigation: None,
            evidence,
            attribution: None,
            format: 1,
            sequence: 7,
            actor: "owner".into(),
            action: "save".into(),
            intent: "x".into(),
            time: "2026-10-19T00:00:00.000Z".into(),
            affected_paths: vec!["a".into()],
            base_state: None,
            resulting_state: None,
        }
    }

    #[test]
    fn records_without_evidence_are_byte_identical_to_earlier_releases() {
        let bytes = serde_json::to_vec_pretty(&operation(None)).unwrap();
        assert!(!String::from_utf8(bytes).unwrap().contains("evidence"));
        let empty = serde_json::to_value(Evidence::default()).unwrap();
        assert_eq!(empty, serde_json::json!({}));
    }

    #[test]
    fn evidence_round_trips_and_later_values_still_parse() {
        let evidence = Evidence {
            attachments: vec![Attachment {
                name: "out.log".into(),
                path: Some("out.log".into()),
                blob: "0".repeat(64),
                size: 3,
            }],
            check: Some(CheckResult::Passed),
            client: Some("codex 1".into()),
            program: Some("sh".into()),
            review: None,
        };
        let op = operation(Some(evidence.clone()));
        let back: Operation = serde_json::from_slice(&serde_json::to_vec(&op).unwrap()).unwrap();
        assert_eq!(back.evidence, Some(evidence));
        // A later release's additive members and values do not fail this one.
        let mut value = serde_json::to_value(&op).unwrap();
        value["evidence"]["check"] = "flaky".into();
        value["evidence"]["signature"] = "later".into();
        value["evidence"]["review"] = serde_json::json!({"work":"w",
            "assignment":uuid::Uuid::nil(),"decision":"reassign","note":""});
        let later: Operation = serde_json::from_value(value).unwrap();
        let e = later.evidence.unwrap();
        assert_eq!(e.check, Some(CheckResult::Other));
        assert_eq!(e.review.unwrap().decision, ReviewDecision::Other);
    }

    #[test]
    fn labels_drop_control_characters_and_stay_short() {
        assert_eq!(
            crate::evidence::label("codex\n1\u{1b}[31m"),
            Some("codex1[31m".into())
        );
        assert_eq!(crate::evidence::label(" \t "), None);
        assert_eq!(crate::evidence::label(&"é".repeat(300)).unwrap().len(), 254);
    }
}
