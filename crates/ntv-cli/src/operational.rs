use crate::{
    args::Command,
    output::{self, Output},
};
use std::path::Path;

pub fn run(root: &Path, command: &Command, json: bool) -> ntv_core::Result<u8> {
    let (output, _guard) = match command {
        Command::Usage => {
            let (r, guard) = ntv_core::usage(root)?;
            let mut text = format!(
                "Local store: {} bytes in {} files (sum of file lengths).",
                r.local.bytes, r.local.files
            );
            for (category, amount) in &r.local_by_category {
                text.push_str(&format!(
                    "\n  {}: {} bytes in {} files",
                    category.replace('_', " "),
                    amount.bytes,
                    amount.files
                ));
            }
            let a = &r.archive_references;
            text.push_str(&format!("\nArchive records: {} archived, {} restored, {} deleted.\nRecorded content: {} bytes across {} distinct items; may overlap local data.\nExternal archive sizes and availability were not checked.\n{}", a.archived_records, a.restored_records, a.deleted_records, a.referenced_content_bytes, a.referenced_objects, r.limits));
            (Output::done(serde_json::to_value(r)?, text), guard)
        }
        Command::CheckBackup { file } => {
            let (r, guard) = ntv_core::check_backup(root, file)?;
            let text = format!(
                "The backup is complete and belongs to this project.\nChecked {} files, {} saves and {} embedded archives.\nRecorded deleted archives: {}. Unsaved files and previously deleted archive content are outside this backup's recovery scope.\nValidation only; no project data was written or restored.",
                r.files, r.saved_states, r.embedded_archives, r.deleted_archive_records
            );
            (Output::done(serde_json::to_value(r)?, text), guard)
        }
        Command::BackupCoverage { file, unsaved } => {
            let (r, guard) = ntv_core::backup_coverage(root, file, *unsaved)?;
            let mut text = format!(
                "Current saved work: {}.\n",
                if r.current_saved_covered {
                    "covered"
                } else {
                    "not fully covered"
                }
            );
            for state in &r.states {
                text.push_str(&format!(
                    "Saved {}: {} — {}\n",
                    state.state,
                    state.coverage,
                    output::escaped(&state.intent)
                ));
                for path in &state.archived_paths {
                    text.push_str(&format!(
                        "  Archived content needs reconnection: {}\n",
                        output::escaped(path)
                    ));
                }
                for path in &state.unavailable_paths {
                    text.push_str(&format!("  Unavailable: {}\n", output::escaped(path)));
                }
            }
            if !r.backup_only_states.is_empty() {
                text.push_str(&format!(
                    "{} saves exist only in this backup.\n",
                    r.backup_only_states.len()
                ));
            }
            text.push_str("Unsaved changes are outside native backup coverage.");
            if let Some(changes) = r.unsaved["changes"].as_array() {
                text.push_str(&format!(
                    " {} unsaved file changes observed.",
                    changes.len()
                ));
            } else {
                text.push_str(" Unsaved files were not inspected; use --unsaved to inspect the owner directory.");
            }
            (Output::done(serde_json::to_value(r)?, text), guard)
        }
        _ => return Err(ntv_core::Error::Unavailable),
    };
    output::print(&output.receipt(command.name()), &output.text, None, json)
}
