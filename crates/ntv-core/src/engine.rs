use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use fs2::FileExt;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write, empty_destination, ensure_dir, set_mode, sync_dir};
use crate::model::{
    Conflict, ConflictResolution, ConflictSet, FORMAT_VERSION, JournalPayload, Locator, Manifest,
    ManifestEntry, MutableUpdate, NativeBundle, Operation, Policy, Principal, PrincipalKind,
    Project, Registry, Rule, RuleEffect, Session, SessionStatus, Snapshot, State, ViewKind,
    ViewRecord,
};
use crate::path::normalize_relative;
use crate::policy::{Access, allowed, delivered_project, entry_map, project};
use crate::scan::{ScanResult, changed_paths, classify_changes, relative_path};
use crate::store::Store;

/// Limits of the JSON backup file NTV wrote before 0.10.0 (still read).
const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_BUNDLE_FILE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug)]
pub struct StartResult {
    pub already_protected: bool,
    /// Files that look private: they stay here and are never saved.
    pub private: Vec<String>,
    pub store: PathBuf,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Change {
    pub path: String,
    pub kind: &'static str,
}

#[derive(Debug)]
pub struct SaveResult {
    pub changed: usize,
    pub sequence: u64,
    /// Files that look private, left out by this save. The owner's are from
    /// now on kept private and not named again.
    pub private: Vec<String>,
    /// After a save of chosen paths: changes elsewhere, still unsaved.
    pub left_unsaved: Option<usize>,
}

#[derive(Debug)]
pub struct WorkResult {
    pub name: String,
    pub path: PathBuf,
}

struct SnapshotRequest<'a> {
    recovery_record: Option<crate::model::RecoveryRecordKind>,
    parent: Uuid,
    actor: &'a str,
    intent: &'a str,
    action: &'a str,
    paths: Vec<String>,
    scan: ScanResult,
    advance_head: bool,
}

#[derive(Debug)]
pub enum CombineResult {
    Combined { changed: usize },
    Conflicts { paths: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    /// Whether this entry created a save (`#N` names it); metadata-only
    /// operations and unchanged-save receipts do not.
    pub saved: bool,
    pub archived_paths: Vec<String>,
    pub sequence: u64,
    pub time: String,
    pub actor: String,
    pub action: String,
    pub intent: String,
    pub paths: Vec<String>,
    /// Attached evidence this view may see (own or owner entries only).
    pub attachments: Vec<String>,
}

#[derive(Debug)]
pub struct VerifyResult {
    pub snapshots: usize,
    pub manifests: usize,
    pub objects: usize,
}

pub struct Context {
    pub root: PathBuf,
    pub locator_path: PathBuf,
    pub locator: Locator,
    pub store: Store,
    pub project: Project,
    pub view: ViewRecord,
}

#[path = "engine/backup.rs"]
mod backup;
#[path = "engine/context.rs"]
mod context;
mod data_directory;
#[path = "engine/export.rs"]
mod export;
mod initial_state;
#[path = "engine/initialization.rs"]
mod initialization;
#[path = "engine/inspection.rs"]
mod inspection;
#[path = "engine/integration.rs"]
mod integration;
#[path = "engine/locations.rs"]
mod locations;
#[path = "engine/maintenance.rs"]
mod maintenance;
#[path = "engine/merge.rs"]
mod merge;
mod navigation_apply;
mod navigation_history;
mod navigation_preview;
#[path = "engine/recovery.rs"]
mod recovery;
#[path = "engine/restore.rs"]
mod restore;
#[path = "engine/save.rs"]
mod save;
#[path = "engine/sharing.rs"]
mod sharing;
#[path = "engine/snapshot.rs"]
mod snapshot;
#[path = "engine/undo.rs"]
mod undo;
pub use navigation_preview::NavigationPreview;
#[path = "engine/work.rs"]
mod work;
#[cfg(target_os = "linux")]
#[path = "engine/work_run.rs"]
mod work_run;
#[cfg(target_os = "linux")]
pub use work_run::RunTarget;
#[cfg(target_os = "linux")]
#[path = "engine/work_run_records.rs"]
mod work_run_records;
#[path = "engine/work_save.rs"]
mod work_save;

pub use backup::{restore_backup, restore_backup_requested};
pub use initialization::{start, start_bound, start_requested};
pub(crate) use locations::valid_principal;
use locations::*;
use merge::merge_manifests;
pub use recovery::{recover_project, recover_project_requested};
use work::materialize_new;

#[path = "engine/ignore.rs"]
mod ignore;
#[path = "engine/upgrade.rs"]
mod upgrade;

mod evidence_capture;
#[path = "engine/lifecycle.rs"]
mod lifecycle;
mod review;
mod review_actions;
mod review_evidence;
mod review_preflight;
pub use evidence_capture::SaveEvidence;
pub use review::{Author, CheckReport, EvidenceFile, ReviewItem, ReviewNote};
pub use review_actions::check_note;
#[path = "engine/refresh.rs"]
mod refresh;
pub use lifecycle::WorkInfo;

#[path = "engine/content.rs"]
mod content;
pub use content::{ConflictView, ContentChange};

mod both_versions;
mod check;
mod line_origin;
mod private;
mod say;
mod setup_overlap;
mod tryout;
mod tryout_run;
mod tryout_signals;
pub use check::{CheckedSave, Fit, KeptOut, ProjectCheck, Together, Verdict};
pub use line_origin::{LineOrigins, OriginLine, OriginSave};
pub use private::{PrivateFiles, PrivatePath};
pub use say::Message;
pub(crate) use say::valid_message;
pub use tryout::{LineSave, Tryout};
pub use tryout_run::Tried;
mod sync;
mod sync_combine;
mod sync_get;
mod sync_ignores;
mod sync_incoming;
mod sync_outgoing;
mod sync_pending;
mod sync_receive;
mod sync_report;
mod sync_step;
mod team;
pub use sync_get::{SyncGetResult, sync_get, sync_get_as};
pub use sync_report::{SyncOptions, SyncOverlap, SyncReport, SyncSend, SyncStatus, SyncedSave};
pub use team::TeamNews;

#[path = "engine/protocol.rs"]
mod protocol;

#[path = "engine/publication.rs"]
mod publication;

#[path = "engine/bootstrap.rs"]
mod bootstrap;

#[path = "engine/restore_request.rs"]
mod restore_request;
pub use restore_request::registry_selects;

#[path = "engine/authorization.rs"]
mod authorization;

#[path = "engine/session_admin.rs"]
mod session_admin;

mod doctor;
#[path = "engine/handoff_prepare.rs"]
mod handoff_prepare;
mod handoff_root;
pub use doctor::{Readiness, ReadinessCheck, doctor};

#[path = "engine/handoff_issue.rs"]
mod handoff_issue;
#[path = "engine/handoff_merge.rs"]
mod handoff_merge;

#[path = "engine/handoff_conflicts.rs"]
mod handoff_conflicts;

mod archive;
mod archive_admin;
mod archive_restore;

mod start_options;
pub use start_options::{StartCheck, start_check, start_recovery_check};
mod bundle_validation;
mod owner_inspection;
mod usage;
pub use bundle_validation::{BackupCheck, check_backup};
pub use owner_inspection::InspectionGuard;
pub use usage::{Usage, usage};
mod adopt_capture;
#[cfg(test)]
mod adopt_capture_tests;
mod adopt_current;
mod adopt_execute;
mod adopt_frozen;
mod adopt_git;
mod adopt_git_parse;
mod adopt_git_process;
mod adopt_git_snapshot;
mod adopt_initial;
mod adopt_preservation;
#[cfg(test)]
mod adopt_preservation_tests;
mod adopt_preview;
mod adopt_record;
#[cfg(test)]
mod adopt_registry_tests;
mod adopt_replay;
mod adopt_request;
mod adopt_scan;
pub use adopt_execute::{AdoptionExecutionGuard, AdoptionResult, adoption_execute};
pub use adopt_git::{GitFileState, GitInventory};
pub use adopt_preservation::Preservation;
pub use adopt_preview::{AdoptionEntry, AdoptionGuard, AdoptionPreview, adoption_preview};
pub use adopt_request::AdoptionOptions;

mod projects;
mod projects_binding;
mod projects_guard;
mod projects_metadata;
pub use projects::{
    ProjectDirectory, ProjectOverview, ProjectSavedState, ProjectsReport, projects,
};
pub use projects_guard::ProjectsGuard;
mod dashboard;
mod historical_content;
#[cfg(test)]
mod projects_guard_tests;
mod save_ref;
pub use dashboard::{LastSave, local_minute};
mod history_query;
pub use history_query::{HistoryPage, HistoryQuery};
mod backup_coverage;
pub use backup_coverage::{BackupCoverage, CoveredState, backup_coverage};

mod rehearsal;
mod rehearsal_build;
pub use rehearsal::{RehearsalReport, rehearse_backup};

mod selective_apply;
mod selective_plan;
mod selective_preview;
mod selective_records;
pub use selective_preview::{SelectivePreview, selective_preview};

pub(crate) fn checked_navigation_paths(paths: &[String]) -> Result<Vec<String>> {
    selective_plan::paths(paths)
}

mod resume;
pub use resume::{RecoveryBlockers, ResumeResult, recovery_blockers, resume, resume_keeping_edits};

pub use context::StatusReport;
