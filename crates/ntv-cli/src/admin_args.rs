//! `ntv admin …`: owner administration. Each form maps onto the original
//! command, so results, request replay and authorization are unchanged.
use crate::archive_args::ArchiveOptions;
use crate::args::Command;
use clap::Subcommand;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Subcommand)]
pub enum AdminCommand {
    Archive {
        #[command(subcommand)]
        command: AdminArchive,
    },
    Backup {
        #[command(subcommand)]
        command: AdminBackup,
    },
    Recover {
        project_id: Uuid,
        #[arg(long)]
        to: PathBuf,
    },
    Projects {
        #[arg(long = "data-dir")]
        data_directories: Vec<PathBuf>,
    },
    Usage,
    Verify,
    Upgrade {
        #[arg(long)]
        store: Option<PathBuf>,
    },
    Resume {
        #[arg(long)]
        keep_edits: bool,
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
    Interface,
    Artifact {
        #[arg(long)]
        to: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum AdminArchive {
    Preview {
        #[command(flatten)]
        options: ArchiveOptions,
    },
    Run {
        #[command(flatten)]
        options: ArchiveOptions,
        #[arg(long)]
        plan: String,
    },
    Authorize {
        #[command(flatten)]
        options: ArchiveOptions,
        #[arg(long)]
        plan: String,
        #[arg(long = "access", alias = "session")]
        session: Uuid,
    },
    RunGrant {
        grant: Uuid,
    },
    Revoke {
        grant: Uuid,
    },
    Reconnect {
        file: PathBuf,
    },
    Delete {
        file: PathBuf,
        #[arg(long, conflicts_with = "checksum")]
        preview: bool,
        #[arg(long, required_unless_present = "preview")]
        checksum: Option<String>,
    },
    CancelDelete,
    List,
}

#[derive(Debug, Subcommand)]
pub enum AdminBackup {
    Check {
        file: PathBuf,
    },
    Coverage {
        file: PathBuf,
        #[arg(long)]
        unsaved: bool,
    },
    Rehearse {
        file: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
    Restore {
        bundle: PathBuf,
        #[arg(long)]
        store: PathBuf,
    },
}

impl AdminCommand {
    pub fn into_command(self) -> Command {
        match self {
            Self::Archive { command } => command.into_command(),
            Self::Backup { command } => match command {
                AdminBackup::Check { file } => Command::CheckBackup { file },
                AdminBackup::Coverage { file, unsaved } => {
                    Command::BackupCoverage { file, unsaved }
                }
                AdminBackup::Rehearse { file, to } => Command::RehearseBackup { file, to },
                AdminBackup::Restore { bundle, store } => Command::RestoreBackup { bundle, store },
            },
            Self::Recover { project_id, to } => Command::Recover { project_id, to },
            Self::Projects { data_directories } => Command::Projects { data_directories },
            Self::Usage => Command::Usage,
            Self::Verify => Command::Verify,
            Self::Upgrade { store } => Command::Upgrade { store },
            Self::Resume { keep_edits } => Command::Resume { keep_edits },
            Self::Adopt {
                preview,
                path,
                exclusions,
                plan,
                preserved_copy,
                store,
            } => Command::Adopt {
                preview,
                path,
                exclusions,
                plan,
                preserved_copy,
                store,
            },
            Self::Interface => Command::Interface,
            Self::Artifact { to } => Command::Artifact { to },
        }
    }
}

impl AdminArchive {
    fn into_command(self) -> Command {
        match self {
            Self::Preview { options } => Command::Archive {
                options,
                preview: true,
                plan: None,
            },
            Self::Run { options, plan } => Command::Archive {
                options,
                preview: false,
                plan: Some(plan),
            },
            Self::Authorize {
                options,
                plan,
                session,
            } => Command::ArchiveAuthorize {
                options,
                plan,
                session,
            },
            Self::RunGrant { grant } => Command::ArchiveRun { grant },
            Self::Revoke { grant } => Command::ArchiveRevoke { grant },
            Self::Reconnect { file } => Command::Unarchive { file },
            Self::Delete {
                file,
                preview,
                checksum,
            } => Command::ArchiveDelete {
                file,
                preview,
                checksum,
            },
            Self::CancelDelete => Command::ArchiveDeleteCancel,
            Self::List => Command::Archives,
        }
    }
}
