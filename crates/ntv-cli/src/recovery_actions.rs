use crate::output::{self, Output};
use std::path::Path;

/// `ntv admin resume`: finish an interrupted operation (owner only).
pub fn resume(cwd: &Path, keep_edits: bool, json: bool) -> ntv_core::Result<u8> {
    let r = if keep_edits {
        ntv_core::resume_keeping_edits(cwd)?
    } else {
        ntv_core::resume(cwd)?
    };
    let mut text = String::from(if r.recovery_pending {
        "The interrupted operation is still unfinished. Run ntv doctor to see what blocks it."
    } else if r.requires_request_retry {
        "Finished the prepared part. Run the interrupted command again to complete it, with the same --request-id if you gave one (NTV finds the request itself when it chose the ID)."
    } else {
        "Finished the interrupted operation; no files were discarded."
    });
    for work in &r.pending_access_replacements {
        text.push_str(&format!(
            "\nAn access replacement for {} is still pending: ntv work handoff inspect {}",
            output::escaped(work),
            output::escaped(work)
        ));
    }
    if !r.kept_edits.is_empty() {
        text.push_str("\nLeft as you had them (now unsaved changes):");
        for path in &r.kept_edits {
            text.push_str(&format!(
                "\n  {}",
                output::escaped(&path.display().to_string())
            ));
        }
    }
    let o = Output::done(serde_json::to_value(&r)?, text);
    let mut receipt = o.receipt("resume");
    if r.recovery_pending {
        receipt.outcome = "incomplete".into();
    }
    output::print(&receipt, &o.text, None, json)?;
    Ok(if r.recovery_pending { 5 } else { 0 })
}
