use clap::Parser;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(version = env!("NTV_DISPLAY_VERSION"), about="Install an explicitly trusted offline NTV package and protect a project.",
    after_help="Exclusions are literal file/subtree paths and retain those bytes on disk. No .gitignore patterns are applied. New files that look private, such as .env or a private key, are not saved and stay on this computer; a password typed into other files is saved with them. Pause other writers during setup. Package checksums detect damage; obtain this entire package through a trusted channel.",
    group(clap::ArgGroup::new("mode").required(true).args(["project","install_only"])))]
pub struct Args {
    #[arg(long)]
    pub project: Option<PathBuf>,
    #[arg(long)]
    pub install_only: bool,
    #[arg(long)]
    pub prefix: Option<PathBuf>,
    #[arg(long, requires = "project", conflicts_with = "install_only")]
    pub store: Option<PathBuf>,
    #[arg(long)]
    pub data_dir: Option<PathBuf>,
    #[arg(
        long = "exclude",
        requires = "project",
        conflicts_with = "install_only"
    )]
    pub exclusions: Vec<String>,
    /// Read-only preflight. Does not execute candidate code or create files.
    #[arg(long)]
    pub check: bool,
    #[arg(long)]
    pub json: bool,
    /// Activate an already retained release; installation only.
    #[arg(long, requires = "install_only", conflicts_with = "project")]
    pub activate: Option<String>,
    #[arg(long)]
    pub request_id: Option<uuid::Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Inputs {
    pub project: Option<PathBuf>,
    pub project_identity: Option<(u64, u64)>,
    pub prefix: PathBuf,
    pub store: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub exclusions: Vec<String>,
    pub release: String,
    pub package: String,
}
