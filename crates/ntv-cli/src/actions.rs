use crate::args::{Choice, Command, PrincipalType};
use crate::output::{Output, escaped};
use ntv_core::{CombineResult, ConflictResolution, Context, Error, PrincipalKind, RuleEffect};
use serde_json::json;

pub fn run(
    c: &mut Context,
    command: &Command,
    accepted: Option<&ntv_core::NavigationPreview>,
) -> ntv_core::Result<Output> {
    if let Some(result) = crate::archive_actions::run(c, command) {
        return result;
    }
    Ok(match command {
        Command::Save {
            description,
            evidence,
        } => crate::save_view::save(c, description.as_deref(), evidence)?,
        Command::Say { text } => crate::say_actions::run(c, text.as_deref())?,
        Command::Review { name, all, .. } => crate::review_view::show(c, name.as_deref(), *all)?,
        Command::Reviewed { action } => crate::review_view::decide(c, action)?,
        Command::Undo { .. } | Command::Redo { .. } => {
            let redo = matches!(command, Command::Redo { .. });
            let edits_back = redo
                && match accepted {
                    Some(preview) => preview.restores_unsaved,
                    None => c.redo_restores_unsaved().unwrap_or(false),
                };
            let r = match accepted {
                Some(preview) => c.navigate_previewed(redo, preview)?,
                None if redo => c.redo()?,
                None => c.undo()?,
            };
            Output::done(
                json!({"changed":r.changed}),
                if edits_back {
                    "Your unsaved edits are back, still unsaved: save them to keep them (ntv save). ntv undo takes them away again."
                } else if redo {
                    "Redid the change. Nothing was lost; ntv undo reverses it."
                } else {
                    "Undid the change. Nothing was lost; ntv redo brings it back."
                },
            )
        }
        Command::Upgrade { store } => {
            // The backup it takes first is kept with this project's data.
            // A store named by its path is upgraded wherever it is.
            if store.is_none() {
                c.require_its_data_directory()?;
            }
            let backup = c.upgrade()?;
            let text = if backup.is_some() {
                "History is upgraded: saves now keep file permissions and store only changed folders. Earlier saves still restore as 0600 (0700 if executable). NTV 0.6.9 and older cannot read it; the backup taken first can restore the previous format."
            } else {
                "History is already in the current format; nothing changed."
            };
            Output::done(
                json!({"backup":backup,"format":crate::interface::WRITE_FORMAT,"legacy_executable_metadata":"unknown"}),
                text,
            )
        }
        Command::Share {
            path,
            principal,
            read,
            write,
            deny,
            principal_type,
        } => {
            c.share(
                path,
                principal,
                match principal_type {
                    PrincipalType::Human => PrincipalKind::Human,
                    PrincipalType::Agent => PrincipalKind::Agent,
                },
                if *deny {
                    RuleEffect::Deny
                } else {
                    RuleEffect::Allow
                },
                *read,
                *write,
            )?;
            Output::done(
                json!({}),
                format!(
                    "Updated access for {}.\nThese permissions apply through NTV on one trusted computer. Programs running as the same user can still read NTV's history directly; use an operating-system sandbox for untrusted agents.",
                    escaped(principal)
                ),
            )
        }
        Command::Work {
            intent,
            principal,
            name,
            options,
            ..
        } => {
            let missing = || {
                Error::Message(
                    "describe the work and say who does it: ntv work new \"intent\" --with NAME"
                        .into(),
                )
            };
            let intent = intent.as_deref().ok_or_else(missing)?;
            let principal = principal.as_deref().ok_or_else(missing)?;
            let w = c.work_scoped(
                intent,
                principal,
                name.as_deref(),
                crate::session_actions::scope_file(options.scope_file.as_deref())?,
                crate::session_actions::identity(options),
            )?;
            let session = c
                .execution_sessions(&w.name)
                .and_then(|s| {
                    let session = s.first().ok_or(Error::Unavailable)?;
                    crate::session_actions::session_json(c, session)
                })
                .map_err(crate::ran)?;
            Output::done(
                json!({"work":{"name":w.name,"directory":w.path},"session":session}),
                format!(
                    "Started work `{}` for {}.\nWork directory: {}\nSave there with: ntv save \"what changed\"; review it here with: ntv status",
                    escaped(&w.name),
                    escaped(principal),
                    escaped(&w.path.to_string_lossy())
                ),
            )
        }
        Command::Close { name } => {
            c.close(name)?;
            Output::done(
                json!({"work":{"name":name,"status":"closed"}}),
                "Closed the work; its directory and history are kept.",
            )
        }
        Command::Refresh { name } => {
            let mut o = combine_output(c.refresh(name)?, name);
            if o.outcome == "completed" {
                o.text = vec![format!(
                    "Updated `{}`. Check and save its changes before combining.",
                    escaped(name)
                )];
            }
            o
        }
        Command::Combine { work_name, .. } => combine_output(c.combine(work_name)?, work_name),
        Command::Resolve {
            work_name,
            path,
            choose,
            from_file,
            delete,
        } => {
            if let Some(file) = from_file {
                c.resolve_file(work_name, path, file)?;
            } else {
                let resolution = if *delete {
                    ConflictResolution::Delete
                } else {
                    match choose {
                        Some(Choice::Project) => ConflictResolution::Project,
                        Some(Choice::Work) => ConflictResolution::Work,
                        None => {
                            return Err(Error::Message(
                                "choose a side, a supplied file, or deletion".into(),
                            ));
                        }
                    }
                };
                c.resolve(work_name, path, resolution)?;
            }
            Output::done(
                json!({}),
                format!(
                    "Recorded the decision. When all are decided, run: ntv work combine {}",
                    escaped(work_name)
                ),
            )
        }
        Command::Ignore { path, list, remove } => {
            if *list {
                let paths = c.ignored_paths()?;
                Output::done(
                    json!({"paths":paths}),
                    if paths.is_empty() {
                        "Nothing is left out of saves. To leave a file or folder out: ntv ignore PATH"
                            .to_owned()
                    } else {
                        paths
                            .iter()
                            .map(|p| escaped(p))
                            .collect::<Vec<_>>()
                            .join("\n")
                    },
                )
            } else {
                let path = path
                    .as_deref()
                    .ok_or_else(|| Error::Message("supply a path or --list".into()))?;
                let stopped = c.ignore(path, *remove)?;
                let shown = escaped(&path.display().to_string());
                Output::done(
                    json!({"stopped_saving":stopped}),
                    match (*remove, stopped) {
                        (true, _) => {
                            format!("No longer ignored: {shown}. Your next save has it again.")
                        }
                        (false, 0) => format!("Left out of saves from now on: {shown}"),
                        (false, n) => format!(
                            "Left out of saves from now on: {shown}. {n} file(s) of it were saved before; they stay on this computer, and in earlier saves."
                        ),
                    },
                )
            }
        }
        Command::Private { path, remove } => {
            return crate::private_actions::run(c, path.as_deref(), *remove);
        }
        Command::Restore { options } => return crate::restore_actions::run(c, options),
        Command::Artifact { to } => {
            c.publish("artifact", None, to)?;
            Output::done(
                json!({"destination":to}),
                "Copied the files you may see into the new directory.",
            )
        }
        Command::Backup { output, .. } => {
            c.publish("backup", None, output)?;
            Output::done(
                json!({"destination":output}),
                "Wrote a complete backup file. Check it with: ntv admin backup check FILE",
            )
        }
        Command::ExportGit { destination } => {
            c.publish("export-git", None, destination)?;
            Output::done(
                json!({"destination":destination}),
                "Created a Git repository with one commit containing a snapshot of the saved files you may see. To keep saved history, the owner can run ntv backup --output FILE.",
            )
        }
        Command::Forget { preview: true, .. } => {
            Output::done(json!({"preview":c.forget_preview()?}), c.forget_preview()?)
        }
        Command::Forget { .. } => {
            return Err(Error::Message(
                "permanent history deletion is outside this qualification milestone".into(),
            ));
        }
        Command::Handoff { .. }
        | Command::Scope { .. }
        | Command::Capabilities { .. }
        | Command::Sessions { .. }
        | Command::Session { .. } => return crate::session_actions::run(c, command),
        _ => return crate::read_actions::run(c, command),
    })
}

pub(crate) fn combine_output(result: CombineResult, name: &str) -> Output {
    match result {
        CombineResult::Combined { changed } => Output::done(
            json!({"changed":changed}),
            format!(
                "Combined `{}` safely ({changed} file change(s)).",
                escaped(name)
            ),
        ),
        CombineResult::Conflicts { paths } => {
            let text = format!(
                "Both versions were kept. Decide each of these:\n{}\nNext: ntv work resolve {} PATH --choose project|work",
                paths
                    .iter()
                    .map(|p| format!("  {}", escaped(p)))
                    .collect::<Vec<_>>()
                    .join("\n"),
                escaped(name)
            );
            let mut o = Output::done(json!({"conflicts":paths}), text);
            o.outcome = "conflicts";
            o
        }
    }
}
