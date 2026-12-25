//! `ntv sync` and `ntv sync get`. Both run before the ordinary command path:
//! the history is not held locked while another computer answers.
use crate::check_actions::CHECK_FAILED;
use crate::output::{self, Output, escaped};
use crate::share::{self, Tried};
use crate::sync_args::{SyncCommand, SyncOptions};
use ntv_core::{Context, Error, SyncGetResult, SyncOverlap, SyncPlace, SyncReport, SyncedSave};
use serde_json::{Value, json};
use std::io::BufRead;
use std::path::Path;

/// Saves listed one by one before "and N earlier".
const MOST_SAVES: usize = 10;

pub fn run(
    cwd: &Path,
    options: &SyncOptions,
    get: Option<&SyncCommand>,
    json: bool,
) -> ntv_core::Result<u8> {
    let output = match get {
        Some(SyncCommand::Get {
            place,
            directory,
            ssh,
            name,
        }) => {
            // As for recovery: work views cannot reach for whole projects.
            owner_here(cwd)?;
            let place = SyncPlace::parse(place, ssh.as_deref(), cwd)?;
            let got = ntv_core::sync_get_as(&place, &cwd.join(directory), name.as_deref())?;
            get_told(&got)?
        }
        None => {
            let mut context = match Context::discover_mutation_for(cwd, "sync") {
                Err(Error::OperationDenied) => return Err(Error::OwnerOnly),
                other => other?,
            };
            // With a new place, the conversation there is known afterwards.
            let mut talked = match options.to {
                None => share::talk(&context),
                Some(_) => Ok(share::Talk::default()),
            };
            let wanted = !options.no_check;
            let (report, tried) = share::run(&mut context, options.core(cwd)?, wanted, json)?;
            if options.to.is_some() {
                talked = share::talk(&context);
            }
            let mut data = serde_json::to_value(&report)?;
            let mut text = told(&report, &tried)?;
            data["held"] = json!(tried.held());
            if let Some((check, lines)) = share::told(&tried)? {
                data["check"] = check;
                text.extend(lines);
            }
            match talked {
                Ok(talk) => text.extend(talk.into(&mut data)),
                Err(e) => text.push(format!(
                    "Messages did not go through: {}",
                    escaped(&e.to_string())
                )),
            }
            // The first time this goes anywhere.
            if options.to.is_some() {
                let saved = context.private_files()?.saved;
                text.extend(crate::private_actions::saved(&saved));
                data["looks_private"] = json!(saved);
            }
            if let Some((line, messages)) = crate::say_actions::new(&context)? {
                data["messages"] = messages;
                text.push(line);
            }
            if tried.held() {
                return not_sent(&data, &tried, &text, json);
            }
            Output::done(data, text.join("\n"))
        }
    };
    let name = if get.is_some() { "sync-get" } else { "sync" };
    output::print(&output.receipt(name), &output.text, None, json)
}

/// What is new here cannot go to the others yet. Everything else was done.
fn not_sent(data: &Value, tried: &Tried, text: &[String], json: bool) -> ntv_core::Result<u8> {
    let (code, message, next) = match tried {
        Tried::Marked => (
            "SYNC_BOTH_VERSIONS",
            "files changed on both sides in the same place have both versions now; nothing was sent",
            json!(share::MARKED),
        ),
        _ => (
            "CHECK_FAILED",
            "with what is new here the project's check fails, and without it it passes; nothing was sent",
            data["check"]["next_action"].clone(),
        ),
    };
    match json {
        false => output::tell(&text.join("\n")),
        true => output::emit(
            json!({"schema_version":1,"command":"sync","outcome":"failed","data":data,
                "error":{"code":code,"message":message,"retryable":false,"next_action":next}})
            .to_string(),
        )?,
    }
    Ok(CHECK_FAILED)
}

/// What a person needs to know in a project they just got.
fn get_told(got: &SyncGetResult) -> ntv_core::Result<Output> {
    let mut data = serde_json::to_value(got)?;
    let mut lines = vec![
        format!(
            "{} {}: {} save(s), {} file(s).",
            if got.resumed {
                "Finished the interrupted run, with what it had got from"
            } else {
                "Got the project from"
            },
            escaped(&got.place),
            got.saves,
            got.files,
        ),
        format!("It is in {}", escaped(&got.directory.display().to_string())),
    ];
    // The project is there and complete, whatever comes of the rest.
    match Context::discover_mutation_for(&got.directory, "sync") {
        Err(e) => lines.push(format!(
            "Look at it with ntv status: {}",
            escaped(&e.to_string())
        )),
        Ok(c) => {
            data["name"] = json!(c.view.principal);
            lines.push(format!(
                "Your name in it is {}. What you save there goes to the others, and theirs comes in: ntv save \"...\"",
                escaped(&c.view.principal)
            ));
            match share::talk(&c) {
                Ok(talk) => lines.extend(talk.into(&mut data)),
                Err(e) => lines.push(format!(
                    "Messages did not go through: {}",
                    escaped(&e.to_string())
                )),
            }
            if let Some(check) = c.check_offered()? {
                lines.push(format!(
                    "The project's check is: {} (chosen by {}). To run it on this computer too, now and after each save: ntv check",
                    escaped(&check.command.join(" ")),
                    escaped(&check.by)
                ));
                data["check_offered"] = json!(check);
            }
            let (messages, _) = c.conversation()?;
            if !messages.is_empty() {
                lines.push(format!("Messages: {}. Read them: ntv say", messages.len()));
            }
            data["messages"] = json!(messages);
        }
    }
    lines.push("Agents see nothing here until you share paths with them: ntv work share PATH --with NAME --read".into());
    Ok(Output::done(data, lines.join("\n")))
}

/// Asks a person which version of each file to use. `false`: they stopped.
pub fn decide(
    here: &[SyncedSave],
    there: &[String],
    files: &[SyncOverlap],
    options: &mut ntv_core::SyncOptions,
) -> ntv_core::Result<bool> {
    let mut text = both(here, there, &[])?;
    text.push(format!(
        "Both sides changed {} file(s) in a way that leaves no file with both versions. Choose which to use; the other one stays in history.",
        files.len()
    ));
    output::prompt(&(text.join("\n") + "\n"))?;
    for file in files {
        output::prompt(&format!("{} ({})\n", escaped(&file.path), file.what))?;
        loop {
            output::prompt("  [m] the one here, [t] theirs, Enter to stop: ")?;
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line)?;
            match line.trim().to_lowercase().as_str() {
                "m" | "mine" => options.mine.push(file.path.clone()),
                "t" | "theirs" => options.theirs.push(file.path.clone()),
                "" => return Ok(false),
                _ => continue,
            }
            break;
        }
    }
    Ok(true)
}

fn owner_here(cwd: &Path) -> ntv_core::Result<()> {
    match Context::discover_for(cwd, "sync") {
        Ok(c) if !c.is_owner() => Err(Error::OwnerOnly),
        Err(Error::OperationDenied) => Err(Error::OwnerOnly),
        Ok(_) | Err(Error::NotStarted) => Ok(()),
        Err(e) => Err(e),
    }
}

fn told(report: &SyncReport, tried: &Tried) -> ntv_core::Result<Vec<String>> {
    let mut lines = done(report)?;
    match tried {
        Tried::Held(_) => return Ok(lines),
        Tried::Marked => {
            lines.extend(share::marked(&report.both_versions));
            return Ok(lines);
        }
        _ => (),
    }
    let place = escaped(&report.place);
    lines.push(if report.unsent > 0 {
        format!(
            "{} save(s) made here meanwhile are not sent to {place} yet: ntv sync",
            report.unsent
        )
    } else if lines.is_empty() {
        format!("Nothing new. The project as last saved is the same here and at {place}.")
    } else {
        format!("The project as last saved is now the same here and at {place}.")
    });
    lines.extend(left_out(&report.left_out));
    Ok(lines)
}

/// Saves the project went on without: "the same" is not about them.
fn left_out(numbers: &[u64]) -> Option<String> {
    let shown: Vec<_> = numbers.iter().rev().take(MOST_SAVES).collect();
    let shown: Vec<_> = shown.iter().rev().map(|n| format!("#{n}")).collect();
    let earlier = match numbers.len().saturating_sub(MOST_SAVES) {
        0 => String::new(),
        n => format!(" and {n} earlier"),
    };
    (!numbers.is_empty()).then(|| {
        format!(
            "Not sent, because the project went on without them: {} save(s) in this computer's history, {}{earlier}",
            numbers.len(),
            shown.join(", ")
        )
    })
}

/// What a sync did, whether or not it finished.
pub fn done(report: &SyncReport) -> ntv_core::Result<Vec<String>> {
    let mut lines = Vec::new();
    if let Some(earlier) = &report.earlier {
        lines.push(format!(
            "An earlier sync with {} was interrupted. What it did:",
            escaped(&earlier.place)
        ));
        lines.extend(done(earlier)?.into_iter().map(|line| format!("  {line}")));
    }
    for (title, saves) in [
        ("Brought in", &report.received),
        ("Combined with the changes made here, as", &report.combined),
        ("Sent", &report.sent),
        (
            "Set aside (still in this computer's history)",
            &report.set_aside,
        ),
    ] {
        if !saves.is_empty() {
            lines.push(format!("{title}: {} save(s)", saves.len()));
            lines.extend(match title {
                "Brought in" => listed_by(saves)?,
                _ => listed(saves)?,
            });
        }
    }
    if !report.merged.is_empty() {
        lines.push(format!(
            "Changed on both computers, and merged: {}. ntv undo takes your changes back out.",
            names(&report.merged)
        ));
    }
    if let Some(last) = report.set_aside.last() {
        lines.push(format!(
            "To see the files as you had them: ntv restore '#{}' --to NEW_DIR",
            last.number
        ));
    }
    if report.ignores_changed {
        lines.push("The list of ignored paths changed: ntv ignore --list".into());
    }
    if report.unsaved_kept > 0 {
        lines.push(format!(
            "Your unsaved changes to {} file(s) were kept.",
            report.unsaved_kept
        ));
    }
    if !report.now_private.is_empty() {
        lines.push(format!(
            "No longer saved with the project, and private from now on: {}. Yours stays here.",
            names(&report.now_private)
        ));
    }
    if !report.now_ignored.is_empty() {
        lines.push(format!(
            "Now ignored, so ntv save leaves out what is there: {} file(s)",
            report.now_ignored.len()
        ));
        let shown = report.now_ignored.iter().take(MOST_SAVES);
        lines.extend(shown.map(|path| format!("  {}", escaped(path))));
        if report.now_ignored.len() > MOST_SAVES {
            lines.push(format!(
                "  and {} more",
                report.now_ignored.len() - MOST_SAVES
            ));
        }
        lines.push(
            "  To save them after all: ntv ignore --list, then ntv ignore PATH --remove".into(),
        );
    }
    Ok(lines)
}

/// Newest first, as in `ntv history`.
pub fn listed(saves: &[SyncedSave]) -> ntv_core::Result<Vec<String>> {
    lines_of(saves, false)
}

/// With who made each.
fn listed_by(saves: &[SyncedSave]) -> ntv_core::Result<Vec<String>> {
    lines_of(saves, true)
}

fn lines_of(saves: &[SyncedSave], named: bool) -> ntv_core::Result<Vec<String>> {
    let mut lines = Vec::new();
    for s in saves.iter().rev().take(MOST_SAVES) {
        // Not noted by an NTV before 0.11.0 that was interrupted.
        let by = match named && !s.by.is_empty() {
            true => format!(" · {}", escaped(&s.by)),
            false => String::new(),
        };
        lines.push(format!(
            "  #{}  {}{by} · {} · {} file(s)",
            s.number,
            escaped(&s.intent),
            crate::status_view::local_time(&s.time)?,
            s.changed
        ));
    }
    if saves.len() > MOST_SAVES {
        lines.push(format!("  and {} earlier", saves.len() - MOST_SAVES));
    }
    Ok(lines)
}

/// `a, b and 3 more`.
pub fn names(paths: &[String]) -> String {
    let shown: Vec<_> = paths.iter().take(MOST_SAVES).map(|p| escaped(p)).collect();
    match paths.len().saturating_sub(MOST_SAVES) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// Said below the refusal: the saves of each side, and what needs a decision.
pub fn both(
    here: &[SyncedSave],
    there: &[String],
    files: &[SyncOverlap],
) -> ntv_core::Result<Vec<String>> {
    let mut lines = vec!["Only on this computer:".to_owned()];
    lines.extend(listed(here)?);
    lines.push("Only there:".into());
    for intent in there.iter().rev().take(MOST_SAVES) {
        lines.push(format!("  {}", escaped(intent)));
    }
    if there.len() > MOST_SAVES {
        lines.push(format!("  and {} earlier", there.len() - MOST_SAVES));
    }
    if !files.is_empty() {
        lines.push("Choose a version of:".into());
        let line = |f: &SyncOverlap| format!("  {} ({})", escaped(&f.path), f.what);
        lines.extend(files.iter().map(line));
    }
    Ok(lines)
}

/// `ntv status`: saves the other side does not have yet.
pub fn status(c: &Context) -> ntv_core::Result<Option<(String, Value)>> {
    let status = match c.sync_status() {
        // A damaged settings file is told here; it never hides the status.
        Err(Error::Message(why)) => {
            return Ok(Some((format!("Sync: {why}"), json!({"problem":why}))));
        }
        other => other?,
    };
    let Some(status) = status else {
        return Ok(None);
    };
    let place = escaped(&status.place);
    let line = match status.unsent {
        Some(_) if !status.both_versions.is_empty() => format!(
            "Not sent to {place}: {} has two versions, yours and the others', between <<<<<<< and >>>>>>>\n  Next: {}",
            names(&status.both_versions),
            share::MARKED
        ),
        Some(0) => format!("Synced: the project as last saved is at {place}."),
        Some(n) => format!("Not sent to {place} yet: {n} save(s)\n  Send them: ntv sync"),
        None => {
            format!("Set to sync with {place}, but what it has is not known: ntv sync")
        }
    };
    let line = match left_out(&status.left_out) {
        None => line,
        Some(left) => format!("{line}\n  {left}"),
    };
    Ok(Some((line, serde_json::to_value(&status)?)))
}
