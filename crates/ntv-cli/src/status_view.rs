//! `ntv status`: the one dashboard. Each item names the command that acts on it.
use crate::output::{Output, escaped};
use ntv_core::{Context, Error};
use serde_json::{Value, json};

/// Local "YYYY-MM-DD HH:MM" for a recorded RFC 3339 time.
pub fn local_time(value: &str) -> ntv_core::Result<String> {
    ntv_core::local_minute(value)
        .ok_or_else(|| ntv_core::Error::Integrity("invalid history timestamp".into()))
}

struct WorkItem {
    name: String,
    intent: String,
    status: &'static str,
    /// The 0.6.8 `next_action` (unchanged in JSON).
    command: String,
    /// Review state and route (0.6.9) for work waiting for review.
    review: Option<(&'static str, String)>,
}

fn work_items(c: &Context) -> ntv_core::Result<Vec<WorkItem>> {
    if !c.is_owner() {
        return Ok(Vec::new());
    }
    // One pass over the history for every open work.
    let states: std::collections::HashMap<_, _> = c
        .review_queue(false)?
        .into_iter()
        .map(|i| (i.name, (i.state, i.sent_back, i.next_action)))
        .collect();
    let mut items = Vec::new();
    for w in c.works()? {
        let name = escaped(&w.name);
        let (status, command) = if w.pending_handoff.is_some() {
            (
                "decision_needed",
                format!("ntv work handoff inspect {name}"),
            )
        } else {
            match (w.status, states.get(&w.name)) {
                (ntv_core::SessionStatus::Conflicted, _) => {
                    ("conflicts", format!("ntv work show {name}"))
                }
                (ntv_core::SessionStatus::Active, _) if w.refresh_required => {
                    ("refresh_needed", format!("ntv work refresh {name}"))
                }
                (ntv_core::SessionStatus::Active, Some(("awaiting_save", _, next))) => {
                    ("awaiting_save", escaped(next))
                }
                (ntv_core::SessionStatus::Active, _) => (
                    "review",
                    format!("ntv diff --work {name}, then ntv work combine {name}"),
                ),
                _ => continue,
            }
        };
        // A decision or conflict waiting for the owner comes first; sent
        // back stays as review_state only.
        let owner_turn = matches!(status, "decision_needed" | "conflicts");
        // Conflicts all decided: the review route (refresh or accept) leads.
        let decided = status == "conflicts"
            && states
                .get(&w.name)
                .is_some_and(|(state, _, _)| *state != "conflicts");
        let review = match states.get(&w.name) {
            Some((_, true, _)) if owner_turn && !decided => Some(("sent_back", command.clone())),
            Some((state, _, next)) if decided => Some((*state, escaped(next))),
            Some(&(state, true, _)) => Some((
                "sent_back",
                if state == "refresh_needed" {
                    format!("ntv work refresh {name}, then wait for a new save in the work")
                } else {
                    format!("waiting for a new save in the work (ntv review {name})")
                },
            )),
            Some((state, false, next)) if status == "review" => Some((
                *state,
                match *state {
                    "ready" => format!("ntv review {name}, then ntv review accept {name}"),
                    _ => escaped(next),
                },
            )),
            _ => None,
        };
        items.push(WorkItem {
            name: w.name,
            intent: w.intent,
            status,
            command,
            review,
        });
    }
    Ok(items)
}

/// Saving works with another data directory; sync settings and agent work are
/// not found there, so their absence must not look like there are none.
fn other_data_directory(c: &Context) -> ntv_core::Result<Option<(String, Value)>> {
    if !c.is_owner() {
        return Ok(None);
    }
    let Err(why) = c.require_its_data_directory() else {
        return Ok(None);
    };
    let in_use = ntv_core::data_location::default_data_root()?;
    let shown = escaped(&in_use.display().to_string());
    let mut data = json!({"in_use":in_use.to_string_lossy(),"matches_project":null});
    let (problem, action) = match &why {
        Error::OtherDataDirectory(_) => {
            data["matches_project"] = json!(false);
            (escaped(&why.to_string()), RIGHT_ONE)
        }
        Error::DataDirectoryPath(_, real) => {
            data["real_path"] = json!(real.to_string_lossy());
            (escaped(&why.to_string()), LINKED)
        }
        // A registry that cannot be read is told here; it never hides the status.
        _ => (
            format!(
                "NTV is using the data directory {shown}, and cannot read its list of projects ({})",
                escaped(&why.to_string())
            ),
            RIGHT_ONE,
        ),
    };
    Ok(Some((format!("{problem}.\n  {action}."), data)))
}

const LINKED: &str =
    "Set NTV_DATA_DIR to its real path; NTV cannot save changed files or sync through a link";
const RIGHT_ONE: &str = "Saving works here; sync and new agent work need the right one: set NTV_DATA_DIR to the data directory this project was started with (unset it if that was the usual one)";

pub fn run(c: &Context) -> ntv_core::Result<Output> {
    c.clear_stopped_runs();
    let report = c.status_report()?;
    let last = c.last_save()?;
    let work = work_items(c)?;
    let mut lines = Vec::new();
    if let Some(l) = &last {
        lines.push(format!(
            "Last save: #{} \"{}\" ({})",
            l.number,
            escaped(&l.intent),
            local_time(&l.time)?
        ));
    }
    if report.changes.is_empty() && report.diagnostics.is_empty() {
        lines.push("No unsaved changes.".into());
    } else if !report.changes.is_empty() {
        lines.push(format!("Unsaved changes: {}", report.changes.len()));
        for x in &report.changes {
            lines.push(format!("  {}: {}", x.kind, escaped(&x.path)));
        }
    }
    for d in &report.diagnostics {
        lines.push(format!("  {}: {} — {}", d.code, d.path, d.reason));
    }
    if report.incomplete {
        lines.push(
            "  Status is incomplete. Fix or leave out (ntv ignore) these entries before saving."
                .into(),
        );
    } else if !report.changes.is_empty() {
        lines.push("  Save them: ntv save \"what works now\" (or undo them: ntv undo; they stay in history)".into());
    }
    if report.diagnostics_truncated {
        lines.push("  More entries were left out.".into());
    }
    let sent_back = |w: &&WorkItem| {
        w.review.as_ref().is_some_and(|r| r.0 == "sent_back")
            && !matches!(w.status, "decision_needed" | "conflicts")
    };
    for (title, wanted) in [
        ("Agent work with nothing saved yet", &["awaiting_save"][..]),
        ("Agent work to review", &["review"][..]),
        ("Agent work to refresh", &["refresh_needed"][..]),
        ("Sent back, waiting for the agent", &["sent_back"][..]),
        (
            "Waiting for your decision",
            &["conflicts", "decision_needed"][..],
        ),
    ] {
        let items: Vec<_> = work
            .iter()
            .filter(|w| match wanted {
                ["sent_back"] => sent_back(w),
                _ => wanted.contains(&w.status) && !sent_back(w),
            })
            .collect();
        if !items.is_empty() {
            lines.push(format!("{title}: {}", items.len()));
        }
        for w in items {
            lines.push(format!("  {}: {}", escaped(&w.name), escaped(&w.intent)));
            let next = w.review.as_ref().map_or(&w.command, |r| &r.1);
            lines.push(format!("    Next: {next}"));
        }
    }
    let elsewhere = other_data_directory(c)?;
    if let Some((line, _)) = &elsewhere {
        lines.push(line.clone());
    }
    // Not looked up elsewhere: another copy of this project may sync from there.
    let sync = match elsewhere {
        None => crate::sync_actions::status(c)?,
        Some(_) => None,
    };
    if let Some((line, _)) = &sync {
        lines.push(line.clone());
    }
    let check = crate::check_actions::status(c)?;
    if let Some((line, _)) = &check {
        lines.push(line.clone());
    }
    for d in &report.excluded {
        lines.push(format!("Not saved: {} — {}", d.path, d.reason));
    }
    let private = crate::private_actions::status(c)?;
    if let Some((line, _)) = &private {
        lines.push(line.clone());
    }
    let notice = c.review_notice()?;
    if let Some(n) = &notice {
        lines.push(format!("Sent back by {}:", escaped(&n.by)));
        let note = n.note.lines().map(crate::output::shown_line);
        lines.extend(note.map(|line| format!("  {line}")));
        lines.push("  Address the note, then save again.".into());
    }
    let messages = crate::say_actions::new(c)?;
    if let Some((line, _)) = &messages {
        lines.push(line.clone());
    }
    let mut data = serde_json::to_value(&report)?;
    data["last_save"] = json!(last);
    data["work_waiting"] = Value::Array(
        work.iter()
            .map(|w| {
                let mut v = json!({"name":w.name,"intent":w.intent,"status":w.status,"next_action":w.command});
                if let Some((state, next)) = &w.review {
                    v["review_state"] = json!(state);
                    v["review_next_action"] = json!(next);
                }
                v
            })
            .collect(),
    );
    if let Some((_, sync)) = sync {
        data["sync"] = sync;
    }
    if let Some((_, check)) = check {
        data["check"] = check;
    }
    if let Some((_, private)) = private {
        data["private"] = private;
    }
    if let Some((_, messages)) = messages {
        data["messages"] = messages;
    }
    if let Some((_, problem)) = elsewhere {
        data["data_directory"] = problem;
    }
    if c.view.work_name.is_some() {
        data["review"] = json!(notice);
    }
    let mut out = Output::done(data, lines.join("\n"));
    if report.incomplete {
        out.outcome = "incomplete";
    }
    Ok(out)
}
