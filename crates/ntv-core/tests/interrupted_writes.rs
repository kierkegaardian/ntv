//! Crash-path regressions (review findings #5 and #6). Fault hooks and
//! NTV_DATA_DIR are process-wide, so this binary holds a single test that
//! runs its scenarios in a fixed order. A fault hook returning an error stands
//! in for a kill at that point: nothing after it runs.
mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use std::fs;
use std::path::{Path, PathBuf};

fn with_fault<T>(point: &str, f: impl FnOnce() -> T) -> T {
    unsafe { std::env::set_var("NTV_TEST_FAILPOINT", point) };
    let result = f();
    unsafe { std::env::remove_var("NTV_TEST_FAILPOINT") };
    result
}

fn locator_temporaries(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".ntv-tmp-locator-")
        })
        .collect();
    found.sort();
    found
}

#[test]
#[cfg(debug_assertions)]
fn interrupted_locator_and_directory_writes_recover() {
    // #5: a kill after the locator temporary is written but before it is
    // renamed over `.ntv`. Before 0.6.3 the leftover made resume report an
    // unexpected file and status/save fail UNSAFE_PATH.
    let f = Fixture::new(&[("a", "one\n")]);
    f.write("a", "two\n");
    Fixture::save(&f.root, "two");
    let undo = with_fault("locator_temp_written", || f.owner().undo());
    assert!(matches!(undo, Err(Error::RecoveryPending)));
    assert_eq!(locator_temporaries(&f.root).len(), 1);
    // A kill during the cleanup itself (after the quarantine rename) is
    // finished by the next resume.
    let resumed = with_fault("locator_quarantined", || ntv_core::resume(&f.root));
    assert!(matches!(resumed, Err(Error::RecoveryPending)));
    assert_eq!(locator_temporaries(&f.root).len(), 1);
    assert!(!ntv_core::resume(&f.root).unwrap().recovery_pending);
    assert!(locator_temporaries(&f.root).is_empty());
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "one\n");
    assert!(f.owner().status().unwrap().is_empty());
    f.write("a", "three\n");
    Fixture::save(&f.root, "three");

    // The same name holding anything else is preserved and still blocks.
    let undo = with_fault("locator_temp_written", || f.owner().undo());
    assert!(matches!(undo, Err(Error::RecoveryPending)));
    let leftover = locator_temporaries(&f.root).remove(0);
    fs::write(&leftover, b"not a locator").unwrap();
    assert!(matches!(
        ntv_core::resume(&f.root),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(fs::read(&leftover).unwrap(), b"not a locator");
    fs::remove_file(&leftover).unwrap();
    assert!(!ntv_core::resume(&f.root).unwrap().recovery_pending);
    // "three" was saved on top of the undone state, so undo returns to "one".
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "one\n");

    // #6: a directory created while restoring is synced in its parent. A kill
    // right after mkdir (before its chmod and sync) leaves an empty directory,
    // here without owner search under umask 0177; the retry finds it existing
    // and empty, repairs owner access and syncs it before writing inside.
    f.write("deep/er/file", "nested\n");
    Fixture::save(&f.root, "nested");
    fs::remove_dir_all(f.root.join("deep")).unwrap();
    Fixture::save(&f.root, "removed");
    let umask = unsafe { libc::umask(0o177) };
    let undo = with_fault("directory_created", || f.owner().undo());
    assert!(matches!(undo, Err(Error::RecoveryPending)));
    let deep = fs::metadata(f.root.join("deep")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&deep.permissions()) & 0o777,
        0o600
    );
    let resumed = with_fault("directory_synced", || ntv_core::resume(&f.root));
    assert!(matches!(resumed, Err(Error::RecoveryPending)));
    assert!(
        !f.root.join("deep/er").exists(),
        "resynced before going deeper"
    );
    assert!(!ntv_core::resume(&f.root).unwrap().recovery_pending);
    unsafe { libc::umask(umask) };
    assert_eq!(
        fs::read_to_string(f.root.join("deep/er/file")).unwrap(),
        "nested\n"
    );
    f.owner().verify().unwrap();
    assert!(f.owner().status().unwrap().is_empty());

    // #5 for `start`: an interrupted first locator publish is cleaned up when
    // start is repeated.
    let root = f.temp.path().join("second");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("x"), "x\n").unwrap();
    let store = f.temp.path().join("second-store");
    let started = with_fault("start_locator_temp_written", || {
        ntv_core::start(&root, Some(&store))
    });
    assert!(started.is_err());
    assert_eq!(locator_temporaries(&root).len(), 1);
    assert!(!root.join(".ntv").exists());
    let started = with_fault("locator_quarantined", || {
        ntv_core::start(&root, Some(&store))
    });
    assert!(started.is_err());
    assert!(!root.join(".ntv").exists());
    ntv_core::start(&root, Some(&store)).unwrap();
    assert!(locator_temporaries(&root).is_empty());
    assert!(
        Context::discover(&root)
            .unwrap()
            .status()
            .unwrap()
            .is_empty()
    );
}
