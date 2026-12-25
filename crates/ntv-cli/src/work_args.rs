//! `ntv work …`: agent work. Each form maps onto the original command, so
//! results, request replay and authorization are unchanged.
use crate::args::Command;
use crate::session_args::{HandoffCommand, SessionCommand, SessionOptions};
use clap::{Subcommand, ValueEnum};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, ValueEnum, Serialize)]
pub enum PrincipalType {
    Human,
    Agent,
}
#[derive(Debug, Clone, Copy, ValueEnum, Serialize)]
pub enum Choice {
    Project,
    Work,
}

#[derive(Debug, Subcommand)]
pub enum WorkCommand {
    New {
        #[command(flatten)]
        options: SessionOptions,
        intent: String,
        #[arg(long = "with")]
        principal: String,
        #[arg(long)]
        name: Option<String>,
    },
    List,
    Show {
        name: String,
    },
    Combine {
        work_name: String,
        #[arg(long)]
        no_check: bool,
    },
    #[command(group(clap::ArgGroup::new("resolution").required(true).args(["choose", "from_file", "delete"])))]
    Resolve {
        work_name: String,
        path: PathBuf,
        #[arg(long, value_enum, conflicts_with_all = ["from_file", "delete"])]
        choose: Option<Choice>,
        #[arg(long, conflicts_with = "delete")]
        from_file: Option<PathBuf>,
        #[arg(long)]
        delete: bool,
    },
    Refresh {
        name: String,
    },
    Close {
        name: String,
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
        #[arg(long = "kind", alias = "principal-type", value_enum, default_value_t = PrincipalType::Human)]
        principal_type: PrincipalType,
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
    #[command(alias = "session")]
    Access {
        #[command(subcommand)]
        command: WorkSession,
    },
    Handoff {
        #[command(subcommand)]
        command: HandoffCommand,
    },
    Run {
        #[command(flatten)]
        options: RunOptions,
    },
}

/// `ntv work run NAME [--read P]… [--write P]… [--save INTENT] -- CMD [ARGS…]`
#[derive(Debug, Clone, clap::Args, Serialize)]
pub struct RunOptions {
    pub name: String,
    #[arg(long = "read")]
    pub read: Vec<PathBuf>,
    #[arg(long = "write")]
    pub write: Vec<PathBuf>,
    #[arg(long)]
    pub save: Option<String>,
    /// Serve MCP tools for this work only, reached from inside through
    /// `ntv mcp --connect`.
    #[arg(long)]
    pub mcp: bool,
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<std::ffi::OsString>,
}

#[derive(Debug, Subcommand)]
pub enum WorkSession {
    List {
        name: String,
    },
    #[command(flatten)]
    Other(SessionCommand),
}

impl WorkCommand {
    pub fn into_command(self) -> Command {
        match self {
            Self::New {
                options,
                intent,
                principal,
                name,
            } => Command::Work {
                sub: None,
                options,
                intent: Some(intent),
                principal: Some(principal),
                name,
            },
            Self::List => Command::Works,
            Self::Show { name } => Command::Inspect { name },
            Self::Combine {
                work_name,
                no_check,
            } => Command::Combine {
                work_name,
                no_check,
            },
            Self::Resolve {
                work_name,
                path,
                choose,
                from_file,
                delete,
            } => Command::Resolve {
                work_name,
                path,
                choose,
                from_file,
                delete,
            },
            Self::Refresh { name } => Command::Refresh { name },
            Self::Close { name } => Command::Close { name },
            Self::Share {
                path,
                principal,
                read,
                write,
                deny,
                principal_type,
            } => Command::Share {
                path,
                principal,
                read,
                write,
                deny,
                principal_type,
            },
            Self::Scope { name, from_file } => Command::Scope { name, from_file },
            Self::Capabilities { principal, set } => Command::Capabilities { principal, set },
            Self::Access {
                command: WorkSession::List { name },
            } => Command::Sessions { name },
            Self::Access {
                command: WorkSession::Other(command),
            } => Command::Session { command },
            Self::Handoff { command } => Command::Handoff { command },
            Self::Run { options } => Command::WorkRun { options },
        }
    }
}
