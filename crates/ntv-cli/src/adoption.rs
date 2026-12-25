use crate::output::{self, Output};
use std::path::Path;

pub fn run(
    from: &Path,
    command: &crate::args::Command,
    request_id: Option<uuid::Uuid>,
    json: bool,
) -> ntv_core::Result<u8> {
    let crate::args::Command::Adopt {
        preview: inspect,
        path,
        exclusions,
        plan,
        preserved_copy,
        store,
    } = command
    else {
        unreachable!()
    };
    if *inspect {
        return preview(from, path, exclusions, json);
    }
    let options = ntv_core::AdoptionOptions {
        plan: plan.clone().ok_or(ntv_core::Error::RequestMismatch)?,
        preserved_copy: preserved_copy
            .clone()
            .ok_or(ntv_core::Error::RequestMismatch)?,
        store: store.clone().ok_or(ntv_core::Error::RequestMismatch)?,
        request_id: request_id.ok_or(ntv_core::Error::RequestMismatch)?,
        exclusions: exclusions.clone(),
    };
    let (result, guard) = ntv_core::adoption_execute(from, path, &options)?;
    let output = Output::done(
        serde_json::to_value(result)?,
        "Protected this directory using the approved capture and verified preservation copy.\nOriginal Git and excluded data remain in place. Later edits are not captured by retry.\nNext safe action: ntv status",
    );
    guard.revalidate()?;
    output::print(&output.receipt("adopt"), &output.text, None, json)
}

fn preview(from: &Path, path: &Path, exclusions: &[String], json: bool) -> ntv_core::Result<u8> {
    let (r, guard) = ntv_core::adoption_preview(from, path, exclusions)?;
    let mut text = format!(
        "Adoption preview: {}\nWould capture {} files, {} bytes (sum of file lengths).\nCapture blockers: {}.\n",
        output::escaped(&r.directory.to_string_lossy()),
        r.capture_files,
        r.capture_bytes,
        r.entries
            .iter()
            .filter(|e| e.disposition == "blocked")
            .count()
    );
    for entry in &r.entries {
        if entry.disposition != "directory" {
            text.push_str(&format!(
                "  {}: {}{}\n",
                entry.disposition,
                output::escaped(&entry.path),
                entry.reason.map(|s| format!(" ({s})")).unwrap_or_default()
            ));
        }
    }
    if let Some(git) = &r.git {
        text.push_str("Git inventory (raw bytes and modes; transformations are not run):\n");
        for f in &git.files {
            text.push_str(&format!(
                "  {}: saved={}, local={}, ignore={}{}{}\n",
                output::escaped(&f.path),
                f.saved,
                f.raw_working_state,
                f.ignore_status,
                if f.index_differs_from_saved {
                    "; Git local changes retained separately"
                } else {
                    ""
                },
                if f.intent_to_add {
                    "; intent to add"
                } else {
                    ""
                }
            ));
        }
    }
    text.push_str(r.limits);
    let ready = r.capture_ready;
    let output = Output::done(serde_json::to_value(r)?, text);
    guard.revalidate()?;
    let mut receipt = output.receipt("adopt");
    if !ready {
        receipt.outcome = "failed".into();
        receipt.error = Some(
            serde_json::json!({"code":"ADOPTION_BLOCKED","message":"capture has unsupported entries","retryable":false,"next_action":"inspect blockers and select explicit safe exclusions; preserve original files"}),
        );
    }
    output::print(&receipt, &output.text, None, json)?;
    Ok(if ready { 0 } else { 1 })
}
