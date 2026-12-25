mod common;
use common::Fixture;
use ntv_core::{Error, backup_coverage, rehearse_backup};
use serial_test::serial;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};
use uuid::Uuid;

#[test]
#[serial]
fn coverage_distinguishes_old_current_unsaved_and_other_projects() {
    let f = Fixture::new(&[("edit", "old")]);
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    f.write("edit", "new");
    Fixture::save(&f.root, "new saved");
    f.write("edit", "unsaved");
    let (r, g) = backup_coverage(&f.root, &backup, false).unwrap();
    assert!(!r.current_saved_covered);
    assert_eq!(
        r.states.iter().map(|s| s.coverage).collect::<Vec<_>>(),
        ["covered", "missing"]
    );
    assert_eq!(r.unsaved["status"], "not_inspected");
    drop(g);
    let (r, g) = backup_coverage(&f.root, &backup, true).unwrap();
    assert_eq!(r.unsaved["changes"][0]["path"], "edit");
    drop(g);
    let newer = f.temp.path().join("newer");
    f.owner().backup(&newer).unwrap();
    let (r, g) = backup_coverage(&f.root, &newer, true).unwrap();
    assert!(r.current_saved_covered);
    assert_eq!(r.unsaved["covered"], false);
    drop(g);
    let other = f.temp.path().join("other");
    fs::create_dir(&other).unwrap();
    ntv_core::start(&other, Some(&f.temp.path().join("other-store"))).unwrap();
    assert!(backup_coverage(&other, &backup, false).is_err());
}

#[test]
#[serial]
fn coverage_and_rehearsal_refuse_workers_and_unsafe_input_before_probe() {
    let f = Fixture::new(&[("edit", "old")]);
    f.grant("edit");
    let work = f.work("worker");
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    for file in [&backup, &f.temp.path().join("absent")] {
        assert!(matches!(
            backup_coverage(&work, file, true),
            Err(Error::OwnerOnly)
        ));
        assert!(matches!(
            rehearse_backup(&work, file, &f.temp.path().join("out"), Uuid::new_v4()),
            Err(Error::OwnerOnly)
        ));
    }
    let linked = f.temp.path().join("linked");
    symlink(&backup, &linked).unwrap();
    assert!(backup_coverage(&f.root, &linked, false).is_err());
    assert!(rehearse_backup(&f.root, &linked, &f.temp.path().join("out"), Uuid::new_v4()).is_err());
    assert!(!f.temp.path().join("out").exists());
}

#[test]
#[serial]
fn rehearsal_restores_exact_bytes_modes_and_replays_without_live_changes() {
    let f = Fixture::new(&[("edit", "saved"), ("run", "executable")]);
    fs::set_permissions(f.root.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
    Fixture::save(&f.root, "executable");
    f.grant("edit");
    let _work = f.work("worker");
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    f.write("edit", "unsaved");
    let registry = fs::read(f.temp.path().join("data/registry.json")).unwrap();
    let state = fs::read(f.store.join("state.json")).unwrap();
    let out = f.temp.path().join("out");
    let id = Uuid::new_v4();
    let (r, g) = rehearse_backup(&f.root, &backup, &out, id).unwrap();
    assert_eq!(r.files, 2);
    drop(g);
    assert_eq!(fs::read(out.join("files/edit")).unwrap(), b"saved");
    assert_eq!(
        fs::metadata(out.join("files/run"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert!(!out.join("files/.ntv").exists());
    for e in fs::read_dir(out.join("store/executions")).unwrap() {
        let v: serde_json::Value =
            serde_json::from_slice(&fs::read(e.unwrap().path()).unwrap()).unwrap();
        assert_eq!(v["status"], "revoked");
    }
    let receipt = fs::read(out.join("receipt.json")).unwrap();
    let (replayed, g) = rehearse_backup(&f.root, &backup, &out, id).unwrap();
    drop(g);
    assert_eq!(
        serde_json::to_value(r).unwrap(),
        serde_json::to_value(replayed).unwrap()
    );
    assert_eq!(fs::read(out.join("receipt.json")).unwrap(), receipt);
    assert_eq!(
        fs::read(f.temp.path().join("data/registry.json")).unwrap(),
        registry
    );
    assert_eq!(fs::read(f.store.join("state.json")).unwrap(), state);
    assert_eq!(fs::read(f.root.join("edit")).unwrap(), b"unsaved");
    fs::write(out.join("files/edit"), "tampered").unwrap();
    assert!(rehearse_backup(&f.root, &backup, &out, id).is_err());
    assert_eq!(fs::read(out.join("files/edit")).unwrap(), b"tampered");
}

#[test]
#[serial]
fn rehearsal_interruptions_preserve_attempts_and_resume_original_request() {
    let f = Fixture::new(&[("edit", "saved")]);
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    for point in [
        "rehearsal_requested",
        "rehearsal_extracted",
        "rehearsal_verified",
        "rehearsal_materialized",
        "rehearsal_ready",
        "rehearsal_published",
    ] {
        let out = f.temp.path().join(point);
        let id = Uuid::new_v4();
        unsafe {
            std::env::set_var("NTV_TEST_FAILPOINT", point);
        }
        assert!(matches!(
            rehearse_backup(&f.root, &backup, &out, id),
            Err(Error::RecoveryPending)
        ));
        unsafe {
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
        let sandbox = f.temp.path().join(format!(".ntv-rehearsal-{id}"));
        let before = fs::read_dir(&sandbox).unwrap().count();
        let (_, g) = rehearse_backup(&f.root, &backup, &out, id).unwrap();
        drop(g);
        assert_eq!(fs::read(out.join("files/edit")).unwrap(), b"saved");
        assert!(fs::read_dir(sandbox).unwrap().count() >= before.saturating_sub(1));
    }
}

#[test]
#[serial]
fn rehearsal_preserves_existing_destinations_and_exact_input_identity() {
    let f = Fixture::new(&[("edit", "saved")]);
    let backup = f.temp.path().join("backup");
    f.owner().backup(&backup).unwrap();
    let out = f.temp.path().join("out");
    fs::create_dir(&out).unwrap();
    assert!(rehearse_backup(&f.root, &backup, &out, Uuid::new_v4()).is_err());
    assert!(out.is_dir());
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    for target in [
        &f.root.join("out"),
        &f.store.join("out"),
        &f.temp.path().join("data/out"),
    ] {
        assert!(matches!(
            rehearse_backup(&f.root, &backup, target, Uuid::new_v4()),
            Err(Error::StoreInsideView)
        ));
        assert!(!target.exists());
    }
    let link = f.temp.path().join("link");
    symlink(&out, &link).unwrap();
    assert!(rehearse_backup(&f.root, &backup, &link, Uuid::new_v4()).is_err());
    assert!(link.is_symlink());
    let id = Uuid::new_v4();
    let fresh = f.temp.path().join("fresh");
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "rehearsal_requested");
    }
    assert!(rehearse_backup(&f.root, &backup, &fresh, id).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let bytes = fs::read(&backup).unwrap();
    // The same backup with something after its end is no backup.
    fs::write(&backup, [bytes.as_slice(), b"\n"].concat()).unwrap();
    assert!(matches!(
        rehearse_backup(&f.root, &backup, &fresh, id),
        Err(Error::Integrity(_))
    ));
    // Another valid backup of the project under the same name.
    fs::remove_file(&backup).unwrap();
    Fixture::write_at(&f.root, "edit", "saved later");
    Fixture::save(&f.root, "later");
    f.owner().backup(&backup).unwrap();
    assert!(matches!(
        rehearse_backup(&f.root, &backup, &fresh, id),
        Err(Error::RequestMismatch)
    ));
    assert!(!fresh.exists());
}
