use crate::authorization::{AuditIdentity, ExecutionSession, TaskScope};
use crate::model::Conflict;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct IssueOptions {
    pub scope: Option<TaskScope>,
    pub identity: AuditIdentity,
    pub saved_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HandoffRecord {
    pub format: u32,
    pub id: Uuid,
    pub owner_view: Uuid,
    pub instance_id: Uuid,
    pub fingerprint: String,
    pub command: String,
    pub options: IssueOptions,
    pub work_name: String,
    pub source_session: Option<Uuid>,
    pub source_root: PathBuf,
    pub source_view: Uuid,
    pub source_snapshot: Uuid,
    pub source_base: Uuid,
    pub source_delivered: String,
    pub capture_snapshot: Option<Uuid>,
    pub capture_manifest: Option<String>,
    pub target: ExecutionSession,
    pub project_snapshot: Option<Uuid>,
    pub task_revision: u64,
    pub saved_manifest: Option<String>,
    pub desired_manifest: Option<String>,
    pub saved_conflicts: Vec<Conflict>,
    pub unsaved_conflicts: Vec<Conflict>,
    pub completed: bool,
    #[serde(default)]
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct IssueResult {
    pub request_id: Uuid,
    pub session_id: Uuid,
    pub work: String,
    pub directory: PathBuf,
    pub pending_conflicts: bool,
    pub saved_only: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffPhase {
    Saved,
    Unsaved,
}
