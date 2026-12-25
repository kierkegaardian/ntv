//! `ntv review …` and `ntv save --attach`: arguments. The queue and a work's
//! details are read-only; accept is `combine`; send-back and discard append
//! a decision. Decisions preview and ask like undo and restore.
use crate::args::{Command, Confirm};
use clap::{Subcommand, ValueEnum};
use serde::Serialize;
use std::path::PathBuf;

/// The check result a save reports with its evidence.
#[derive(Debug, Clone, Copy, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Passed,
    Failed,
}

impl Check {
    pub fn core(self) -> ntv_core::CheckResult {
        match self {
            Self::Passed => ntv_core::CheckResult::Passed,
            Self::Failed => ntv_core::CheckResult::Failed,
        }
    }
}

/// `ntv save` evidence options. Empty for a plain save, so its recorded
/// arguments are unchanged since 0.6.4.
#[derive(Debug, Clone, Default, clap::Args, Serialize)]
pub struct SaveEvidence {
    /// Only these files or folders, from the project's top folder.
    #[arg(long = "path")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[arg(long = "attach")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attach: Vec<PathBuf>,
    #[arg(long, value_enum, requires = "attach")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    /// Do not run the project's own check after this save.
    #[arg(long)]
    #[serde(skip)]
    pub no_check: bool,
    /// The MCP client's stated name (tool calls only; never a flag).
    #[arg(skip)]
    #[serde(skip)]
    pub client: Option<String>,
    /// Tool calls name project paths (relative to the directory's root);
    /// the command line names files as the caller sees them.
    #[arg(skip)]
    #[serde(skip)]
    pub project_paths: bool,
}

#[derive(Debug, Subcommand)]
pub enum ReviewCommand {
    Show {
        name: String,
    },
    Accept {
        name: String,
        #[arg(long)]
        no_check: bool,
        #[command(flatten)]
        confirm: Confirm,
    },
    SendBack {
        name: String,
        #[arg(long)]
        note: String,
        #[command(flatten)]
        confirm: Confirm,
    },
    Discard {
        name: String,
        #[arg(long)]
        note: Option<String>,
        #[command(flatten)]
        confirm: Confirm,
    },
    Attachment {
        file: String,
        #[arg(long)]
        work: Option<String>,
        #[arg(long, conflicts_with = "reference")]
        save: Option<String>,
        #[arg(long = "ref", id = "reference")]
        reference: Option<u64>,
    },
}

/// A review decision or an attachment read, after normalization.
#[derive(Debug, Serialize)]
pub enum Decision {
    Accept {
        work_name: String,
        #[serde(skip)]
        no_check: bool,
        #[serde(skip)]
        confirm: Confirm,
    },
    SendBack {
        name: String,
        note: String,
        #[serde(skip)]
        confirm: Confirm,
    },
    Discard {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(skip)]
        confirm: Confirm,
    },
    Attachment {
        file: String,
        work: Option<String>,
        save: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reference: Option<u64>,
    },
}

impl ReviewCommand {
    pub fn into_command(self) -> Command {
        let action = match self {
            Self::Show { name } => {
                return Command::Review {
                    sub: None,
                    name: Some(name),
                    all: false,
                };
            }
            Self::Accept {
                name,
                no_check,
                confirm,
            } => Decision::Accept {
                work_name: name,
                no_check,
                confirm,
            },
            Self::SendBack {
                name,
                note,
                confirm,
            } => Decision::SendBack {
                name,
                note,
                confirm,
            },
            Self::Discard {
                name,
                note,
                confirm,
            } => Decision::Discard {
                name,
                note,
                confirm,
            },
            Self::Attachment {
                file,
                work,
                save,
                reference,
            } => Decision::Attachment {
                file,
                work,
                save,
                reference,
            },
        };
        Command::Reviewed { action }
    }
}

impl Decision {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Accept { .. } => "combine",
            Self::SendBack { .. } => "send-back",
            Self::Discard { .. } => "discard",
            Self::Attachment { .. } => "review",
        }
    }

    pub fn confirm(&self) -> Option<Confirm> {
        match self {
            Self::Accept { confirm, .. }
            | Self::SendBack { confirm, .. }
            | Self::Discard { confirm, .. } => Some(*confirm),
            Self::Attachment { .. } => None,
        }
    }

    /// The work a decision is about.
    pub fn work(&self) -> Option<&str> {
        match self {
            Self::Accept { work_name: n, .. }
            | Self::SendBack { name: n, .. }
            | Self::Discard { name: n, .. } => Some(n),
            Self::Attachment { .. } => None,
        }
    }

    pub fn mutates(&self) -> bool {
        self.confirm().is_some_and(|c| !c.preview)
    }

    /// Recorded request arguments: accepting records exactly what
    /// `ntv work combine` does, so either form retries the other.
    pub fn recorded(&self) -> serde_json::Result<serde_json::Value> {
        match self {
            Self::Accept { work_name, .. } => {
                Ok(serde_json::json!({"Combine":{"work_name":work_name}}))
            }
            other => Ok(serde_json::json!({"Reviewed":other})),
        }
    }
}
