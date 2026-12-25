//! `ntv sync`: arguments.
use clap::Subcommand;
use ntv_core::SyncPlace;
use std::path::{Path, PathBuf};

#[derive(Debug, clap::Args)]
pub struct SyncOptions {
    #[arg(long)]
    pub to: Option<String>,
    #[arg(long, requires = "to")]
    pub ssh: Option<String>,
    #[arg(long, conflicts_with_all = ["mine", "theirs"])]
    pub take_theirs: bool,
    #[arg(long, value_name = "PATH")]
    pub mine: Vec<String>,
    #[arg(long, value_name = "PATH")]
    pub theirs: Vec<String>,
    #[arg(long)]
    pub no_check: bool,
}

#[derive(Debug, Subcommand)]
pub enum SyncCommand {
    Get {
        place: String,
        directory: PathBuf,
        #[arg(long)]
        ssh: Option<String>,
        #[arg(long = "as")]
        name: Option<String>,
    },
}

/// Paths from the project's top folder, as everywhere.
fn named(paths: &[String]) -> ntv_core::Result<Vec<String>> {
    let tidy = |p: &String| ntv_core::project_path(Path::new(p));
    paths.iter().map(tidy).collect()
}

impl SyncOptions {
    pub fn core(&self, cwd: &Path) -> ntv_core::Result<ntv_core::SyncOptions> {
        let to = self
            .to
            .as_deref()
            .map(|to| SyncPlace::parse(to, self.ssh.as_deref(), cwd))
            .transpose()?;
        Ok(ntv_core::SyncOptions {
            to,
            take_theirs: self.take_theirs,
            mine: named(&self.mine)?,
            theirs: named(&self.theirs)?,
            send: ntv_core::SyncSend::All,
            unfinished: self.no_check,
        })
    }
}
