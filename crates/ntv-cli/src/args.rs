use clap::{Parser, Subcommand};
use serde::Serialize;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "ntv", version = env!("NTV_DISPLAY_VERSION"))]
pub struct Cli {
    #[arg(long, global = true)]
    pub json: bool,
    #[arg(long, global = true)]
    pub expected_version: Option<String>,
    #[arg(long, global = true)]
    pub request_id: Option<Uuid>,
    #[arg(long, global = true)]
    pub verbose: bool,
    #[arg(long, global = true)]
    pub no_sync: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand, Serialize)]
pub enum Command {
    Interface,
    Doctor,
    Projects {
        /// Repeat to select registries; defaults to the configured NTV data directory.
        #[arg(long = "data-dir")]
        data_directories: Vec<PathBuf>,
    },
    Usage,
    CheckBackup {
        file: PathBuf,
    },
    BackupCoverage {
        file: PathBuf,
        /// Also inspect unsaved changes in the owner directory.
        #[arg(long)]
        unsaved: bool,
    },
    RehearseBackup {
        file: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
    Adopt {
        #[arg(long, required_unless_present = "plan", conflicts_with_all = ["plan", "preserved_copy", "store"])]
        preview: bool,
        path: PathBuf,
        #[arg(long = "exclude")]
        exclusions: Vec<String>,
        #[arg(long, requires_all = ["preserved_copy", "store"], conflicts_with = "preview")]
        plan: Option<String>,
        #[arg(long, requires = "plan")]
        preserved_copy: Option<PathBuf>,
        #[arg(long, requires = "plan")]
        store: Option<PathBuf>,
    },
    Start {
        #[arg(long)]
        store: Option<PathBuf>,
        /// Exclude a literal relative file/subtree before initial capture.
        #[arg(long = "exclude")]
        exclusions: Vec<String>,
    },
    Save {
        description: Option<String>,
        #[command(flatten)]
        #[serde(flatten)]
        evidence: crate::review_args::SaveEvidence,
    },
    Archive {
        #[command(flatten)]
        options: crate::archive_args::ArchiveOptions,
        #[arg(long, conflicts_with = "plan")]
        preview: bool,
        #[arg(long, required_unless_present = "preview")]
        plan: Option<String>,
    },
    ArchiveAuthorize {
        #[command(flatten)]
        options: crate::archive_args::ArchiveOptions,
        #[arg(long)]
        plan: String,
        #[arg(long)]
        session: Uuid,
    },
    ArchiveRun {
        grant: Uuid,
    },
    ArchiveRevoke {
        grant: Uuid,
    },
    Unarchive {
        file: PathBuf,
    },
    ArchiveDelete {
        file: PathBuf,
        #[arg(long, conflicts_with = "checksum")]
        preview: bool,
        #[arg(long, required_unless_present = "preview")]
        checksum: Option<String>,
    },
    Archives,
    ArchiveDeleteCancel,
    Status,
    Undo {
        #[command(flatten)]
        #[serde(skip)]
        confirm: Confirm,
    },
    Redo {
        #[command(flatten)]
        #[serde(skip)]
        confirm: Confirm,
    },
    Resume {
        /// Finish anyway, leaving files that changed meanwhile exactly as they
        /// are; they then show as unsaved changes.
        #[arg(long)]
        keep_edits: bool,
    },
    Upgrade {
        #[arg(long)]
        store: Option<PathBuf>,
    },
    #[command(group(clap::ArgGroup::new("permissions").required(true).multiple(true).args(["read", "write"])))]
    Share {
        path: PathBuf,
        #[arg(long = "with")]
        principal: String,
        #[arg(long)]
        read: bool,
        #[arg(long)]
        write: bool,
        #[arg(long)]
        deny: bool,
        #[arg(long,value_enum,default_value_t=PrincipalType::Human)]
        principal_type: PrincipalType,
    },
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    #[command(arg_required_else_help = true)]
    Work {
        #[command(subcommand)]
        #[serde(skip)]
        sub: Option<Box<crate::work_args::WorkCommand>>,
        #[command(flatten)]
        options: crate::session_args::SessionOptions,
        #[arg(required = true)]
        intent: Option<String>,
        #[arg(long = "with", required = true)]
        principal: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    Admin {
        #[command(subcommand)]
        #[serde(skip)]
        command: Box<crate::admin_args::AdminCommand>,
    },
    Handoff {
        #[command(subcommand)]
        command: crate::session_args::HandoffCommand,
    },
    Scope {
        name: String,
        #[arg(long)]
        from_file: Option<PathBuf>,
    },
    Capabilities {
        principal: String,
        #[arg(long)]
        set: Option<String>,
    },
    Sessions {
        name: String,
    },
    Session {
        #[command(subcommand)]
        command: crate::session_args::SessionCommand,
    },
    Works,
    Inspect {
        name: String,
    },
    Refresh {
        name: String,
    },
    Close {
        name: String,
    },
    Combine {
        work_name: String,
        #[arg(long)]
        #[serde(skip)]
        no_check: bool,
    },
    Conflicts {
        name: String,
    },
    #[command(group(clap::ArgGroup::new("resolution").required(true).args(["choose", "from_file", "delete"])))]
    Resolve {
        work_name: String,
        path: PathBuf,
        #[arg(long,value_enum,conflicts_with_all=["from_file","delete"])]
        choose: Option<Choice>,
        #[arg(long, conflicts_with = "delete")]
        from_file: Option<PathBuf>,
        #[arg(long)]
        delete: bool,
    },
    #[command(group(clap::ArgGroup::new("ignore_action").required(true).args(["path", "list"])))]
    Ignore {
        path: Option<PathBuf>,
        #[arg(long, conflicts_with = "path")]
        list: bool,
        #[arg(long, requires = crate::interface::IGNORE_REMOVE_REQUIRES)]
        remove: bool,
    },
    Private {
        path: Option<PathBuf>,
        #[arg(long, requires = "path")]
        remove: bool,
    },
    List {
        path: Option<PathBuf>,
    },
    Read {
        path: PathBuf,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        #[serde(skip)]
        saves: bool,
    },
    FindBreak {
        #[arg(long)]
        worked_at: Option<String>,
        #[arg(last = true, value_name = "COMMAND")]
        #[serde(skip)]
        command: Vec<std::ffi::OsString>,
    },
    Check {
        #[arg(long, conflicts_with = "command")]
        off: bool,
        #[arg(last = true, value_name = "COMMAND")]
        #[serde(skip)]
        command: Vec<std::ffi::OsString>,
    },
    Say {
        text: Option<String>,
    },
    Search {
        text: String,
    },
    Diff {
        #[arg(long)]
        summary: bool,
        #[arg(long, conflicts_with = "work")]
        unsaved: bool,
        #[arg(long)]
        work: Option<String>,
        #[arg(long, requires = "to", conflicts_with_all = ["work", "unsaved"])]
        from: Option<String>,
        #[arg(long, requires = "from")]
        to: Option<String>,
        #[arg(long, requires = "from")]
        path: Option<PathBuf>,
    },
    History {
        #[command(flatten)]
        options: crate::history_args::HistoryOptions,
    },
    Restore {
        #[command(flatten)]
        #[serde(flatten)]
        options: crate::restore_args::RestoreOptions,
    },
    Artifact {
        #[arg(long)]
        to: PathBuf,
    },
    Backup {
        #[arg(long)]
        output: PathBuf,
        /// Copy verified history before upgrade; does not record a store operation.
        #[arg(long)]
        pre_upgrade: bool,
    },
    RestoreBackup {
        bundle: PathBuf,
        #[arg(long)]
        store: PathBuf,
    },
    Recover {
        project_id: Uuid,
        #[arg(long)]
        to: PathBuf,
    },
    ExportGit {
        destination: PathBuf,
    },
    /// Never recorded as a request: a repeated sync only does what is left.
    #[command(args_conflicts_with_subcommands = true)]
    Sync {
        #[command(subcommand)]
        #[serde(skip)]
        sub: Option<crate::sync_args::SyncCommand>,
        #[command(flatten)]
        #[serde(skip)]
        options: crate::sync_args::SyncOptions,
    },
    Verify,
    /// MCP server over standard input/output (`--connect`: the relay inside
    /// `ntv work run --mcp`).
    Mcp {
        #[arg(long)]
        connect: bool,
    },
    #[command(args_conflicts_with_subcommands = true)]
    Review {
        #[command(subcommand)]
        #[serde(skip)]
        sub: Option<Box<crate::review_args::ReviewCommand>>,
        name: Option<String>,
        #[arg(long, conflicts_with = "name")]
        all: bool,
    },
    /// Reached only as `ntv review accept|send-back|discard|attachment`.
    #[command(skip)]
    Reviewed {
        action: crate::review_args::Decision,
    },
    /// Reached only as `ntv work run`.
    #[command(skip)]
    WorkRun {
        options: crate::work_args::RunOptions,
    },
    Forget {
        #[arg(long)]
        preview: bool,
        #[arg(long)]
        confirm: Option<String>,
    },
}

pub use crate::work_args::{Choice, PrincipalType};

/// Undo/redo confirmation flags; never part of a request's recorded arguments.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Confirm {
    #[arg(long, conflicts_with = "preview")]
    pub yes: bool,
    #[arg(long)]
    pub preview: bool,
}
