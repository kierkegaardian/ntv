use clap::{Args, Subcommand};
use serde::Serialize;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Args, Serialize)]
pub struct SessionOptions {
    #[arg(long)]
    pub scope_file: Option<PathBuf>,
    #[arg(long)]
    pub executor: Option<String>,
    #[arg(long)]
    pub provider: Option<String>,
    #[arg(long)]
    pub model: Option<String>,
}

#[derive(Debug, Subcommand, Serialize)]
pub enum SessionCommand {
    Issue {
        name: String,
        #[command(flatten)]
        options: SessionOptions,
        #[arg(long)]
        saved_only: bool,
    },
    Replace {
        id: Uuid,
        #[command(flatten)]
        options: SessionOptions,
        #[arg(long)]
        saved_only: bool,
    },
    Inspect {
        id: Uuid,
    },
    Revoke {
        id: Uuid,
    },
}

impl SessionCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Issue { .. } => "session_issue",
            Self::Replace { .. } => "session_replace",
            Self::Inspect { .. } => "session_inspect",
            Self::Revoke { .. } => "session_revoke",
        }
    }
    pub fn mutates(&self) -> bool {
        !matches!(self, Self::Inspect { .. })
    }
}

#[derive(Debug, Subcommand, Serialize)]
pub enum HandoffCommand {
    Cancel {
        id: String,
    },
    Inspect {
        id: String,
    },
    #[command(group(clap::ArgGroup::new("resolution").required(true).args(["choose","from_file","delete"])))]
    Resolve {
        id: String,
        path: PathBuf,
        #[arg(long, value_enum)]
        phase: Phase,
        #[arg(long, value_enum)]
        choose: Option<HandoffChoice>,
        #[arg(long)]
        from_file: Option<PathBuf>,
        #[arg(long)]
        delete: bool,
    },
}
#[derive(Debug, Clone, Copy, clap::ValueEnum, Serialize)]
pub enum Phase {
    Saved,
    Unsaved,
}
#[derive(Debug, Clone, Copy, clap::ValueEnum, Serialize)]
pub enum HandoffChoice {
    Refreshed,
    Captured,
}
impl HandoffCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Inspect { .. } => "handoff_inspect",
            Self::Cancel { .. } => "handoff_cancel",
            Self::Resolve { .. } => "handoff_resolve",
        }
    }
    pub fn mutates(&self) -> bool {
        !matches!(self, Self::Inspect { .. })
    }
}
