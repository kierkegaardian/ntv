//! Which paths a native backup may hold: only those of a history store, each
//! once however its name is written, and none both a file and a folder.
use crate::{Error, Result};
use std::collections::BTreeSet;
use std::path::{Component, Path};

pub(crate) fn valid(value: &str) -> bool {
    if value.is_empty()
        || value.starts_with('/')
        || value.contains(['\\', '\0'])
        || value.split('/').any(|s| {
            s.is_empty()
                || s == "."
                || s == ".."
                || crate::path::validate_component(s).is_err()
                || s.to_ascii_lowercase().starts_with(".ntv-tmp-")
        })
    {
        return false;
    }
    if !Path::new(value)
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return false;
    }
    let first = value.split('/').next().unwrap_or_default();
    if matches!(first, "project.json" | "state.json") {
        return value == first;
    }
    value.contains('/')
        && matches!(
            first,
            "objects"
                | "manifests"
                | "trees"
                | "snapshots"
                | "operations"
                | "policies"
                | "sessions"
                | "executions"
                | "handoffs"
                | "views"
                | "conflicts"
                | "recovery"
                | "requests"
                | "retention"
        )
}

/// The names met so far in one backup, in lower case.
#[derive(Default)]
pub(crate) struct Names(BTreeSet<String>);

impl Names {
    pub fn add(&mut self, path: &str) -> Result<()> {
        if !valid(path) || !self.0.insert(path.to_lowercase()) {
            return Err(Error::Integrity("unsafe or duplicate bundle path".into()));
        }
        Ok(())
    }

    /// Once all are known, before anything is written from them.
    pub fn finish(&self) -> Result<()> {
        for path in &self.0 {
            for (at, _) in path.match_indices('/') {
                if self.0.contains(&path[..at]) {
                    return Err(Error::Integrity("backup file/directory collision".into()));
                }
            }
        }
        Ok(())
    }
}
