//! An interrupted operation blocked by unexpected files names them, and the
//! owner can finish it while keeping those files exactly as they are.
//! Fault hooks and NTV_DATA_DIR are process-wide, so this binary holds a
//! single test that runs its scenarios in a fixed order.
mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use std::fs;

/// Starts `undo`, stopping right after its journal is written (no file touched).
fn interrupted_undo(f: &Fixture) {
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared") };
    assert!(matches!(f.owner().undo(), Err(Error::RecoveryPending)));
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
}

fn changes(root: &std::path::Path) -> Vec<(String, String)> {
    Context::discover(root)
        .unwrap()
        .status_report()
        .unwrap()
        .changes
        .into_iter()
        .map(|c| (c.kind.to_string(), c.path))
        .collect()
}

fn pending_requests(store: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![store.join("requests")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(".pending.json") {
                found.push(path);
            }
        }
    }
    found
}

#[test]
#[cfg(debug_assertions)]
fn blocked_recovery_names_files_and_can_keep_them() {
    // An edit made while undo is pending blocks plain resume and is named.
    let f = Fixture::new(&[("a", "one\n"), ("b", "bee\n")]);
    f.write("a", "two\n");
    f.write("b", "BEE\n");
    Fixture::save(&f.root, "two");
    interrupted_undo(&f);
    f.write("a", "two\nUSER-EDIT\n");
    f.write("new", "created meanwhile\n");
    assert_eq!(
        ntv_core::recovery_blockers(&f.root).unwrap().paths,
        vec![f.root.join("a"), f.root.join("new")]
    );
    assert!(matches!(
        ntv_core::resume(&f.root),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "two\nUSER-EDIT\n"
    );

    // Keeping edits finishes the undo everywhere else and touches neither file.
    let r = ntv_core::resume_keeping_edits(&f.root).unwrap();
    assert!(!r.recovery_pending);
    assert_eq!(r.kept_edits, vec![f.root.join("a"), f.root.join("new")]);
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "two\nUSER-EDIT\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("new")).unwrap(),
        "created meanwhile\n"
    );
    assert_eq!(fs::read_to_string(f.root.join("b")).unwrap(), "bee\n");
    assert!(
        ntv_core::recovery_blockers(&f.root)
            .unwrap()
            .paths
            .is_empty()
    );
    assert_eq!(
        changes(&f.root),
        vec![
            ("changed".into(), "a".into()),
            ("added".into(), "new".into())
        ]
    );
    f.owner().verify().unwrap();
    Fixture::save(&f.root, "keep the edit");
    assert!(changes(&f.root).is_empty());

    // Nested .git is reported by status and never saved.
    let g = Fixture::new(&[("sub", "file\n")]);
    fs::remove_file(g.root.join("sub")).unwrap();
    g.write("sub/y", "why\n");
    g.write("sub/.git/config", "nested repository\n");
    Fixture::save(&g.root, "sub becomes a folder");
    let report = g.owner().status_report().unwrap();
    assert!(report.changes.is_empty() && !report.incomplete);
    assert_eq!(report.excluded.len(), 1);
    assert_eq!(report.excluded[0].path, "sub/.git");
    assert_eq!(report.excluded[0].code, "NESTED_METADATA");

    // Undo turning sub/ back into a file is refused before any journal or
    // deletion, so nothing is left pending or recorded.
    let history = g.owner().history().unwrap().len();
    assert!(matches!(g.owner().undo(), Err(Error::IgnoredCollision)));
    assert_eq!(g.owner().history().unwrap().len(), history);
    assert!(pending_requests(&g.store).is_empty());
    assert_eq!(fs::read_to_string(g.root.join("sub/y")).unwrap(), "why\n");
    assert!(g.root.join("sub/.git/config").is_file());
    assert!(!g.store.join("transaction.json").exists());
    assert!(g.owner().status_report().unwrap().changes.is_empty());

    // An obstruction appearing after the journal stops replay before any
    // deletion and is named.
    fs::remove_dir_all(g.root.join("sub/.git")).unwrap();
    interrupted_undo(&g);
    g.write("sub/.git/config", "nested repository\n");
    assert!(matches!(
        ntv_core::resume(&g.root),
        Err(Error::IgnoredCollision)
    ));
    assert_eq!(fs::read_to_string(g.root.join("sub/y")).unwrap(), "why\n");
    let blocked = ntv_core::recovery_blockers(&g.root).unwrap();
    assert_eq!(blocked.paths, vec![g.root.join("sub")]);
    assert!(blocked.keep_edits_available);

    // The best-effort lookup never waits for a busy store.
    {
        use fs2::FileExt;
        let held = fs::OpenOptions::new()
            .write(true)
            .open(g.store.join("lock"))
            .unwrap();
        held.lock_exclusive().unwrap();
        let started = std::time::Instant::now();
        assert!(matches!(
            ntv_core::recovery_blockers(&g.root),
            Err(Error::Busy)
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    // Keeping it leaves the folder whole; the saved file shows as removed.
    let r = ntv_core::resume_keeping_edits(&g.root).unwrap();
    assert!(!r.recovery_pending);
    assert_eq!(r.kept_edits, vec![g.root.join("sub")]);
    assert_eq!(fs::read_to_string(g.root.join("sub/y")).unwrap(), "why\n");
    assert!(g.root.join("sub/.git/config").is_file());
    assert_eq!(
        changes(&g.root),
        vec![
            ("removed".into(), "sub".into()),
            ("added".into(), "sub/y".into())
        ]
    );
    g.owner().verify().unwrap();

    // Undoing unsaved work that turned a saved file into a folder holding a
    // nested .git is refused before the safety snapshot: no history entry,
    // no lingering request, nothing touched.
    let u = Fixture::new(&[("sub", "file\n")]);
    fs::remove_file(u.root.join("sub")).unwrap();
    u.write("sub/a", "unsaved\n");
    u.write("sub/.git/config", "nested repository\n");
    let history = u.owner().history().unwrap().len();
    assert!(matches!(u.owner().undo(), Err(Error::IgnoredCollision)));
    assert_eq!(u.owner().history().unwrap().len(), history);
    assert!(pending_requests(&u.store).is_empty());
    assert!(!u.store.join("transaction.json").exists());
    assert_eq!(
        fs::read_to_string(u.root.join("sub/a")).unwrap(),
        "unsaved\n"
    );
    assert!(u.root.join("sub/.git/config").is_file());
}
