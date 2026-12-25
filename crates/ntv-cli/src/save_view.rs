//! `ntv save` and its result, with attached evidence (0.6.9).
use crate::output::{Output, escaped};
use crate::review_args::SaveEvidence;
use ntv_core::Context;
use serde_json::json;

/// A description made from what changed: `changed a.txt, added b.txt`.
pub fn automatic(changes: &[ntv_core::Change]) -> String {
    const SHOWN: usize = 3;
    if changes.is_empty() {
        return "no file changes".into();
    }
    let named: Vec<String> = changes
        .iter()
        .take(SHOWN)
        .map(|c| format!("{} {}", c.kind, c.path))
        .collect();
    let text = match changes.len() - named.len() {
        0 => named.join(", "),
        more => format!("{} and {more} more", named.join(", ")),
    };
    if text.chars().count() <= 100 {
        return text;
    }
    // Long paths: count by kind instead.
    ["changed", "added", "removed"]
        .iter()
        .filter_map(|kind| {
            let n = changes.iter().filter(|c| c.kind == *kind).count();
            (n > 0).then(|| format!("{kind} {n} file(s)"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `ntv save` without a description: ask on a terminal (Enter accepts the
/// automatic one), otherwise describe the save from what changed. A save
/// with `--request-id` or `--json` never gets here without a description
/// (`checks::invalid`), so a retried request always names the same save.
pub fn describe(c: &Context, command: &mut crate::args::Command) -> ntv_core::Result<()> {
    use std::io::{self, BufRead, IsTerminal};
    let crate::args::Command::Save {
        description,
        evidence,
    } = command
    else {
        return Ok(());
    };
    if description.is_some() {
        return Ok(());
    }
    let report = match c.status_report() {
        Ok(report) => report,
        Err(ntv_core::Error::OperationDenied) => {
            return Err(ntv_core::Error::Message(
                "describe this save: ntv save \"what works now\"".into(),
            ));
        }
        Err(e) => return Err(e),
    };
    let mut changes = report.changes;
    if !evidence.paths.is_empty() {
        let only = evidence.paths.iter();
        let only = only.map(|p| ntv_core::project_path(std::path::Path::new(p)));
        let only = only.collect::<ntv_core::Result<Vec<_>>>()?;
        changes.retain(|c| only.iter().any(|p| ntv_core::path_covers(p, &c.path)));
    }
    let automatic = automatic(&changes);
    let mut chosen = String::new();
    if !changes.is_empty() && io::stdin().is_terminal() {
        crate::output::prompt(&format!(
            "What works now? (Enter for \"{}\"): ",
            escaped(&automatic)
        ))?;
        io::stdin().lock().read_line(&mut chosen)?;
    }
    let chosen = chosen.trim();
    *description = Some(if chosen.is_empty() {
        automatic
    } else {
        chosen.to_owned()
    });
    Ok(())
}

pub fn save(
    c: &mut Context,
    description: Option<&str>,
    e: &SaveEvidence,
) -> ntv_core::Result<Output> {
    let description = description.ok_or_else(|| {
        ntv_core::Error::Message("describe this save: ntv save \"what works now\"".into())
    })?;
    // This save counts as having seen them.
    let messages = crate::say_actions::new(c)?;
    let (s, attached) = c.save_with(
        description,
        ntv_core::SaveEvidence {
            paths: e.paths.clone(),
            files: e.attach.clone(),
            check: e.check.map(|x| x.core()),
            client: e.client.clone(),
            program: None,
        },
    )?;
    let mut data = json!({"changed":s.changed,"unchanged":s.changed == 0});
    if let Some(left) = s.left_unsaved {
        data["left_unsaved"] = json!(left);
    }
    let mut text = if s.changed == 0 {
        format!(
            "Nothing to save: no files changed since the last save.\nUnchanged: {}",
            escaped(description)
        )
    } else if !c.is_owner() {
        // A save may succeed without permission to inspect history. Its receipt
        // can then omit the optional number without failing the completed save.
        let number = c.history().ok().and_then(|history| {
            history
                .iter()
                .position(|e| e.sequence == s.sequence && e.saved)
        });
        let (label, next) = match number {
            Some(i) => (format!("Saved #{}", i + 1), " See it with ntv history."),
            None => ("Saved".to_owned(), ""),
        };
        format!(
            "{label}: {}\n{} file change(s) saved for review.{next}",
            escaped(description),
            s.changed
        )
    } else {
        // With edits left, undo would take those back first.
        let next = match s.left_unsaved {
            None | Some(0) => " To take it back: ntv undo",
            Some(_) => "",
        };
        format!(
            "Saved #{}: {}\n{} file change(s) saved.{next}",
            s.sequence,
            escaped(description),
            s.changed
        )
    };
    if let Some(left) = s.left_unsaved.filter(|left| *left > 0) {
        text.push_str(&format!(
            "\nStill unsaved: {left} other file change(s) (ntv status)"
        ));
    }
    if let Some(line) = crate::private_actions::kept(&s.private, c.is_owner()) {
        data["private"] = json!(s.private);
        text.push('\n');
        text.push_str(&line);
    }
    if !attached.is_empty() {
        data["attachments"] = json!(attached);
        text.push_str(&format!(
            "\nAttached {} file(s){}: {}",
            attached.len(),
            e.check
                .map_or(String::new(), |x| format!(" (check {})", x.core().label())),
            attached
                .iter()
                .map(|n| escaped(n))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some((line, messages)) = messages {
        data["messages"] = messages;
        text.push('\n');
        text.push_str(&line);
    }
    Ok(Output::done(data, text))
}

#[cfg(test)]
mod tests {
    use super::automatic;
    use ntv_core::Change;

    fn changes(items: &[(&'static str, &str)]) -> Vec<Change> {
        items
            .iter()
            .map(|(kind, path)| Change {
                path: (*path).to_owned(),
                kind,
            })
            .collect()
    }

    #[test]
    fn automatic_description_names_what_changed() {
        assert_eq!(automatic(&[]), "no file changes");
        assert_eq!(
            automatic(&changes(&[("changed", "a.txt"), ("added", "b.txt")])),
            "changed a.txt, added b.txt"
        );
        let many = changes(&[
            ("changed", "a"),
            ("added", "b"),
            ("removed", "c"),
            ("added", "d"),
            ("added", "e"),
        ]);
        assert_eq!(automatic(&many), "changed a, added b, removed c and 2 more");
        // Long paths are counted by kind instead of listed.
        let long = "d/".repeat(60);
        let deep = changes(&[("changed", &long), ("added", "b"), ("added", "c")]);
        assert_eq!(automatic(&deep), "changed 1 file(s), added 2 file(s)");
    }
}
