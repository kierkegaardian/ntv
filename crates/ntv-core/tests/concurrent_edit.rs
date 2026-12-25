//! Edits that land while undo streams a replacement must never be overwritten.
//! The pause hook's occurrence counter is process-wide, so this binary holds a
//! single test that runs its scenarios in a fixed order.
mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use std::{fs, path::Path, thread, time::Duration};

/// Runs `undo`, pausing at the selected `temp_synced` occurrence (after
/// recheck, before replacement) while `edit` runs.
fn undo_with_edit(f: &Fixture, occurrence: usize, edit: impl FnOnce() + Send + 'static) -> Error {
    let ready = f.temp.path().join(format!("ready-{occurrence}"));
    let resume = f.temp.path().join(format!("resume-{occurrence}"));
    unsafe {
        std::env::set_var("NTV_TEST_PAUSE_AT", "temp_synced");
        std::env::set_var("NTV_TEST_PAUSE_OCCURRENCE", occurrence.to_string());
        std::env::set_var("NTV_TEST_READY_FILE", &ready);
        std::env::set_var("NTV_TEST_RESUME_FILE", &resume);
    }
    let helper = thread::spawn(move || {
        while !ready.exists() {
            thread::sleep(Duration::from_millis(5));
        }
        edit();
        fs::write(&resume, b"go").unwrap();
    });
    let result = f.owner().undo();
    helper.join().unwrap();
    unsafe {
        for name in [
            "NTV_TEST_PAUSE_AT",
            "NTV_TEST_PAUSE_OCCURRENCE",
            "NTV_TEST_READY_FILE",
            "NTV_TEST_RESUME_FILE",
        ] {
            std::env::remove_var(name);
        }
    }
    result.expect_err("undo must not report success over an unexpected edit")
}

fn assert_no_temporaries(root: &Path) {
    let names: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with(".ntv-tmp-")),
        "{names:?}"
    );
}

#[test]
#[cfg(debug_assertions)]
fn undo_preserves_edits_made_during_replacement() {
    // Replacement: an append after the recheck must survive and block undo.
    let f = Fixture::new(&[("a", "one\n")]);
    f.write("a", "two\n");
    Fixture::save(&f.root, "two");
    let target = f.root.join("a");
    let edited = target.clone();
    let error = undo_with_edit(&f, 1, move || {
        let mut bytes = fs::read(&edited).unwrap();
        bytes.extend_from_slice(b"USER-EDIT\n");
        fs::write(&edited, bytes).unwrap();
    });
    assert!(matches!(error, Error::RecoveryPending), "{error:?}");
    assert_eq!(fs::read_to_string(&target).unwrap(), "two\nUSER-EDIT\n");

    // Restoring the expected bytes lets the owner finish the same undo.
    fs::write(&target, "two\n").unwrap();
    ntv_core::resume(&f.root).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "one\n");
    assert_no_temporaries(&f.root);
    f.owner().verify().unwrap();

    // Creation: a file created at the destination after the recheck is kept.
    let g = Fixture::new(&[("keep", "k"), ("b", "base\n")]);
    fs::remove_file(g.root.join("b")).unwrap();
    Fixture::save(&g.root, "delete b");
    let created = g.root.join("b");
    let path = created.clone();
    let error = undo_with_edit(&g, 2, move || fs::write(&path, "USER-CREATED\n").unwrap());
    assert!(matches!(error, Error::RecoveryPending), "{error:?}");
    assert_eq!(fs::read_to_string(&created).unwrap(), "USER-CREATED\n");
    assert!(matches!(
        Context::discover(&g.root),
        Err(Error::RecoveryPending)
    ));

    // Crash right after exchange with an edit in the displaced file: replay
    // puts the edit back at its name instead of leaving it hidden.
    let h = Fixture::new(&[("a", "one\n")]);
    h.write("a", "two\n");
    Fixture::save(&h.root, "two");
    let target = h.root.join("a");
    let edited = target.clone();
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", "file_exchanged") };
    let error = undo_with_edit(&h, 3, move || {
        fs::write(&edited, "two\nUSER-EDIT\n").unwrap()
    });
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    assert!(matches!(error, Error::RecoveryPending), "{error:?}");
    assert_eq!(fs::read_to_string(&target).unwrap(), "one\n");
    assert!(matches!(
        ntv_core::resume(&h.root),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(fs::read_to_string(&target).unwrap(), "two\nUSER-EDIT\n");
    fs::write(&target, "two\n").unwrap();
    ntv_core::resume(&h.root).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "one\n");
    assert_no_temporaries(&h.root);
    h.owner().verify().unwrap();

    // A hard-linked destination is replaced; replay after a crash at the
    // exchange removes only the private name and leaves the other link.
    let k = Fixture::new(&[("a", "one\n")]);
    k.write("a", "two\n");
    Fixture::save(&k.root, "two");
    let link = k.temp.path().join("outside-link");
    fs::hard_link(k.root.join("a"), &link).unwrap();
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", "file_exchanged") };
    assert!(k.owner().undo().is_err());
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    ntv_core::resume(&k.root).unwrap();
    assert_eq!(fs::read_to_string(k.root.join("a")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(&link).unwrap(), "two\n");
    assert_no_temporaries(&k.root);

    // Keeping edits after a crash at the exchange: the first replay pass puts
    // the displaced edit back, the second keeps it as an unsaved change.
    let m = Fixture::new(&[("a", "one\n")]);
    m.write("a", "two\n");
    Fixture::save(&m.root, "two");
    let target = m.root.join("a");
    let edited = target.clone();
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", "file_exchanged") };
    let error = undo_with_edit(&m, 4, move || {
        fs::write(&edited, "two\nUSER-EDIT\n").unwrap()
    });
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    assert!(matches!(error, Error::RecoveryPending), "{error:?}");
    let r = ntv_core::resume_keeping_edits(&m.root).unwrap();
    assert!(!r.recovery_pending);
    assert_eq!(r.kept_edits, vec![target.clone()]);
    assert_eq!(fs::read_to_string(&target).unwrap(), "two\nUSER-EDIT\n");
    assert_no_temporaries(&m.root);
    m.owner().verify().unwrap();
}
