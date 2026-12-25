use clap::Args;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Args, Debug, Serialize)]
#[command(group(clap::ArgGroup::new("selection").required(true).args(["all", "path"])))]
pub struct ArchiveOptions {
    #[arg(long)]
    pub keep_from: String,
    #[arg(long)]
    pub path: Vec<String>,
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub output: PathBuf,
}
impl ArchiveOptions {
    pub fn selection(&self) -> ntv_core::retention::ArchiveSelection {
        ntv_core::retention::ArchiveSelection {
            keep_from: self.keep_from.clone(),
            paths: self.path.clone(),
            all: self.all,
            output: self.output.clone(),
        }
    }
}
