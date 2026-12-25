mod common;
use common::Fixture;
use ntv_core::Error;
use serial_test::serial;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
fn fault(point: &str) {
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", point);
    }
}
fn clear() {
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
}
fn temporary(f: &Fixture) -> PathBuf {
    walkdir::WalkDir::new(&f.root)
        .into_iter()
        .map(Result::unwrap)
        .find(|e| {
            e.file_type().is_file() && e.file_name().to_string_lossy().starts_with(".ntv-tmp-")
        })
        .unwrap()
        .into_path()
}
#[test]
#[serial]
fn prejournal_navigation_custody_survives_retry_verify_and_backup() {
    for point in [
        "navigation_record_installed",
        "snapshot_installed_before_journal",
    ] {
        let f = Fixture::new(&[("a", "one")]);
        f.write("a", "two");
        Fixture::save(&f.root, "two");
        let id = uuid::Uuid::new_v4();
        let args = serde_json::json!({"undo":true});
        let mut c = f.owner();
        c.request("undo", id, &args).unwrap();
        fault(point);
        assert!(c.undo().is_err());
        clear();
        assert!(!f.store.join("transaction.json").exists());
        assert_eq!(fs::read(f.root.join("a")).unwrap(), b"two");
        let mut c = f.owner();
        c.request("undo", id, &args).unwrap();
        c.undo().unwrap();
        f.owner().verify().unwrap();
        f.owner().backup(&f.temp.path().join("backup")).unwrap();
        assert_eq!(fs::read(f.root.join("a")).unwrap(), b"one");
    }
}
#[test]
#[serial]
fn replacement_of_exact_temporary_inode_is_retained_and_refused() {
    let f = Fixture::new(&[("a", "one")]);
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    fault("temp_written");
    assert!(f.owner().undo().is_err());
    clear();
    let temp = temporary(&f);
    let original = f.temp.path().join("original-partial");
    fs::rename(&temp, &original).unwrap();
    fs::write(&temp, b"").unwrap();
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(
        ntv_core::resume(&f.root),
        Err(Error::RecoveryPending)
    ));
    assert!(temp.exists());
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"two");
    fs::rename(&temp, f.temp.path().join("retained-substitute")).unwrap();
    fs::rename(original, &temp).unwrap();
    ntv_core::resume(&f.root).unwrap();
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"one");
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn creation_without_identity_record_requires_preservation_before_resume() {
    let f = Fixture::new(&[("a", "one")]);
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    fault("temp_created_before_custody");
    assert!(f.owner().undo().is_err());
    clear();
    let temp = temporary(&f);
    assert!(matches!(
        ntv_core::resume(&f.root),
        Err(Error::RecoveryPending)
    ));
    assert!(temp.exists());
    fs::rename(temp, f.temp.path().join("retained-unregistered-temporary")).unwrap();
    ntv_core::resume(&f.root).unwrap();
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"one");
}
#[test]
#[serial]
fn unchanged_owner_and_worker_saves_release_only_successful_owned_spools() {
    let f = Fixture::new(&[("a", "one")]);
    f.grant("a");
    let work = f.work("worker");
    let spool = f.temp.path().join("data/capture-spool");
    for _ in 0..3 {
        assert_eq!(f.owner().save("unchanged").unwrap().changed, 0);
        Fixture::save(&work, "unchanged");
        assert_eq!(fs::read_dir(&spool).unwrap().count(), 0);
    }
    fault("metadata_updated");
    assert!(f.owner().save("interrupted unchanged").is_err());
    clear();
    let retained = fs::read_dir(&spool).unwrap().count();
    assert!(retained > 0);
    ntv_core::resume(&f.root).unwrap();
    assert_eq!(f.owner().save("unchanged again").unwrap().changed, 0);
    assert_eq!(fs::read_dir(spool).unwrap().count(), retained);
}
#[test]
#[serial]
fn directory_component_collisions_are_incomplete_without_false_deletions() {
    let f = Fixture::new(&[("saved", "one")]);
    f.write("A/x", "x");
    f.write("a/y", "y");
    let report = f.owner().status_report().unwrap();
    assert!(report.incomplete);
    assert!(report.changes.is_empty());
    assert_eq!(report.diagnostics[0].code, "PATH_COLLISION");
    assert!(f.owner().save("collision").is_err());
}
