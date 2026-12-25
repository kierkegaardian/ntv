//! `ntv read` and `ntv search` answer from the last save, not from the files
//! on disk. When the files here differ, a person is told so on standard
//! error. Scripts (`--json`) get no note and no extra scan.
//!
//! The note is made only from the caller's own status (the same
//! policy-scoped scan as `ntv status`). It never opens a file itself, so it
//! cannot be steered to bytes outside the caller's view.
use crate::args::Command;
use ntv_core::Context;
use std::path::{Component, Path};

const UNSURE: &str = "Note: this answer is from the last save; unsaved edits are not included.";

/// The note for a finished human `read` (without `--at`) or `search`.
pub fn note(c: &Context, command: &Command) -> Option<String> {
    match command {
        Command::Read { path, at: None, .. } => read(c, path),
        Command::Search { .. } => search(c),
        _ => None,
    }
}

fn read(c: &Context, typed: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for part in typed.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    let path = parts.join("/");
    match c.status_report() {
        Ok(report) if report.changes.iter().any(|change| change.path == path) => Some(format!(
            "Note: this is {} as of the last save; the file here has unsaved changes (ntv diff --unsaved shows them).",
            crate::output::escaped(&path)
        )),
        Ok(report) if !report.incomplete => None,
        _ => Some(UNSURE.into()),
    }
}

/// One status scan (the same work as `ntv status`); only in human mode.
fn search(c: &Context) -> Option<String> {
    match c.status_report() {
        Ok(report) if report.changes.is_empty() && !report.incomplete => None,
        Ok(report) if !report.changes.is_empty() => Some(
            "Note: these results are from the last save; unsaved changes here were not searched (ntv diff --unsaved shows them)."
                .into(),
        ),
        _ => Some(UNSURE.into()),
    }
}
