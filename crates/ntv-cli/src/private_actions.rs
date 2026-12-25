//! `ntv private`, and what other commands say about files that stay on this
//! computer.
use crate::output::{Output, escaped};
use crate::sync_actions::names;
use ntv_core::{Context, Error, PrivateFiles, TeamPrivate};
use serde_json::{Value, json};
use std::path::Path;

/// Whoever lacks a private file finds out here what belongs in it.
const ASK: &str = "ask the others what belongs in it: ntv say \"...\"";

pub fn run(c: &mut Context, path: Option<&Path>, remove: bool) -> ntv_core::Result<Output> {
    let Some(path) = path else {
        let files = c.private_files()?;
        let text = list(&files);
        return Ok(Output::done(serde_json::to_value(&files)?, text));
    };
    let shown = escaped(&path.display().to_string());
    if remove {
        c.make_shared(path)?;
        return Ok(Output::done(
            json!({"path":path,"private":false}),
            format!(
                "No longer private: {shown}. It is saved with the project from the next save on, and everybody who has the project gets it."
            ),
        ));
    }
    let stopped = c.make_private(path)?;
    let mut data = json!({"path":path,"private":true,"stopped_saving":stopped});
    let mut text = vec![format!(
        "Private: {shown}. It stays on this computer: NTV does not save or send it, and agents do not get it."
    )];
    if stopped > 0 {
        let change = "if it holds a password or key, replace that with a new one";
        data["next_action"] = json!(change);
        text.push(format!(
            "It was saved before ({stopped} file(s)). Earlier saves still have it, and so does everybody who got them: {change}."
        ));
    }
    if matches!(c.sync_status(), Ok(Some(_))) {
        text.push("The others who have the project are told to have their own.".into());
    }
    Ok(Output::done(data, text.join("\n")))
}

fn list(files: &PrivateFiles) -> String {
    let mut lines = Vec::new();
    if files.paths.is_empty() {
        lines.push("No file is private yet. New files that look it, such as .env or a private key, become so by themselves; for another one: ntv private PATH".to_owned());
    } else {
        lines.push("Private. NTV does not save or send these, and agents do not get them:".into());
        for file in &files.paths {
            let path = escaped(&file.path);
            lines.push(match (file.here, &file.by) {
                (true, _) => format!("  {path}"),
                (false, Some(by)) => {
                    format!("  {path} (not here; {} has one: {ASK})", escaped(by))
                }
                (false, None) => format!("  {path} (not here)"),
            });
        }
        lines.push("To save one with the project after all: ntv private PATH --remove".into());
    }
    if let Some(saved) = saved(&files.saved) {
        lines.push(saved);
    }
    lines.join("\n")
}

/// Files that look private and that everybody who has the project gets.
pub fn saved(paths: &[String]) -> Option<String> {
    (!paths.is_empty()).then(|| {
        format!(
            "These look private, but they are saved, so everybody who has the project gets them: {}\n  To stop that: ntv private PATH",
            names(paths)
        )
    })
}

/// Whether `command` changed which files are private, though not the project.
pub fn marked(command: &crate::args::Command, data: &Value) -> bool {
    use crate::args::Command;
    match command {
        Command::Private { path, .. } => path.is_some(),
        Command::Save { .. } => data["private"].is_array(),
        _ => false,
    }
}

/// What a save or a start says about files it found and did not save.
pub fn kept(paths: &[String], owner: bool) -> Option<String> {
    let shown = names(paths);
    let one = match paths {
        [] => return None,
        [one] => escaped(one),
        _ => "PATH".into(),
    };
    Some(match owner {
        true => format!(
            "Not saved, because it looks private: {shown}. It stays on this computer. To save it after all: ntv private {one} --remove"
        ),
        false => format!(
            "Not saved, because it looks private: {shown}. If it belongs in the project, its owner allows that: ntv private {one} --remove"
        ),
    })
}

/// Paths that became private here because somebody else keeps them so.
pub fn news(c: &Context, new: &[TeamPrivate]) -> (Vec<String>, Vec<Value>) {
    let mut lines = Vec::new();
    let mut data = Vec::new();
    for one in new {
        let here = std::fs::symlink_metadata(c.root.join(&one.path)).is_ok();
        let (path, by) = (escaped(&one.path), escaped(&one.by));
        lines.push(match here {
            true => format!(
                "Private from now on, as for {by}: {path}. Yours stays here and is not sent."
            ),
            false => format!(
                "{by} has a private file that is not here: {path}. If you need your own, {ASK}"
            ),
        });
        data.push(json!({"path":one.path,"by":one.by,"here":here}));
    }
    (lines, data)
}

/// A check that fails may do so for want of these.
pub fn missing(paths: &[String]) -> Option<String> {
    (!paths.is_empty()).then(|| {
        format!(
            "Private files that others have and this computer does not: {}. If the check needs one, {ASK}",
            names(paths)
        )
    })
}

/// `ntv status`: what is on this computer only.
pub fn status(c: &Context) -> ntv_core::Result<Option<(String, Value)>> {
    if !c.is_owner() {
        return Ok(None);
    }
    let files = match c.private_files() {
        Err(Error::OwnerOnly | Error::OperationDenied) => return Ok(None),
        other => other?,
    };
    let here: Vec<_> = files
        .paths
        .into_iter()
        .filter(|p| p.here)
        .map(|p| p.path)
        .collect();
    Ok((!here.is_empty()).then(|| {
        let line = format!("Private, on this computer only: {}", names(&here));
        (line, json!(here))
    }))
}
