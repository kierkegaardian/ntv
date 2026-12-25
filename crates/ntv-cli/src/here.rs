//! Paths on the command line are given from the project's top folder, the
//! same way NTV prints them. When a command run from a folder below it fails
//! to find what it named, say so. The hint is made from the typed words
//! alone: it never looks at what exists, so it reveals nothing.
//! On success (read-only commands) or before a change is confirmed, the same
//! typed words also give a one-line note saying which path NTV used.
use crate::args::Command;
use std::path::{Component, Path};

/// Where `cwd` is below the nearest protected folder, as `a/b` ("" at the top).
fn below_top(cwd: &Path) -> Option<String> {
    let from = std::fs::canonicalize(cwd).ok()?;
    let top = from.ancestors().find(|a| a.join(".ntv").is_file())?;
    let parts: Vec<_> = from
        .strip_prefix(top)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
}

/// The file and folder names a command was given.
fn named(command: &Command) -> Vec<String> {
    let text = |p: &std::path::PathBuf| p.to_str().map(str::to_owned);
    match command {
        Command::Restore { options } => options.paths.clone(),
        Command::Save { evidence, .. } => evidence.paths.clone(),
        Command::Read { path, .. } => text(path).into_iter().collect(),
        Command::List { path }
        | Command::Ignore { path, .. }
        | Command::Private { path, .. }
        | Command::Diff { path, .. } => path.as_ref().and_then(text).into_iter().collect(),
        Command::History { options } => options.path().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// `typed` as seen from the top folder, or `None` if it is not a plain
/// relative path or would leave the project.
fn from_top(below: &str, typed: &str) -> Option<String> {
    let mut parts: Vec<&str> = below.split('/').filter(|p| !p.is_empty()).collect();
    for component in Path::new(typed).components() {
        match component {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Lines to add after a failure, for a command that named paths while run
/// below the project's top folder.
pub fn hint(cwd: &Path, command: &Command) -> Vec<String> {
    let Some(below) = below_top(cwd).filter(|b| !b.is_empty()) else {
        return Vec::new();
    };
    let suggestions: Vec<String> = named(command)
        .iter()
        .filter_map(|typed| from_top(&below, typed))
        .collect();
    if suggestions.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![format!(
        "Paths are given from the project's top folder, and you are in {}/ below it.",
        crate::output::escaped(&below)
    )];
    for s in suggestions {
        lines.push(format!(
            "  If you meant the one here, use: {}",
            crate::output::escaped(&s)
        ));
    }
    lines
}

/// Commands that change files or what is saved: their note comes before the
/// confirmation. Other commands that name paths only read.
pub fn changes(command: &Command) -> bool {
    matches!(
        command,
        Command::Restore { .. }
            | Command::Ignore { .. }
            | Command::Private { .. }
            | Command::Save { .. }
    )
}

/// One line per typed path, run below the top folder: the path NTV uses, as
/// written from the top folder, and the one in this folder. Words only.
pub fn note(cwd: &Path, command: &Command) -> Vec<String> {
    let Some(below) = below_top(cwd).filter(|b| !b.is_empty()) else {
        return Vec::new();
    };
    let shown = crate::output::escaped;
    named(command)
        .iter()
        .filter_map(|typed| Some((from_top("", typed)?, from_top(&below, typed)?)))
        .map(|(used, here)| {
            format!(
                "Note: paths start at the project's top folder, so this uses {} (you are in {}/; for the one here, give {}).",
                shown(&used),
                shown(&below),
                shown(&here)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::from_top;

    #[test]
    fn typed_paths_are_rewritten_from_the_top_folder() {
        assert_eq!(from_top("src", "main.rs").as_deref(), Some("src/main.rs"));
        assert_eq!(from_top("a/b", "./c/d").as_deref(), Some("a/b/c/d"));
        assert_eq!(from_top("a/b", "../c").as_deref(), Some("a/c"));
        assert_eq!(from_top("a", "../c").as_deref(), Some("c"));
        // Leaving the project, the top folder itself, and absolute paths
        // get no suggestion.
        assert_eq!(from_top("a", "../../c"), None);
        assert_eq!(from_top("a", ".."), None);
        assert_eq!(from_top("a", "/etc/passwd"), None);
        // From the top folder itself: the typed path, tidied.
        assert_eq!(from_top("", "./app").as_deref(), Some("app"));
        assert_eq!(from_top("", "../app"), None);
    }
}
