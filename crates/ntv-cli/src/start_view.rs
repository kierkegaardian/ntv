//! `ntv start`: before the first save, a person at a terminal is shown the
//! folders that look generated or downloaded and asked whether to leave them
//! out. NTV never reads `.gitignore` as rules; its plain entries that exist
//! here are only offered as candidates. Scripts (`--json`, no terminal,
//! `--exclude` given) get exactly what they asked for.
use crate::output::{Output, escaped, prompt, tell};
use serde_json::json;
use std::io::{self, BufRead, IsTerminal};
use std::path::Path;
use uuid::Uuid;

/// Top-level names that are build output or downloaded dependencies.
#[rustfmt::skip]
const GENERATED: &[&str] = &[
    "node_modules", "target", ".venv", "venv", "__pycache__", ".next", ".tox",
    ".mypy_cache", ".pytest_cache", ".ruff_cache", ".gradle", ".cache",
];
const MOST: usize = 20;

fn plain_name(text: &str) -> bool {
    !text.is_empty()
        && text != ".git"
        && text != ".ntv"
        && text != "."
        && text != ".."
        && text
            .chars()
            .all(|c| !c.is_control() && !"*?[]\\!#/ ".contains(c))
}

/// Existing top-level files and folders that look generated: the well-known
/// names, then plain `.gitignore` entries. Links are never offered.
pub fn candidates(root: &Path) -> Vec<String> {
    let exists = |name: &str| {
        std::fs::symlink_metadata(root.join(name)).is_ok_and(|m| m.is_dir() || m.is_file())
    };
    let mut found: Vec<String> = GENERATED
        .iter()
        .filter(|name| exists(name))
        .map(|name| (*name).to_owned())
        .collect();
    // A `.gitignore` reached through a link is not read.
    let listed = match std::fs::symlink_metadata(root.join(".gitignore")) {
        Ok(m) if m.is_file() => {
            std::fs::read_to_string(root.join(".gitignore")).unwrap_or_default()
        }
        _ => String::new(),
    };
    for line in listed.lines() {
        let name = line.trim().trim_start_matches('/').trim_end_matches('/');
        if plain_name(name) && exists(name) && !found.iter().any(|f| f == name) {
            found.push(name.to_owned());
        }
    }
    found.truncate(MOST);
    found
}

fn listing(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut text = names
        .iter()
        .take(SHOWN)
        .map(|n| escaped(n))
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        text.push_str(&format!(" and {} more", names.len() - SHOWN));
    }
    text
}

/// Enter, `y` or `yes`: true; `n` or `no`: false; anything else asks again.
/// End of input (Ctrl-D) is an error: nothing is started.
fn yes_by_default(question: &str) -> ntv_core::Result<bool> {
    loop {
        prompt(&format!("{question} [Y/n] "))?;
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line)? == 0 {
            tell("");
            return Err(ntv_core::Error::Message(
                "no answer; nothing was changed. Run ntv start again, or name what to leave out: ntv start --exclude PATH".into(),
            ));
        }
        match line.trim().to_lowercase().as_str() {
            "" | "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => tell("Please answer y or n."),
        }
    }
}

fn terminal() -> bool {
    io::stdin().is_terminal()
}

/// Ask whether to leave `found` out. `None`: no terminal to ask on.
fn ask(found: &[String]) -> ntv_core::Result<Option<bool>> {
    if !terminal() {
        return Ok(None);
    }
    let names: String = found
        .iter()
        .map(|name| format!("  {}\n", escaped(name)))
        .collect();
    prompt(&format!(
        "These look generated or downloaded, not written by you:\n{names}NTV saves every file in this folder unless you leave it out now.\n"
    ))?;
    yes_by_default("Leave these out of saves?").map(Some)
}

pub fn run(
    cwd: &Path,
    store: Option<&Path>,
    exclusions: &[String],
    request_id: Option<Uuid>,
    json_mode: bool,
) -> ntv_core::Result<Output> {
    let fresh = std::fs::symlink_metadata(cwd.join(".ntv")).is_err();
    // A caller that names its request repeats it exactly; it is never asked.
    let found = if json_mode || !exclusions.is_empty() || !fresh || request_id.is_some() {
        Vec::new()
    } else {
        candidates(cwd)
    };
    let answer = if found.is_empty() { None } else { ask(&found)? };
    let mut chosen = match answer {
        Some(true) => found.clone(),
        _ => exclusions.to_vec(),
    };
    // NTV never saves or follows a symbolic link, and one that is not left
    // out stops the start. A person is asked once for all of them.
    // Explicit `--exclude` means exactly those paths: no question then.
    if !json_mode && fresh && exclusions.is_empty() && request_id.is_none() && terminal() {
        let links = crate::start_links::find(cwd, &chosen);
        if links.len() >= crate::start_links::MOST {
            return Err(ntv_core::Error::Message(format!(
                "this folder holds {} or more symbolic links, which NTV does not save; nothing was changed. Leave out the folders that hold them: ntv start --exclude PATH (the first is {})",
                crate::start_links::MOST,
                escaped(&links[0])
            )));
        }
        if !links.is_empty() {
            // Every one is shown: only what was seen is left out.
            let names: String = links
                .iter()
                .map(|link| format!("  {}\n", escaped(link)))
                .collect();
            prompt(&format!(
                "NTV does not save symbolic links (it never follows them). Found {}:\n{names}",
                links.len()
            ))?;
            if !yes_by_default("Leave them out and continue?")? {
                return Err(ntv_core::Error::Message(
                    "nothing was changed. Replace the links with real files, or name what to leave out: ntv start --exclude PATH".into(),
                ));
            }
            chosen.extend(links);
        }
    }
    let chosen = chosen.as_slice();
    let started = ntv_core::start_requested(
        cwd,
        store,
        request_id,
        if chosen.is_empty() {
            None
        } else {
            Some(chosen)
        },
    );
    let r = match started {
        // Started earlier with other options; a person did not pass an ID.
        Err(ntv_core::Error::RequestMismatch) if !fresh && request_id.is_none() => {
            return Err(ntv_core::Error::Message(
                "this directory is already protected, with different options; nothing was changed. To leave a path out now: ntv ignore PATH".into(),
            ));
        }
        other => other?,
    };
    if r.already_protected {
        return Ok(Output::done(
            json!({"protected":true}),
            "This directory is already protected. Nothing was changed.",
        ));
    }
    let mut text = vec!["Protected this directory and saved its starting point.".to_owned()];
    if !chosen.is_empty() {
        text.push(format!(
            "Left out of saves: {}\n  See them: ntv ignore --list. Save one after all: ntv ignore PATH --remove",
            listing(chosen)
        ));
    } else if !found.is_empty() && answer.is_none() {
        // No terminal to ask on: everything was saved; say so.
        text.push(format!(
            "Saved everything here, including what looks generated: {}\n  To leave such folders out from the start: ntv start --exclude PATH (see ntv ignore --help for a project already started)",
            listing(&found)
        ));
    }
    text.extend(crate::private_actions::kept(&r.private, true));
    let has = |name: &str| std::fs::symlink_metadata(cwd.join(name)).is_ok();
    if has(".git") {
        text.push("Git keeps working here as before; NTV did not import Git's history.".into());
    }
    if has(".gitignore") {
        text.push(
            "NTV does not apply .gitignore patterns such as *.log. Leave a file or folder out by name: ntv ignore PATH"
                .into(),
        );
    }
    text.push("Next: ntv save \"what works now\"   (ntv status shows where you are)".into());
    let mut data = json!({"protected":true});
    if !r.private.is_empty() {
        data["private"] = json!(r.private);
    }
    Ok(Output::done(data, text.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::candidates;
    use std::fs;

    #[test]
    fn candidates_are_existing_plain_top_level_names() {
        let root = std::env::temp_dir().join(format!("ntv-start-view-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("node_modules/x")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("dist")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("debug.log"), "x").unwrap();
        fs::write(root.join("notes.txt"), "x").unwrap();
        std::os::unix::fs::symlink("src", root.join("linked")).unwrap();
        fs::write(
            root.join(".gitignore"),
            "# comment\n/dist/\n*.log\ndebug.log\nnode_modules\nmissing\n!notes.txt\nsrc/gen\n.git\nlinked\n../up\n",
        )
        .unwrap();
        assert_eq!(candidates(&root), ["node_modules", "dist", "debug.log"]);
        fs::remove_file(root.join(".gitignore")).unwrap();
        assert_eq!(candidates(&root), ["node_modules"]);
        fs::remove_dir_all(&root).unwrap();
    }
}
