use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const FORMAT_VERSION: u32 = 1;
pub const STORE_FORMAT_VERSION: u32 = 5;
pub const MANIFEST_FORMAT_VERSION: u32 = 2;
/// A format 5 root document: the saved files are the tree it names.
pub const TREE_MANIFEST_FORMAT: u32 = 3;

/// Formats this release saves into: 4 stays 4 (byte-compatible with 0.6.9)
/// until the owner runs `ntv admin upgrade`; new stores are format 5.
pub fn writable_format(format: u32) -> bool {
    matches!(format, 4 | 5)
}

/// Formats this release reads.
pub fn readable_format(format: u32) -> bool {
    (1..=STORE_FORMAT_VERSION).contains(&format)
}

/// Whether a store of this format records full file modes (format 5).
pub fn records_modes(format: u32) -> bool {
    format >= 5
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Locator {
    pub format: u32,
    pub project_id: Uuid,
    pub view_id: Uuid,
    pub view_version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registry {
    pub format: u32,
    pub projects: BTreeMap<Uuid, PathBuf>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            format: FORMAT_VERSION,
            projects: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    /// Legacy-format restore provenance, consumed by explicit migration.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub historical_work_roots: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<Uuid>,
    pub format: u32,
    pub id: Uuid,
    pub owner: String,
    /// What the sync folder calls the owner, where this copy's is somebody
    /// else on the team (0.11.0; additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_owner: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    Human,
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Principal {
    pub name: String,
    pub kind: PrincipalKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleEffect {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub principal: String,
    pub path: String,
    pub effect: RuleEffect,
    pub read: bool,
    pub write: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capabilities:
        BTreeMap<String, std::collections::BTreeSet<crate::authorization::Capability>>,
    pub format: u32,
    pub principals: BTreeMap<String, Principal>,
    pub rules: Vec<Rule>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub revisions: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignores: Vec<String>,
    /// Rules of `ignores` that ended the saving of files saved before: undo
    /// and agents' work do not bring those back (0.11.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stopped: Vec<String>,
    /// Files or folders that stay on this computer, such as `.env`: never
    /// saved, sent or given to an agent (0.11.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<String>,
    /// Paths that look private and are saved all the same (0.11.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_private: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Owner,
    Work,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_session: Option<Uuid>,
    pub format: u32,
    pub id: Uuid,
    pub project_id: Uuid,
    pub kind: ViewKind,
    pub principal: String,
    pub root: PathBuf,
    pub work_name: Option<String>,
    pub version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestEntry {
    pub path: String,
    pub blob: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<bool>,
    /// `st_mode & 0o7777` at capture; format 5 stores only (absent before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryRecordKind {
    SelectedPreparation,
    SelectedResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_record: Option<RecoveryRecordKind>,
    pub format: u32,
    pub id: Uuid,
    pub sequence: u64,
    pub manifest: String,
    pub parent: Option<Uuid>,
    pub actor: String,
    pub intent: String,
    pub created_at: String,
}

/// Which message a `say` record holds. It has one ID on every computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageOrigin {
    pub id: Uuid,
    /// Whose computer it came from; `None`: it was said here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Operation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub navigation: Option<String>,
    /// Attachments, labels and review decisions (0.6.9; additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution: Option<crate::authorization::OperationAttribution>,
    /// The last of the saves made here that `ntv sync` combined into this
    /// one (0.11.0; additive). They stay in this history, off the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined: Option<Uuid>,
    /// Of a message (0.11.0; additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<MessageOrigin>,
    pub format: u32,
    pub sequence: u64,
    pub actor: String,
    pub action: String,
    pub intent: String,
    pub time: String,
    pub affected_paths: Vec<String>,
    pub base_state: Option<Uuid>,
    pub resulting_state: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub format: u32,
    pub transaction_version: u64,
    pub head_version: u64,
    pub head: Uuid,
    pub next_operation: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Active,
    Conflicted,
    Combined,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkAssignment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization: Option<crate::authorization::AssignmentAuthorization>,
    pub format: u32,
    pub id: Uuid,
    pub name: String,
    pub principal: String,
    pub intent: String,
    pub base_snapshot: Uuid,
    pub base_projection_manifest: String,
    pub current_snapshot: Uuid,
    pub version: u64,
    pub view_id: Uuid,
    pub root: PathBuf,
    pub status: SessionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_manifest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_boundary: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_revision: Option<u64>,
}

pub type Session = WorkAssignment;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conflict {
    pub path: String,
    pub base_blob: Option<String>,
    pub project_blob: Option<String>,
    pub work_blob: Option<String>,
    pub project_intent: String,
    pub work_intent: String,
    pub resolution: Option<ConflictResolution>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_entries: Vec<ManifestEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub project_entries: Vec<ManifestEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub work_entries: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    Project,
    Work,
    Delete,
    Content {
        blob: String,
        size: u64,
        executable: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictSet {
    pub format: u32,
    pub work_name: String,
    pub base_snapshot: Uuid,
    pub project_snapshot: Uuid,
    pub work_snapshot: Uuid,
    pub conflicts: Vec<Conflict>,
}

mod evidence;
mod transaction;
pub use evidence::*;
pub use transaction::*;
