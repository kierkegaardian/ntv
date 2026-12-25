mod common;
use common::Fixture;
use ntv_core::{CombineResult, ConflictResolution, Context, Error};
use serial_test::serial;
use std::{fs, path::Path};

#[test]
#[serial]
fn combine_preserves_dirty_owner_additions_deletions_and_modifications() {
    let f = Fixture::new(&[("a", "base"), ("b", "base"), ("deleted", "base")]);
    f.grant(".");
    let w = f.work("edit");
    Fixture::write_at(&w, "a", "agent");
    Fixture::save(&w, "agent edit");
    f.write("b", "owner unsaved");
    f.write("new", "owner new");
    fs::remove_file(f.root.join("deleted")).unwrap();
    f.owner().combine("edit").unwrap();
    assert_eq!(fs::read_to_string(f.root.join("a")).unwrap(), "agent");
    assert_eq!(
        fs::read_to_string(f.root.join("b")).unwrap(),
        "owner unsaved"
    );
    assert_eq!(fs::read_to_string(f.root.join("new")).unwrap(), "owner new");
    assert!(!f.root.join("deleted").exists());
    assert!(
        f.owner()
            .history()
            .unwrap()
            .iter()
            .any(|e| e.intent == "automatic safety save before combine")
    );
}

#[test]
#[serial]
fn changed_permissions_never_turn_unseen_absence_into_deletion() {
    let f = Fixture::new(&[("safe/a", "base"), ("later", "keep")]);
    f.grant("safe");
    let w = f.work("edit");
    f.grant("later");
    Fixture::write_at(&w, "safe/a", "edit");
    assert!(matches!(
        Context::discover(&w).unwrap().save("edit"),
        Err(Error::RefreshRequired)
    ));
    assert_eq!(f.owner().read(Path::new("later")).unwrap(), b"keep");
    assert!(matches!(
        f.owner().combine("edit"),
        Err(Error::RefreshRequired)
    ));
}

#[test]
#[serial]
fn namespace_collision_is_a_resolvable_group_not_a_published_invalid_tree() {
    let f = Fixture::new(&[("base", "base")]);
    f.grant(".");
    let a = f.work("file");
    let b = f.work("directory");
    Fixture::write_at(&a, "entry", "file");
    Fixture::write_at(&b, "entry/child", "child");
    Fixture::save(&a, "file");
    Fixture::save(&b, "directory");
    f.owner().combine("file").unwrap();
    assert!(matches!(
        f.owner().combine("directory").unwrap(),
        CombineResult::Conflicts { .. }
    ));
    f.owner().verify().unwrap();
    f.owner()
        .resolve("directory", Path::new("entry"), ConflictResolution::Work)
        .unwrap();
    f.owner().combine("directory").unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("entry/child")).unwrap(),
        "child"
    );
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn restricted_full_store_verification_is_denied() {
    let f = Fixture::new(&[("safe/a", "base")]);
    f.grant("safe");
    let w = f.work("edit");
    assert!(matches!(
        Context::discover(&w).unwrap().verify(),
        Err(Error::OwnerOnly)
    ));
}

#[test]
#[serial]
fn independent_lines_merge_and_executable_modes_survive() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new(&[
        ("code", "one\ntwo\nthree\nfour\nfive\n"),
        ("run.sh", "#!/bin/sh\nexit 0\n"),
    ]);
    fs::set_permissions(f.root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    Fixture::save(&f.root, "executable");
    f.grant(".");
    let a = f.work("first");
    let b = f.work("last");
    // Format 5: work directories get the saved mode within the restore cap
    // (their own folder is 0700).
    assert_eq!(
        fs::metadata(a.join("run.sh")).unwrap().permissions().mode() & 0o777,
        0o755
    );
    Fixture::write_at(&a, "code", "ONE\ntwo\nthree\nfour\nfive\n");
    Fixture::write_at(&b, "code", "one\ntwo\nthree\nfour\nFIVE\n");
    Fixture::save(&a, "first");
    Fixture::save(&b, "last");
    f.owner().combine("first").unwrap();
    f.owner().combine("last").unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("code")).unwrap(),
        "ONE\ntwo\nthree\nfour\nFIVE\n"
    );
    assert_ne!(
        fs::metadata(f.root.join("run.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0
    );
}

#[test]
#[serial]
fn interrupted_application_replays_once_and_preserves_unexpected_bytes() {
    for point in [
        "journal_prepared",
        "temp_created",
        "temp_written",
        "temp_synced",
        "file_exchanged",
        "displaced_verified",
        "file_renamed",
        "materialize_written",
        "removal_checked",
        "removal_quarantined",
        "materialize_removed",
        "materialization_complete",
        "locator_updated",
        "metadata_updated",
        "state_published",
    ] {
        let f = Fixture::new(&[("a", "base"), ("remove", "before-image")]);
        f.grant(".");
        let w = f.work("edit");
        Fixture::write_at(&w, "a", "agent");
        fs::remove_file(w.join("remove")).unwrap();
        Fixture::save(&w, "edit");
        unsafe {
            std::env::set_var("NTV_TEST_FAILPOINT", point);
        }
        assert!(f.owner().combine("edit").is_err(), "{point}");
        unsafe {
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
        assert!(matches!(
            Context::discover(&f.root),
            Err(Error::RecoveryPending)
        ));
        ntv_core::resume(&f.root).unwrap();
        let owner = f.owner();
        assert_eq!(
            fs::read_to_string(f.root.join("a")).unwrap(),
            "agent",
            "{point}"
        );
        owner.verify().unwrap();
        assert!(!f.root.join("remove").exists());
        assert_eq!(
            owner
                .history()
                .unwrap()
                .iter()
                .filter(|e| e.action == "combine")
                .count(),
            1
        );
        assert!(!f.store.join("transaction.json").exists());
    }
    let f = Fixture::new(&[("a", "base")]);
    f.grant(".");
    let w = f.work("edit");
    Fixture::write_at(&w, "a", "agent");
    Fixture::save(&w, "edit");
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared");
    }
    assert!(f.owner().combine("edit").is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    f.write("a", "external unexpected");
    assert!(matches!(
        Context::discover(&f.root),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "external unexpected"
    );
}
