mod engine;
mod error;
mod fsutil;
mod model;
mod modes;
mod path;
mod policy;
mod scan;
mod secrets;
mod store;
mod store_manifests;
mod store_read;
mod trees;
mod trees_build;
mod trees_limits;
mod trees_store;
#[cfg(test)]
mod trees_test_support;
mod trees_verify;

pub use engine::{
    Change, CombineResult, ConflictView, ContentChange, Context, HistoryEntry, Readiness,
    ReadinessCheck, SaveResult, StartResult, VerifyResult, WorkInfo, WorkResult, doctor,
    recover_project, recover_project_requested, registry_selects, restore_backup,
    restore_backup_requested, start, start_requested,
};
pub use error::{Error, Result, SaveCandidate};
pub use model::{ConflictResolution, PrincipalKind, RuleEffect, SessionStatus};

mod evidence;
pub use engine::check_note;
pub use engine::{Author, CheckReport, EvidenceFile, ReviewItem, ReviewNote, SaveEvidence};
pub use engine::{PrivateFiles, PrivatePath};
pub use evidence::{MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS};
pub use model::{CheckResult, ReviewDecision};
mod fault;
mod materialization;
mod materialization_planned;
mod materialization_prune;
mod materialization_remove;

mod verification;

mod requests;
pub use requests::RequestReceipt;

mod publication;

mod verify_links;

mod transaction;

#[cfg(unix)]
mod fsunix;

mod fsinstall;

mod request_progress;

pub mod authorization;
mod authorization_token;
mod handoff;
mod restored_authorization;
mod scope;
mod session_store;
mod session_updates;
mod verify_authorization;
pub use handoff::{HandoffPhase, IssueOptions, IssueResult};
mod handoff_request;
mod verify_handoff;
mod verify_requests;

mod backup_envelope;
mod backup_files;
mod backup_names;
mod backup_output;
mod backup_reader;
mod namespace_authorization;

/// Installation rejects binaries containing the development fault hooks.
pub const DEVELOPMENT_FAULT_HOOKS: bool = cfg!(debug_assertions);

mod archive_cleanup;
mod archive_pack;
pub mod retention;
mod retention_store;

pub mod data_location;
pub mod setup_paths;
pub use engine::{AdoptionEntry, AdoptionGuard, AdoptionPreview, adoption_preview};
pub use engine::{
    AdoptionExecutionGuard, AdoptionOptions, AdoptionResult, Preservation, adoption_execute,
};
pub use engine::{BackupCheck, InspectionGuard, Usage, check_backup, usage};
pub use engine::{GitFileState, GitInventory};
pub use engine::{StartCheck, start_bound, start_check, start_recovery_check};

pub use engine::{
    ProjectDirectory, ProjectOverview, ProjectSavedState, ProjectsGuard, ProjectsReport, projects,
};

pub use engine::{HistoryPage, HistoryQuery};

pub use engine::{BackupCoverage, CoveredState, backup_coverage};

pub use engine::{RehearsalReport, rehearse_backup};
pub use engine::{SelectivePreview, selective_preview};

mod git_process;

mod navigation;

mod captured_blob;
mod stream_store;
mod streaming;

pub use engine::{RecoveryBlockers, ResumeResult, recovery_blockers, resume, resume_keeping_edits};

mod parallel;
mod scan_batch;
mod scan_diagnostics;
mod scan_reuse;
mod scan_scope;

pub use engine::{LastSave, NavigationPreview, StatusReport, local_minute};

mod git_supervisor;

mod hash_cache;
mod hash_cache_file;
pub use hash_cache::clear as forget_digest_cache;
pub use hash_cache::persist as persist_digest_cache;
mod locator_temp;
mod materialization_temps;

mod navigation_id;

mod checks;
mod same_file;
mod sync;
pub use engine::{CheckedSave, Fit, KeptOut, Message, ProjectCheck, TeamNews, Together, Verdict};
pub use engine::{LineOrigins, LineSave, OriginLine, OriginSave, Tried, Tryout};
pub use engine::{
    SyncGetResult, SyncOptions, SyncOverlap, SyncReport, SyncSend, SyncStatus, SyncedSave,
    sync_get, sync_get_as,
};
pub use sync::{SyncPlace, TeamCheck, TeamPrivate};
mod object_stat;

mod temporary_custody;

#[cfg(target_os = "linux")]
mod landlock;
#[cfg(target_os = "linux")]
pub mod mcp_channel;
pub use path::is_canonical_relative;
pub use path::project_path;
pub use path::rule_covers as path_covers;
pub mod sandbox;
#[cfg(target_os = "linux")]
pub use engine::RunTarget;
#[cfg(target_os = "linux")]
mod sandbox_checks;
#[cfg(target_os = "linux")]
mod sandbox_inventory;
#[cfg(target_os = "linux")]
mod sandbox_paths;
#[cfg(target_os = "linux")]
mod sandbox_process;
#[cfg(target_os = "linux")]
mod sandbox_system;
