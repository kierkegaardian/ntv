//! `ntv history` for a person: newest first, saves only unless `--details`.
use crate::{history_args::HistoryOptions, output::escaped};
use ntv_core::Context;

/// Files listed under one save before "and N more".
const MOST_FILES: usize = 5;

pub fn render(c: &Context, options: &HistoryOptions) -> ntv_core::Result<String> {
    let page = c.history_query_display(&options.query(), true, options.details)?;
    let mut lines = Vec::new();
    for e in page.entries {
        let label = if e.saved {
            format!("#{}", e.sequence)
        } else {
            "Operation".into()
        };
        lines.push(format!(
            "{label}  {}{}",
            escaped(&e.intent),
            if e.archived_paths.is_empty() {
                ""
            } else {
                " [older content archived]"
            }
        ));
        lines.push(format!(
            "  {} · {} · {}",
            crate::status_view::local_time(&e.time)?,
            escaped(&e.actor),
            escaped(&e.action.replace("session_", "access ").replace('_', " "))
        ));
        // A big save does not bury the rest; --details lists every file.
        let shown = if options.details {
            e.paths.len()
        } else {
            MOST_FILES
        };
        // Files the `--path` filter asked about come first, so they are
        // never the ones left out.
        let mut paths: Vec<&String> = e.paths.iter().collect();
        if let Some(wanted) = options.path() {
            let wanted = wanted.trim_end_matches('/').to_owned();
            paths.sort_by_key(|p| {
                !(**p == wanted
                    || p.strip_prefix(&wanted)
                        .is_some_and(|rest| rest.starts_with('/')))
            });
        }
        for p in paths.into_iter().take(shown) {
            lines.push(format!("  {}", escaped(p)));
        }
        if e.paths.len() > shown {
            lines.push(format!(
                "  and {} more file(s) (repeat this command with --details to list them)",
                e.paths.len() - shown
            ));
        }
        for a in e.attachments {
            lines.push(format!("  attached: {}", escaped(&a)));
        }
    }
    if lines.is_empty() {
        lines.push("No matching history.".into());
    }
    if let Some(offset) = page.next_offset {
        lines.push(format!(
            "Older entries: repeat this command with --offset {offset}"
        ));
    }
    Ok(lines.join("\n"))
}
