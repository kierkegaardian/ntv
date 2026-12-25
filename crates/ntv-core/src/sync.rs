//! `ntv sync`: the saves of one project, kept in one folder on another
//! computer (over SSH) or on a shared disk.
//!
//! The folder holds numbered, immutable files (`pack`). Each carries the
//! saves made since the one before it and the content they add. A file is
//! only ever added, by a create that fails when its number is taken, so two
//! computers sending at once cannot overwrite each other and the folder
//! needs no NTV on the other side.
//!
//! What travels is the project's line of saves and its ignore list. Agent
//! work, access rules, requests and archives stay on their own computer, and
//! so do save numbers: the same save can have a different `#N` elsewhere.
mod pack;
mod place;
mod place_scripts;
mod settings;
mod team;

pub(crate) use pack::{Kind, Pack, PackFile, PackHeader, PackProject, PackSave, content_kind};
pub use place::SyncPlace;
pub(crate) use settings::{Position, Settings, SyncFiles, Unfinished, continued, peek, scratch};
pub(crate) use team::{FULL, Page, TeamFiles, TeamMessage, TeamState, peek_team};
pub use team::{TeamCheck, TeamPrivate};

/// Largest file list or folder document, which are read whole. Saved files
/// may have any size (up to 128 MiB before 0.10.0).
pub(crate) const MAX_DOCUMENT_BYTES: u64 = crate::trees_limits::MAX_RECORD_BYTES;

/// The ignore list both sides end up with. A path either side added since
/// the last sync is kept; one either side took out since then is dropped.
pub(crate) fn merge_ignores(base: &[String], ours: &[String], theirs: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = ours
        .iter()
        .filter(|p| theirs.contains(p) || !base.contains(p))
        .chain(theirs.iter().filter(|p| !base.contains(p)))
        .cloned()
        .collect();
    merged.sort();
    merged.dedup();
    merged
}

/// How this computer's line of saves relates to the one in the folder.
/// Indexes point at the first save the other side lacks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Relation {
    /// Everything there is here; `here[from..]` is not there yet.
    Send { from: usize },
    /// Everything here is there; `there[from..]` is not here yet.
    Receive { from: usize },
    /// Both have saves the other lacks.
    Both { here: usize, there: usize },
    /// Nothing in common was seen.
    Apart,
    /// A save there is one from here at another place in the line, or with
    /// other files.
    Broken,
}

/// Lines are given as (save, its file list), oldest first: `here` the whole
/// one, `there` what was read from the folder, following the save `after`
/// (`None`: from the beginning). The two are the same up to a point and have
/// no save in common after it.
pub(crate) fn relate<T: PartialEq, L: PartialEq>(
    here: &[(T, L)],
    after: Option<&T>,
    there: &[(T, L)],
) -> Relation {
    let start = match after {
        None => 0,
        Some(id) => match here.iter().position(|(h, _)| h == id) {
            Some(at) => at + 1,
            None => return Relation::Apart,
        },
    };
    let shared = here[start..].iter().zip(there);
    let shared = shared.take_while(|(h, t)| h == t).count();
    let known = |id: &T| here.iter().any(|(h, _)| h == id);
    if there[shared..].iter().any(|(t, _)| known(t)) {
        return Relation::Broken;
    }
    let from = start + shared;
    match (from == here.len(), shared == there.len()) {
        (_, true) => Relation::Send { from },
        (true, false) if from > 0 => Relation::Receive { from: shared },
        _ if from == 0 => Relation::Apart,
        _ => Relation::Both {
            here: from,
            there: shared,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relations_cover_ahead_behind_same_both_and_apart() {
        // Every save with a file list of its own.
        let relate = |here: &[u32], after: Option<&u32>, there: &[u32]| {
            let lists = |ids: &[u32]| ids.iter().map(|id| (*id, *id)).collect::<Vec<_>>();
            super::relate(&lists(here), after, &lists(there))
        };
        let here = [1, 2, 3];
        assert_eq!(relate(&here, None, &[]), Relation::Send { from: 0 });
        assert_eq!(relate(&here, Some(&3), &[]), Relation::Send { from: 3 });
        assert_eq!(relate(&here, Some(&1), &[]), Relation::Send { from: 1 });
        assert_eq!(relate(&here, None, &[1, 2]), Relation::Send { from: 2 });
        assert_eq!(relate(&here, Some(&3), &[4]), Relation::Receive { from: 0 });
        assert_eq!(
            relate(&here, None, &[1, 2, 3, 4]),
            Relation::Receive { from: 3 }
        );
        assert_eq!(
            relate(&here, Some(&2), &[9]),
            Relation::Both { here: 2, there: 0 }
        );
        assert_eq!(
            relate(&here, None, &[1, 9]),
            Relation::Both { here: 1, there: 1 }
        );
        // Sent earlier, but this computer did not get to remember it.
        assert_eq!(relate(&here, Some(&1), &[2, 3]), Relation::Send { from: 3 });
        assert_eq!(
            relate(&here, Some(&1), &[2, 9]),
            Relation::Both { here: 2, there: 1 }
        );
        // This computer went back to an older copy: the folder must be read
        // from its beginning to tell.
        assert_eq!(relate(&here, Some(&7), &[8]), Relation::Apart);
        assert_eq!(relate(&here, None, &[8]), Relation::Apart);
        // An older save comes again, last or before new ones.
        for there in [&[2][..], &[3], &[4, 2], &[2, 4]] {
            assert_eq!(relate(&here, Some(&3), there), Relation::Broken);
        }
        assert_eq!(relate(&here, Some(&2), &[1]), Relation::Broken);
        assert_eq!(relate(&here, None, &[1, 3]), Relation::Broken);
        // The same save with other files.
        let line = [(1, 'a'), (2, 'b'), (3, 'c')];
        for there in [&[(1, 'a'), (2, 'x')][..], &[(1, 'x')]] {
            assert_eq!(super::relate(&line, None, there), Relation::Broken);
        }
    }

    #[test]
    fn ignore_lists_keep_additions_and_removals_from_both_sides() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let base = list(&["a", "b", "c"]);
        assert_eq!(
            merge_ignores(
                &base,
                &list(&["a", "b", "mine"]),
                &list(&["b", "c", "theirs"])
            ),
            list(&["b", "mine", "theirs"])
        );
        assert_eq!(merge_ignores(&[], &list(&["x"]), &[]), list(&["x"]));
        assert_eq!(merge_ignores(&base, &base, &base), base);
    }
}
