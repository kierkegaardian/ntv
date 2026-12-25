//! What a review decision will do, shown before it is applied (and by
//! `--preview`); accept shows exactly what combine would apply.
use crate::output::{Output, escaped};
use crate::review_args::Decision;
use crate::review_view::details;
use ntv_core::Context;
use serde_json::json;

/// What a decision will do, shown before it is applied (and by --preview).
pub fn preview(c: &Context, action: &Decision) -> ntv_core::Result<Output> {
    let name = action.work().unwrap_or_default();
    let decision = match action {
        Decision::SendBack { .. } => ntv_core::ReviewDecision::SendBack,
        _ => ntv_core::ReviewDecision::Discard,
    };
    match action {
        Decision::SendBack { note, .. } => drop(ntv_core::check_note(note, true)?),
        Decision::Discard { note, .. } => drop(ntv_core::check_note(
            note.as_deref().unwrap_or_default(),
            false,
        )?),
        _ => {}
    }
    let item = match action {
        Decision::Accept { .. } => c.review_acceptable(name)?,
        _ => c.review_decidable(name, decision)?,
    };
    let mut lines = details(&item)?;
    let mut plan = None;
    if matches!(action, Decision::Accept { .. }) {
        // Exactly what combine would apply (decided conflicts included).
        let (changes, conflicts) = c.accept_plan(name)?;
        if conflicts.is_empty() {
            lines.push(format!(
                "Accept applies these {} change(s) to the project's files:",
                changes.len()
            ));
            for f in &changes {
                lines.push(format!("  {}: {}", f.kind, escaped(&f.path)));
            }
        } else {
            lines.push(
                "Accept changes no files yet. Decide these conflicts before applying the proposal:"
                    .into(),
            );
            lines.extend(conflicts.iter().map(|p| format!("  {}", escaped(p))));
        }
        plan = Some(json!({"changes":changes,"conflicts":conflicts}));
    }
    lines.push(match action {
        Decision::Accept { .. } => "Overlapping edits become conflicts you decide. Deleted or replaced files keep their earlier content in history (ntv restore).".into(),
        Decision::SendBack { note, .. } => format!(
            "Send back with the note \"{}\". The work, its saves and its directory stay as they are.",
            escaped(note.trim())
        ),
        Decision::Discard { note: Some(note), .. } if !note.trim().is_empty() => format!(
            "Discard closes the work, recording the note \"{}\". Its saves stay in history and its directory is kept.",
            escaped(note.trim())
        ),
        _ => "Discard closes the work. Its saves stay in history and its directory is kept.".into(),
    });
    let mut data = json!({"preview":item});
    if let Some(plan) = plan {
        data["plan"] = plan;
    }
    if let Decision::SendBack { note, .. }
    | Decision::Discard {
        note: Some(note), ..
    } = action
    {
        data["note"] = json!(note.trim());
    }
    Ok(Output::done(data, lines.join("\n")))
}
