//! Inventory of every non-system grant: the work directory, `--read`,
//! `--write`, the command file and the resolver file. Landlock grants whole
//! hierarchies, so none may hold another NTV project (a `.ntv` link, a store
//! or a data directory, from any registry), a bind alias of a protected
//! directory, or a hard link to a protected file. Each grant is walked
//! through the descriptor Landlock will use, not its pathname. A hard link to
//! a protected file is a multi-link file; only when grants hold such files are
//! the protected trees walked to compare identities.
use crate::landlock;
use crate::sandbox_paths::{Allowlist, Identity, refusal};
use crate::sandbox_system::ntv_layout;
use crate::{Error, Result};
use std::collections::{HashMap, HashSet};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// A failure inside protected locations, reported without naming them.
fn unverifiable() -> Error {
    Error::SandboxPath("cannot verify NTV's protected locations completely".into())
}

/// Entries examined per run before refusing as too large to check.
const LIMIT: usize = 2_000_000;

fn walk_error(describe: &str, e: impl std::fmt::Display) -> Error {
    Error::SandboxPath(format!("cannot check {describe} completely: {e}"))
}

impl Allowlist {
    /// Fail closed on anything in a grant that would expose a protected file
    /// or another NTV project.
    pub fn inventory(&self) -> Result<()> {
        let protected: HashSet<Identity> = self.protected_identities().collect();
        let mut linked: HashMap<Identity, &str> = HashMap::new();
        let mut seen = 0usize;
        let work = std::iter::once((0, "the work directory"));
        let chosen = self.inventoried.iter().map(|(i, d)| (*i, d.as_str()));
        for (index, describe) in work.chain(chosen) {
            let pinned = format!("/proc/self/fd/{}", self.grants[index].fd.as_raw_fd());
            for entry in walkdir::WalkDir::new(&pinned).follow_links(false) {
                let entry = entry.map_err(|e| walk_error(describe, e))?;
                seen += 1;
                if seen > LIMIT {
                    return Err(Error::SandboxPath(format!(
                        "{describe} is too large to check; grant a narrower path"
                    )));
                }
                let own_link = index == 0 && entry.depth() == 1 && entry.file_name() == ".ntv";
                let named = entry
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(".ntv"));
                if named && !own_link {
                    return Err(refusal(describe));
                }
                // The root is the pinned descriptor's link: describe its target.
                let meta = if entry.depth() == 0 {
                    std::fs::metadata(entry.path()).map_err(|e| walk_error(describe, e))?
                } else {
                    entry.metadata().map_err(|e| walk_error(describe, e))?
                };
                let id = (meta.dev(), meta.ino());
                if meta.is_dir() && (protected.contains(&id) || ntv_layout(entry.path())?) {
                    return Err(refusal(describe));
                }
                if meta.file_type().is_file() && meta.nlink() > 1 {
                    // A writable alias could change any file it shares, so
                    // writable grants hold no multi-link file at all.
                    if self.grants[index].access & landlock::WRITE_FILE != 0 {
                        return Err(Error::SandboxPath(format!(
                            "{describe} holds a file with several hard links; NTV cannot rule out that one is protected"
                        )));
                    }
                    linked.insert(id, describe);
                }
            }
        }
        if linked.is_empty() {
            return Ok(());
        }
        for root in self.protected_trees()? {
            let walker = walkdir::WalkDir::new(&root).follow_links(false).into_iter();
            // The work holds no multi-link file (checked before); skip it.
            for entry in walker.filter_entry(|e| e.path() != self.work) {
                // Something removed meanwhile is no longer reachable by name.
                let gone = |e: &walkdir::Error| {
                    e.io_error().map(|i| i.kind()) == Some(std::io::ErrorKind::NotFound)
                };
                let entry = match entry {
                    Err(e) if gone(&e) => continue,
                    other => other.map_err(|_| unverifiable())?,
                };
                let meta = match entry.metadata() {
                    Err(e) if gone(&e) => continue,
                    other => other.map_err(|_| unverifiable())?,
                };
                if meta.file_type().is_file()
                    && meta.nlink() > 1
                    && let Some(describe) = linked.get(&(meta.dev(), meta.ino()))
                {
                    return Err(Error::SandboxPath(format!(
                        "{describe} holds a hard link to a protected file; choose a narrower path"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Existing protected locations, outermost only. A location that does
    /// not exist is skipped; any other error refuses the run.
    fn protected_trees(&self) -> Result<Vec<PathBuf>> {
        let mut roots = Vec::new();
        for path in self.protected_paths() {
            match std::fs::symlink_metadata(&path) {
                Ok(_) => roots.push(path),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(unverifiable()),
            }
        }
        roots.sort_by_key(|p| p.components().count());
        let mut outer: Vec<PathBuf> = Vec::new();
        for root in roots {
            if !outer.iter().any(|o| root.starts_with(o)) {
                outer.push(root);
            }
        }
        Ok(outer)
    }
}
