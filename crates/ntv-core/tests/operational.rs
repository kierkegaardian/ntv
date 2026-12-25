#[path = "common/bundle.rs"]
mod bundle;
mod common;
use common::Fixture;
use ntv_core::{Error, check_backup, usage};
use serial_test::serial;
use std::{fs, path::Path};

#[test]
#[serial]
fn owner_reports_are_deterministic_and_write_free() {
    let canary = format!("FAKE-NTV-VISIBILITY-{}", uuid::Uuid::new_v4());
    let f = Fixture::new(&[("file", &canary)]);
    f.grant("file");
    let work = f.work("inspect");
    f.write("file", "unsaved remains unsaved");
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let first = serde_json::to_vec(&usage(&f.root).unwrap().0).unwrap();
    assert_eq!(
        first,
        serde_json::to_vec(&usage(&f.root).unwrap().0).unwrap()
    );
    assert!(!String::from_utf8(first).unwrap().contains(&canary));
    let check = serde_json::to_vec(&check_backup(&f.root, &backup).unwrap().0).unwrap();
    assert_eq!(
        check,
        serde_json::to_vec(&check_backup(&f.root, &backup).unwrap().0).unwrap()
    );
    assert!(!String::from_utf8(check).unwrap().contains(&canary));
    let (report, guard) = usage(&f.root).unwrap();
    let files: Vec<_> = walkdir::WalkDir::new(&f.store)
        .into_iter()
        .map(Result::unwrap)
        .filter(|e| e.file_type().is_file())
        .collect();
    assert_eq!(report.local.files, files.len() as u64);
    assert_eq!(
        report.local.bytes,
        files
            .iter()
            .map(|e| e.metadata().unwrap().len())
            .sum::<u64>()
    );
    assert_eq!(
        report.local.bytes,
        report
            .local_by_category
            .values()
            .map(|c| c.bytes)
            .sum::<u64>()
    );
    drop(guard);
    for file in [&backup, &f.temp.path().join("absent")] {
        assert!(matches!(check_backup(&work, file), Err(Error::OwnerOnly)));
    }
    assert!(matches!(usage(&work), Err(Error::OwnerOnly)));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn pending_recovery_and_archive_cleanup_are_never_applied() {
    let f = Fixture::new(&[("file", "old")]);
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    f.write("file", "new");
    let mut owner = f.owner();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared");
    }
    assert!(matches!(
        owner.save("interrupt"),
        Err(Error::RecoveryPending)
    ));
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let before = bundle::fingerprint(f.temp.path());
    assert!(matches!(usage(&f.root), Err(Error::RecoveryPending)));
    assert!(matches!(
        check_backup(&f.root, &backup),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    ntv_core::resume(&f.root).unwrap(); // Explicit recovery for the next fixture phase.
    let args = ntv_core::retention::ArchiveSelection {
        keep_from: "current".into(),
        paths: vec![],
        all: true,
        output: f.temp.path().join("pack"),
    };
    let owner = f.owner();
    owner
        .archive(args.clone(), &owner.archive_preview(args).unwrap().id)
        .unwrap();
    // A pending cleanup is advisory state, not permission for a read to delete.
    let path = f.store.join("retention/catalog.json");
    let mut catalog: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for record in catalog["archives"].as_object_mut().unwrap().values_mut() {
        record["cleanup"] = true.into();
    }
    fs::write(path, serde_json::to_vec(&catalog).unwrap()).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    usage(&f.root).unwrap();
    check_backup(&f.root, &backup).unwrap();
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn symlinks_nonregular_inputs_and_malformed_paths_fail_without_writes() {
    let f = Fixture::new(&[("file", "value")]);
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    let leaf = f.temp.path().join("leaf");
    std::os::unix::fs::symlink(&backup, &leaf).unwrap();
    let parent = f.temp.path().join("parent");
    std::os::unix::fs::symlink(f.temp.path(), &parent).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    for path in [
        leaf,
        parent.join("backup"),
        f.temp.path().to_path_buf(),
        f.temp.path().join("missing"),
        f.temp.path().join("../backup"),
    ] {
        assert!(check_backup(&f.root, &path).is_err(), "{}", path.display());
    }
    for path in ["", "./backup", "backup/", "a//b", "a/./b", "a\\b", "a\0b"] {
        assert!(check_backup(&f.root, Path::new(path)).is_err());
    }
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    let link = f.store.join("outside");
    std::os::unix::fs::symlink(&backup, &link).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert!(usage(&f.root).is_err());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    fs::remove_file(&link).unwrap();
    let locator = f.root.join(".ntv");
    fs::rename(&locator, f.temp.path().join("locator")).unwrap();
    std::os::unix::fs::symlink(f.temp.path().join("locator"), locator).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert!(usage(&f.root).is_err());
    assert!(check_backup(&f.root, &backup).is_err());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}
