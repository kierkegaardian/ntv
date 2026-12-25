//! Symbolic links below a folder about to be started, so a person can be
//! asked once whether to leave them out. Links are listed, never followed.
use std::path::Path;

/// Enough to ask about; a tree with more is better served by leaving out
/// the folders that hold them.
pub const MOST: usize = 200;
const DEEPEST: usize = 64;

fn walk(dir: &Path, relative: &str, skip: &[String], depth: usize, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if found.len() >= MOST {
            return;
        }
        // Names NTV could not save are reported by the start itself.
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        // NTV's own link and Git's folder are never saved, at any depth.
        if name == ".ntv" || name == ".git" {
            continue;
        }
        let path = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if skip.contains(&path) {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            found.push(path);
        } else if kind.is_dir() && depth < DEEPEST {
            walk(&entry.path(), &path, skip, depth + 1, found);
        }
    }
}

/// Paths (from `root`) of symbolic links, outside the `skip` paths.
pub fn find(root: &Path, skip: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    walk(root, "", skip, 0, &mut found);
    found
}

#[cfg(test)]
mod tests {
    use super::find;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn links_are_found_by_path_and_never_followed() {
        let root = std::env::temp_dir().join(format!("ntv-start-links-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("src/a.txt"), "x").unwrap();
        symlink("src/a.txt", root.join("top")).unwrap();
        symlink("../a.txt", root.join("src/deep/link")).unwrap();
        symlink("/", root.join("src/everything")).unwrap();
        symlink("x", root.join("node_modules/.bin/tool")).unwrap();
        symlink("x", root.join(".git/link")).unwrap();
        assert_eq!(
            find(&root, &["node_modules".into()]),
            ["src/deep/link", "src/everything", "top"]
        );
        assert_eq!(find(&root, &[]).len(), 4);
        fs::remove_dir_all(&root).unwrap();
    }
}
