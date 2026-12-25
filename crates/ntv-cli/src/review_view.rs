//! `ntv review` output and review decisions.
use crate::output::{Output, escaped, shown_line};
use crate::review_args::Decision;
use ntv_core::{Context, ReviewItem};
use serde_json::json;

fn state_words(state: &str) -> &'static str {
    match state {
        "awaiting_save" => "nothing saved yet",
        "ready" => "ready for review",
        "no_changes" => "no saved file changes",
        "sent_back" => "sent back, waiting for a new save",
        "conflicts" => "conflicts to decide",
        "refresh_needed" => "needs the project's latest saves",
        "decision_needed" => "access replacement to decide",
        "accepted" => "accepted",
        "discarded" => "discarded (kept in history)",
        _ => "closed",
    }
}

fn author_line(item: &ReviewItem) -> String {
    let a = &item.author;
    let mut labels = Vec::new();
    for (what, value) in [
        ("model", &a.model),
        ("provider", &a.provider),
        ("runs as", &a.executor),
        ("client", &a.client),
        ("command", &a.program),
    ] {
        if let Some(v) = value {
            labels.push(format!("{what} {}", escaped(v)));
        }
    }
    let labels = if labels.is_empty() {
        String::new()
    } else {
        format!(" ({})", labels.join(", "))
    };
    format!(
        "By {} {}{labels}; recorded labels, not verified identity",
        a.kind,
        escaped(&a.name)
    )
}

fn check_line(item: &ReviewItem) -> String {
    match (item.test.status, item.test.save) {
        ("not_recorded", _) => "Check: not recorded".into(),
        (status, Some(n)) => format!("Check: {status} (reported with save #{n})"),
        (status, None) => format!("Check: {status}"),
    }
}

fn summary(item: &ReviewItem) -> Vec<String> {
    let mut lines = vec![
        format!(
            "  {}: {} — {}",
            escaped(&item.name),
            escaped(&item.intent),
            state_words(item.state)
        ),
        format!("    {}", author_line(item)),
        format!(
            "    Files: {} changed; {}; conflicts: {}; evidence: {} file(s)",
            item.files.len(),
            check_line(item).to_lowercase(),
            if item.conflicts.is_empty() {
                "none".to_owned()
            } else {
                item.conflicts.len().to_string()
            },
            item.attachments.len()
        ),
    ];
    if let Some(n) = item.notes.last().filter(|_| item.sent_back) {
        let first = n.note.lines().next().unwrap_or_default();
        lines.push(format!("    Sent back: {}", shown_line(first)));
    }
    lines.push(format!("    Next: {}", escaped(&item.next_action)));
    lines
}

/// The details of one work (text), without its diff.
pub fn details(item: &ReviewItem) -> ntv_core::Result<Vec<String>> {
    let mut lines = vec![
        format!(
            "{}: {} — {}",
            escaped(&item.name),
            escaped(&item.intent),
            state_words(item.state)
        ),
        author_line(item),
        match &item.last_save {
            Some(t) => format!(
                "Saves: {}, last {}",
                item.saves,
                crate::status_view::local_time(t)?
            ),
            None => "Saves: none yet".into(),
        },
        check_line(item),
    ];
    if item.conflicts.is_empty() {
        lines.push("Recorded conflicts: none".into());
    } else {
        lines.push("Conflicts to decide:".into());
        lines.extend(item.conflicts.iter().map(|p| format!("  {}", escaped(p))));
    }
    if !item.attachments.is_empty() {
        lines.push("Evidence:".into());
        for a in &item.attachments {
            let save = match (a.save, a.entry) {
                (Some(n), _) => format!("save #{n}"),
                (None, Some(n)) => format!("unchanged save #{n}"),
                (None, None) => "a save not in your history".into(),
            };
            let check = a.check.map_or(String::new(), |c| format!(", check {c}"));
            lines.push(format!(
                "  {}. {} ({} bytes{check}; {save})",
                a.reference,
                escaped(&a.name),
                a.size
            ));
        }
    }
    if !item.notes.is_empty() {
        lines.push("Review notes:".into());
        for n in &item.notes {
            let when = crate::status_view::local_time(&n.time)?;
            let what = if n.decision == "sent_back" {
                "sent back"
            } else {
                n.decision
            };
            let mut note = n.note.lines().map(shown_line);
            lines.push(format!(
                "  {when} {what} by {}: {}",
                escaped(&n.by),
                note.next().unwrap_or_default()
            ));
            lines.extend(note.map(|line| format!("    {line}")));
        }
    }
    Ok(lines)
}

pub fn show(c: &Context, name: Option<&str>, all: bool) -> ntv_core::Result<Output> {
    let Some(name) = name else {
        let items = c.review_queue(all)?;
        let mut lines = vec![if items.is_empty() {
            "No work is waiting for review.".to_owned()
        } else if all {
            format!("Work, including accepted and closed: {}", items.len())
        } else if c.is_owner() && items.iter().any(|i| i.state == "awaiting_save") {
            format!("Open work: {}", items.len())
        } else if c.is_owner() {
            format!("Work to review: {}", items.len())
        } else {
            "Your work:".into()
        }];
        for item in &items {
            lines.extend(summary(item));
        }
        return Ok(Output::done(json!({"review":items}), lines.join("\n")));
    };
    let item = c.review_item(name, true)?;
    let changes = c.content_diff(false, Some(name))?;
    let mut lines = details(&item)?;
    lines.push(format!("Changes: {} file(s)", changes.len()));
    for x in &changes {
        lines.push(format!("{}: {}", x.kind, escaped(&x.path)));
        let body = x
            .patch
            .as_deref()
            .map(|p| p.lines().map(escaped).collect::<Vec<_>>().join("\n"))
            .unwrap_or_else(|| x.manual_reason.clone().unwrap_or_default());
        if !body.is_empty() {
            lines.push(body);
        }
    }
    if !item.attachments.is_empty() {
        lines.push(format!(
            "Read evidence: ntv review attachment FILE --work {} --ref N",
            escaped(name)
        ));
    }
    lines.push(format!("Next: {}", escaped(&item.next_action)));
    Ok(Output::done(
        json!({"work":item,"changes":changes}),
        lines.join("\n"),
    ))
}

pub fn decide(c: &mut Context, action: &Decision) -> ntv_core::Result<Output> {
    if action.confirm().is_some_and(|x| x.preview) {
        return crate::review_preview::preview(c, action);
    }
    Ok(match action {
        Decision::Accept { work_name, .. } => {
            c.review_acceptable(work_name)?;
            // Test hook (debug builds): an edit after the last check.
            #[cfg(debug_assertions)]
            if let Some(path) = std::env::var_os("NTV_TEST_ACCEPT_EDIT") {
                std::fs::write(c.root.join(path), b"edited after the check\n")?;
            }
            crate::actions::combine_output(c.accept(work_name)?, work_name)
        }
        Decision::SendBack { name, note, .. } => {
            c.send_back(name, note)?;
            Output::done(
                json!({"work":{"name":name,"state":"sent_back"}}),
                format!(
                    "Sent `{}` back with your note. Nothing in it changed; it is ready for review again after a new save.",
                    escaped(name)
                ),
            )
        }
        Decision::Discard { name, note, .. } => {
            let last = c.review_item(name, false)?.last_save_number;
            c.discard(name, note.as_deref().unwrap_or_default())?;
            let back = match last {
                Some(n) => {
                    format!("bring files back with: ntv restore '#{n}' --path FILE (or --to DIR)")
                }
                None => "it had no saves of its own".into(),
            };
            Output::done(
                json!({"work":{"name":name,"state":"discarded","last_save":last}}),
                format!(
                    "Discarded `{}`. Its saves stay in history and its directory is kept; {back}.",
                    escaped(name)
                ),
            )
        }
        Decision::Attachment {
            file,
            work,
            save,
            reference,
        } => {
            let bytes = c.attachment(file, work.as_deref(), save.as_deref(), *reference)?;
            let mut o = Output::done(
                json!({"bytes_base64":base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes)}),
                "",
            );
            o.raw = Some(bytes);
            o
        }
    })
}
