//! `ntv check`: set, run and remove the project's check; what it says after
//! a save; and trying an agent's work before it goes in. All of it runs
//! while the history is not locked.
use crate::args::{Cli, Command};
use crate::output::{self, Output, escaped, shown_line};
use crate::review_args::Decision;
use ntv_core::{CheckedSave, Context, Error, Fit, ProjectCheck, Verdict};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::Path;

fn owner(cwd: &Path) -> ntv_core::Result<Context> {
    match Context::discover_for(cwd, "check") {
        Err(Error::OperationDenied) => Err(Error::OwnerOnly),
        Ok(c) if !c.is_owner() => Err(Error::OwnerOnly),
        other => other,
    }
}

fn named(s: &CheckedSave) -> String {
    format!("#{} \"{}\"", s.number, escaped(&s.intent))
}

/// The usual test command for what is in this folder.
fn usual(root: &Path) -> &'static str {
    let kinds = [
        ("Cargo.toml", "cargo test"),
        ("package.json", "sh -c 'npm ci && npm test'"),
        ("go.mod", "go test ./..."),
        ("pyproject.toml", "python3 -m pytest"),
        ("Makefile", "make test"),
    ];
    let found = kinds.iter().find(|(file, _)| root.join(file).is_file());
    found.map_or("YOUR_TEST_COMMAND", |(_, command)| command)
}

/// Waits for another check of this project, and says so.
pub fn alone<T>(
    json: bool,
    mut check: impl FnMut(bool) -> ntv_core::Result<T>,
) -> ntv_core::Result<T> {
    match check(false) {
        Err(Error::Busy) => {
            if !json {
                output::tell("Another check is running here; waiting for it.");
            }
            check(true)
        }
        other => other,
    }
}

pub fn begin(command: &[String], json: bool, note: &str) {
    if !json {
        output::tell(&format!("Checking: {}{note}", escaped(&command.join(" "))));
    }
}

pub fn data(check: &ProjectCheck) -> ntv_core::Result<Value> {
    let mut data = serde_json::to_value(check)?;
    if check.works == Some(false) {
        data["next_action"] = json!(next(check));
    }
    Ok(data)
}

fn next(check: &ProjectCheck) -> &'static str {
    match check.since_count {
        2.. => {
            "fix it and save again; to find which save broke it: ntv find-break; to tell the others: ntv say \"...\""
        }
        _ => {
            "fix it and save again, or take the save back with ntv undo; to tell the others: ntv say \"...\""
        }
    }
}

fn indented(output: &str) -> Vec<String> {
    let lines = output.lines();
    lines
        .map(|line| format!("  {}", shown_line(line)))
        .collect()
}

/// What a person is told about the last save.
fn told(check: &ProjectCheck) -> String {
    let mut lines = said(check);
    if check.works == Some(false) {
        lines.push(format!("Next: {}", next(check)));
    }
    lines.join("\n")
}

/// What the check said.
pub fn said(check: &ProjectCheck) -> Vec<String> {
    let command = escaped(&check.command);
    if check.works != Some(false) {
        return vec![format!(
            "Check: {} works ({command}, {} s).",
            named(&check.save),
            check.seconds
        )];
    }
    let mut lines = vec![format!(
        "Check: {} is broken ({command}, {}).",
        named(&check.save),
        check.ending
    )];
    lines.extend(indented(&check.output));
    lines.extend(crate::private_actions::missing(&check.missing));
    if let Some(good) = &check.worked_at {
        lines.push(match check.since_count {
            1 => format!("This save broke it: {} works.", named(good)),
            n => format!("It worked at {}, {n} saves ago.", named(good)),
        });
    }
    lines
}

/// `ntv check`, with `COMMAND`, or `--off`.
pub fn run(cwd: &Path, off: bool, command: &[OsString], json: bool) -> ntv_core::Result<u8> {
    let context = owner(cwd)?;
    if off {
        context.set_check(None)?;
        let result = Output::done(
            json!({"command":null}),
            "NTV no longer checks this project on this computer.",
        );
        return output::print(&result.receipt("check"), &result.text, None, json);
    }
    if !command.is_empty() {
        let text = |a: &OsString| a.to_str().map(str::to_owned);
        let command: Option<Vec<_>> = command.iter().map(text).collect();
        let command = command
            .ok_or_else(|| Error::Message("the command has characters that are not text".into()))?;
        context.set_check(Some(command))?;
    }
    let mut note = " (on the last save, in a private copy)".to_owned();
    // The others chose it; asking for it is what lets it run here.
    if context.check_command()?.is_none()
        && let Some(offered) = context.take_offered_check()?
    {
        note = format!(
            " (chosen by {}; from now on also after each save here)",
            escaped(&offered.by)
        );
    }
    let command = context.check_command()?.ok_or_else(|| {
        Error::Message(format!(
            "say how to tell that this project works: ntv check -- {}",
            usual(&context.root)
        ))
    })?;
    begin(&command, json, &note);
    let check = alone(json, |wait| context.check_saved(true, wait))?;
    let check = check.ok_or(Error::Unavailable)?;
    let mut result = Output::done(data(&check)?, told(&check));
    let unsaved = context.status_report().map(|r| r.changes.len());
    if let Ok(unsaved @ 1..) = unsaved {
        result.data["not_tried"] = json!(unsaved);
        let line = format!("Not tried: {unsaved} unsaved file change(s).");
        result.text.push(line);
    }
    // Last: a command that cannot run is not passed on.
    match crate::share::talk(&context) {
        Ok(talk) => result.text.extend(talk.into(&mut result.data)),
        Err(e) => result.text.push(format!(
            "The others were not reached, so they do not know of a new check yet: {}",
            escaped(&e.to_string())
        )),
    }
    let code = output::print(&result.receipt("check"), &result.text, None, json)?;
    Ok(match check.works {
        Some(false) => 1,
        _ => code,
    })
}

/// After the project changed here. The change stands whatever comes of this,
/// so nothing here is a failure of the command that made it.
pub fn after_change(context: &Context, json: bool) -> Option<(Value, String)> {
    let command = match context.check_command() {
        Ok(None) => return None,
        Ok(Some(command)) => command,
        Err(e) => return Some(not_run(&e)),
    };
    begin(&command, json, " (Ctrl-C stops it; what is saved stays)");
    let check = alone(json, |wait| context.check_saved(false, wait));
    match check.and_then(|c| c.map(|c| Ok((data(&c)?, told(&c)))).transpose()) {
        Ok(told) => told,
        Err(e) => Some(not_run(&e)),
    }
}

fn not_run(e: &Error) -> (Value, String) {
    let why = e.to_string();
    let next = "ntv check";
    (
        json!({"works":null,"problem":why,"next_action":next}),
        format!(
            "The check did not run: {}\nTo try again: {next}",
            escaped(&why)
        ),
    )
}

/// `ntv status`: what is known, running nothing.
pub fn status(context: &Context) -> ntv_core::Result<Option<(String, Value)>> {
    let check = match context.check_known() {
        // Unreadable settings are told here; they never hide the status.
        Err(Error::Message(why)) => {
            return Ok(Some((
                format!("Check: {}", escaped(&why)),
                json!({"problem":why}),
            )));
        }
        other => other?,
    };
    let Some(check) = check else {
        return Ok(None);
    };
    let line = match (check.works, &check.worked_at) {
        (Some(true), _) => "Check: the last save works.".to_owned(),
        (None, _) => "Check: not run on the last save yet: ntv check".to_owned(),
        (Some(false), Some(good)) => format!(
            "Check: broken since {}; {} worked. See why: ntv check",
            check.since.first().map_or(String::new(), named),
            named(good)
        ),
        (Some(false), None) => "Check: the last save is broken. See why: ntv check".to_owned(),
    };
    Ok(Some((line, data(&check)?)))
}

pub enum Before {
    /// Go on; with these files only, if they were tried.
    GoOn(Option<Fit>),
    Exit(u8),
}

/// The work that `command` would bring into the project, unless it only
/// shows what it would do or the owner said not to check.
fn brings(command: &Command) -> Option<&str> {
    match command {
        Command::Combine {
            work_name,
            no_check: false,
        } => Some(work_name),
        Command::Reviewed {
            action:
                Decision::Accept {
                    work_name,
                    confirm,
                    no_check: false,
                },
        } if !confirm.preview => Some(work_name),
        _ => None,
    }
}

/// Tries work together with the project before it goes in. Work that breaks
/// a working project goes back to its agent instead.
pub fn before_combine(cwd: &Path, cli: &Cli) -> ntv_core::Result<Before> {
    let Some(name) = brings(&cli.command) else {
        return Ok(Before::GoOn(None));
    };
    // Whoever may not do this is told so by the command itself.
    let Ok(context) = owner(cwd) else {
        return Ok(Before::GoOn(None));
    };
    let Some(command) = context.check_command()? else {
        return Ok(Before::GoOn(None));
    };
    let Some(together) = context.work_to_try(name)? else {
        return Ok(Before::GoOn(None));
    };
    let note = format!(" (`{}` together with the project)", escaped(name));
    begin(&command, cli.json, &note);
    let check = match alone(cli.json, |wait| context.check_with_work(&together, wait))? {
        Verdict::NotTried => return Ok(Before::GoOn(None)),
        Verdict::Works(fit, _) => {
            if !cli.json {
                output::tell("  works");
            }
            return Ok(Before::GoOn(Some(fit)));
        }
        Verdict::BrokenBefore(fit, _) => {
            if !cli.json {
                output::tell(
                    "  broken, but the project is broken without this work too, so it goes in. See why: ntv check",
                );
            }
            return Ok(Before::GoOn(Some(fit)));
        }
        Verdict::Breaks(check) => check,
    };
    let kept = context.keep_out(name, &check)?;
    let shown = escaped(name);
    let message = format!(
        "`{name}` did not go in: with it the project's check fails ({}, {}), without it the check passes. The project's files are unchanged",
        check.command, check.ending
    );
    let next = match kept.conflicts.is_empty() {
        true => "wait for the agent to fix it and save, then combine again",
        false => "decide the conflicts in the work (ntv work show NAME), then combine again",
    };
    if cli.json {
        let mut both = data(&check)?;
        both["next_action"] = json!(next);
        let reply = json!({"schema_version":1,"command":cli.command.name(),"outcome":"failed",
            "data":{"check":both,"work":name,"kept_out":kept},
            "error":{"code":"CHECK_FAILED","message":message,"retryable":false,"next_action":next}});
        output::emit(reply.to_string())?;
        return Ok(Before::Exit(CHECK_FAILED));
    }
    let mut lines = vec![format!("ntv: {}.", escaped(&message))];
    lines.extend(indented(&check.output));
    if !check.since.is_empty() {
        lines.push(format!("Came in since `{shown}` began:"));
        lines.extend(check.since.iter().map(|s| format!("  {}", named(s))));
    }
    lines.push(match (kept.conflicts.as_slice(), kept.output_shown) {
        ([], true) => format!(
            "`{shown}` went back to its agent, with those changes in its directory and this output in its status."
        ),
        ([], false) => format!(
            "`{shown}` went back to its agent, with those changes in its directory. This output may be about files it cannot see, so it was not shown: pass on what you want with ntv say \"...\""
        ),
        (paths, _) => format!(
            "`{shown}` has those changes now, and unsaved edits there overlap them in {} file(s). See them: ntv work show {shown}",
            paths.len()
        ),
    });
    lines.push(format!(
        "To talk about it: ntv say \"...\". To let it in all the same: ntv work combine {shown} --no-check"
    ));
    output::tell(&lines.join("\n"));
    Ok(Before::Exit(CHECK_FAILED))
}

/// As for conflicts: nothing is wrong with the command, somebody has to act.
pub const CHECK_FAILED: u8 = 3;
