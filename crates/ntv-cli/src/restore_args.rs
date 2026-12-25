use clap::Args;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Args, Serialize)]
pub struct RestoreOptions {
    #[arg(long = "path", required_if_eq("in_place", "true"))]
    pub paths: Vec<String>,
    #[arg(default_value = "current")]
    pub state: String,
    #[arg(long, conflicts_with = "in_place")]
    pub to: Option<PathBuf>,
    #[arg(long, conflicts_with = "to")]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    #[arg(long, conflicts_with_all = ["plan", "to"])]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub preview: bool,
    #[arg(long, conflicts_with_all = ["preview", "to"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Never recorded: a confirmed run records the plan it applied.
    #[arg(long, conflicts_with_all = ["preview", "plan", "to"])]
    #[serde(skip)]
    pub yes: bool,
}

impl RestoreOptions {
    /// Without `--to`, restore brings files back in place (as `--in-place`).
    pub fn normalize(&mut self) {
        if self.to.is_none() {
            self.in_place = true;
        }
    }
    /// Scripts (`--json`) must preview, pass a plan, or say `--yes`.
    pub fn valid(&self, json: bool) -> bool {
        !self.in_place || self.preview || self.plan.is_some() || !json || self.yes
    }
    pub fn needs_confirmation(&self) -> bool {
        self.in_place && !self.preview && self.plan.is_none()
    }
}
