use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::RuleEffect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    Inspect,
    Save,
    Undo,
    Close,
    Restore,
    Artifact,
    ExportGit,
}

pub fn default_capabilities() -> BTreeSet<Capability> {
    [Capability::Inspect, Capability::Save].into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeRule {
    pub path: String,
    pub effect: RuleEffect,
    pub read: bool,
    pub write: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskScope {
    pub format: u32,
    pub rules: Vec<ScopeRule>,
    pub operations: BTreeSet<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssignmentAuthorization {
    pub scope: TaskScope,
    pub revision: u64,
    pub active_session: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_handoff: Option<Uuid>,
    /// Historical directories in restored stores are never scan targets.
    pub root_instance: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    Active,
    Revoked,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditIdentity {
    pub executor: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionSession {
    pub format: u32,
    pub id: Uuid,
    pub assignment_id: Uuid,
    pub work_name: String,
    pub status: ExecutionStatus,
    pub scope: TaskScope,
    pub revision: u64,
    pub task_revision: u64,
    pub policy_revision: u64,
    pub view_id: Uuid,
    pub root: PathBuf,
    pub instance_id: Uuid,
    pub delivered_manifest: String,
    pub identity: AuditIdentity,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationAttribution {
    pub assignment_id: Uuid,
    pub session_id: Option<Uuid>,
    pub source_session: Option<Uuid>,
    pub identity: AuditIdentity,
}
