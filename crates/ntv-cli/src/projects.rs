use crate::output::{self, Output};
use std::path::{Path, PathBuf};

pub fn run(root: &Path, selections: &[PathBuf], json: bool) -> ntv_core::Result<u8> {
    let (report, guard) = ntv_core::projects(root, selections)?;
    let mut lines = vec!["Projects with verified owner directories:".to_owned()];
    for project in &report.projects {
        lines.push(format!(
            "{}: {}",
            output::escaped(&project.name),
            project.code
        ));
        lines.push(format!(
            "  Store: {} (format {}, {})",
            output::escaped(&project.store.display().to_string()),
            project.store_format,
            project.compatibility
        ));
        if let Some(saved) = &project.saved {
            lines.push(format!(
                "  Last save #{} at {}: {}",
                saved.state,
                output::escaped(&saved.time),
                output::escaped(&saved.intent)
            ));
        } else {
            lines.push("  Last save: unavailable".into());
        }
        for directory in &project.owner_directories {
            lines.push(format!(
                "  {}: {}\n    {}",
                output::escaped(&directory.directory.display().to_string()),
                directory.code,
                directory.next_action
            ));
        }
        if project.compatibility == "UPGRADE_REQUIRED" {
            lines.push(format!("  {}", project.compatibility_next_action));
        }
        lines.push(format!("  {}", project.next_action));
    }
    if report.projects.is_empty() {
        lines.push("No verified owner projects to display.".into());
    }
    lines.push(report.limits.into());
    let output = Output::done(serde_json::to_value(&report)?, lines.join("\n"));
    guard.revalidate()?;
    output::print(&output.receipt("projects"), &output.text, None, json)
}
