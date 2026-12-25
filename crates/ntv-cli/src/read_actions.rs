#[path = "history_view.rs"]
mod history_view;
use crate::args::Command;
use crate::output::{Output, escaped};
use base64::Engine;
use ntv_core::Context;
use serde_json::json;

/// Plain `ntv diff` in the project's own directory shows what a person
/// means by it: the unsaved changes if there are any, otherwise the last
/// change. Returns the line that says which. Scripts (`--json`) and work
/// directories keep the earlier meaning.
pub fn bare_diff(
    c: &Context,
    command: &mut Command,
    json_mode: bool,
) -> ntv_core::Result<Option<String>> {
    let Command::Diff {
        unsaved,
        work: None,
        from: None,
        ..
    } = command
    else {
        return Ok(None);
    };
    if json_mode {
        return Ok(None);
    }
    if c.view.work_name.is_some() {
        if *unsaved {
            return Ok(None);
        }
        let mut heading = String::from("Saved proposal compared with its starting point:");
        // The hint is optional: the saved proposal stays readable without it.
        if c.status_report().is_ok_and(|r| !r.changes.is_empty()) {
            heading
                .push_str("\nYou also have unsaved edits here. See them with ntv diff --unsaved.");
        }
        Ok(Some(heading))
    } else {
        let last = c
            .last_save()?
            .map(|l| format!("#{} \"{}\"", l.number, escaped(&l.intent)));
        let since = last
            .as_ref()
            .map_or(String::new(), |l| format!(" since {l}"));
        if *unsaved || !c.status_report()?.changes.is_empty() {
            *unsaved = true;
            return Ok(Some(format!("Unsaved changes{since}:")));
        }
        Ok(Some(match last {
            Some(l) => format!("No unsaved changes. The last change, {l}:"),
            None => "No unsaved changes. The last change:".into(),
        }))
    }
}

pub fn run(c: &Context, command: &Command) -> ntv_core::Result<Output> {
    Ok(match command {
        Command::Status => crate::status_view::run(c)?,
        Command::Works => {
            let works = c.works()?;
            let text = works
                .iter()
                .map(|w| {
                    format!(
                        "{}: {:?} — {}",
                        escaped(&w.name),
                        w.status,
                        escaped(&w.next_action)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            Output::done(json!({"works":works}), text)
        }
        Command::Inspect { name } => {
            let w = c.inspect(name)?;
            let changes = c.content_diff(false, Some(name))?;
            let conflicts = c.conflicts(name)?;
            let mut text = format!(
                "{}: {:?} — {}\nWork directory: {}\nChanged files: {}",
                escaped(&w.name),
                w.status,
                escaped(&w.intent),
                escaped(&w.directory.to_string_lossy()),
                changes.len()
            );
            for x in &conflicts {
                text.push_str(&format!(
                    "\nConflict: {} ({})",
                    escaped(&x.path),
                    if x.resolved {
                        "decided"
                    } else {
                        "decide with ntv work resolve"
                    }
                ));
            }
            // Legacy work directories (before format 3) have no review.
            let review = match c.review_item(name, false) {
                Ok(r) => Some(r),
                Err(ntv_core::Error::UpgradeRequired) => None,
                Err(e) => return Err(e),
            };
            if let Some(n) = review
                .as_ref()
                .filter(|r| r.sent_back)
                .and_then(|r| r.notes.last())
            {
                text.push_str(&format!(
                    "\nSent back by {}: {}",
                    escaped(&n.by),
                    escaped(&n.note)
                ));
            }
            text.push_str(&format!("\nNext: {}", escaped(&w.next_action)));
            Output::done(
                json!({"work":w,"changes":changes,"conflicts":conflicts,"review":review}),
                text,
            )
        }
        Command::Conflicts { name } => {
            let conflicts = c.conflicts(name)?;
            let lines = conflicts
                .iter()
                .map(|x| {
                    format!(
                        "{}: {} ({})",
                        escaped(&x.path),
                        escaped(&x.reason),
                        if x.resolved {
                            "resolved"
                        } else {
                            "choice needed"
                        }
                    )
                })
                .collect::<Vec<_>>();
            Output::done(json!({"conflicts":conflicts}), lines.join("\n"))
        }
        Command::List { path } => {
            let paths = c.list(path.as_deref())?;
            Output::done(
                json!({"paths":paths}),
                paths
                    .iter()
                    .map(|p| escaped(p))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        Command::Read {
            path,
            at,
            saves: true,
        } => crate::origins_view::run(c, path, at.as_deref())?,
        Command::Read { path, at, .. } => {
            let bytes = match at {
                Some(state) => c.read_at(path, state)?,
                None => c.read(path)?,
            };
            let mut o = Output::done(
                json!({"bytes_base64":base64::engine::general_purpose::STANDARD.encode(&bytes)}),
                "",
            );
            o.raw = Some(bytes);
            o
        }
        Command::Search { text } => {
            let matches = c.search(text)?;
            let lines = matches
                .iter()
                .map(|(p, l, t)| format!("{}:{l}:{}", escaped(p), escaped(t)))
                .collect::<Vec<_>>();
            Output::done(
                json!({"matches":matches.iter().map(|(p,l,t)|json!({"path":p,"line":l,"text":t})).collect::<Vec<_>>()}),
                lines.join("\n"),
            )
        }
        Command::Diff {
            summary,
            unsaved,
            work,
            from,
            to,
            path,
        } => {
            let changes = match (from, to) {
                (Some(a), Some(b)) => c.diff_at(a, b, path.as_deref())?,
                _ => c.content_diff(*unsaved, work.as_deref())?,
            };
            let lines = changes
                .iter()
                .map(|x| {
                    let label = format!("{}: {}", x.kind, escaped(&x.path));
                    if *summary {
                        label
                    } else {
                        format!(
                            "{label}\n{}",
                            x.patch
                                .as_deref()
                                .map(|p| {
                                    p.lines()
                                        .map(crate::output::shown_line)
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                })
                                .unwrap_or_else(|| x.manual_reason.clone().unwrap_or_default())
                        )
                    }
                })
                .collect::<Vec<_>>();
            Output::done(
                json!({"changes":changes}),
                if lines.is_empty() {
                    "No file changes.".into()
                } else {
                    lines.join("\n")
                },
            )
        }
        Command::History { options } => {
            let page = c.history_query(&options.query())?;
            let entries = page.entries;
            Output::done(
                json!({"next_offset":page.next_offset,"history":entries.iter().map(|e|{
                    let mut v = json!({"state":e.sequence,"saved":e.saved,"time":e.time,"actor":e.actor,"action":e.action,"intent":e.intent,"paths":e.paths,"archived_paths":e.archived_paths});
                    if !e.attachments.is_empty() {
                        v["attachments"] = json!(e.attachments);
                    }
                    v
                }).collect::<Vec<_>>()}),
                history_view::render(c, options)?,
            )
        }
        Command::Verify => {
            let r = c.verify()?;
            Output::done(
                json!({"snapshots":r.snapshots,"manifests":r.manifests,"objects":r.objects}),
                format!(
                    "Verified {} saves, {} file lists and {} stored files.",
                    r.snapshots, r.manifests, r.objects
                ),
            )
        }
        _ => {
            return Err(ntv_core::Error::Message(
                "unsupported inspection command".into(),
            ));
        }
    })
}
