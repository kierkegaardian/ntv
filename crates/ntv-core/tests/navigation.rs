mod common;
use common::Fixture;
use ntv_core::Error;
use serial_test::serial;
use std::fs;
use uuid::Uuid;

fn value(f: &Fixture) -> String {
    fs::read_to_string(f.root.join("note")).unwrap()
}
#[test]
#[serial]
fn repeated_undo_redo_and_empty_save_do_not_follow_audit_parents() {
    let f = Fixture::new(&[("note", "v1")]);
    for v in ["v2", "v3"] {
        f.write("note", v);
        Fixture::save(&f.root, v);
    }
    let state = fs::read(f.store.join("state.json")).unwrap();
    assert_eq!(f.owner().save("unchanged").unwrap().changed, 0);
    let before: serde_json::Value = serde_json::from_slice(&state).unwrap();
    let after: serde_json::Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    assert_eq!(before["head"], after["head"]);
    assert!(after["next_operation"].as_u64().unwrap() > before["next_operation"].as_u64().unwrap());
    for v in ["v2", "v1"] {
        f.owner().undo().unwrap();
        assert_eq!(value(&f), v);
    }
    assert!(matches!(f.owner().undo(), Err(Error::NoEarlierChange)));
    for v in ["v2", "v3"] {
        f.owner().redo().unwrap();
        assert_eq!(value(&f), v);
    }
    assert!(matches!(f.owner().redo(), Err(Error::NoRedo)));
    f.owner().undo().unwrap();
    f.write("note", "branch");
    Fixture::save(&f.root, "branch");
    assert!(matches!(f.owner().redo(), Err(Error::NoRedo)));
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn dirty_redo_restores_work_as_unsaved_and_refuses_obstruction() {
    let f = Fixture::new(&[("note", "saved")]);
    f.write("note", "dirty");
    f.owner().undo().unwrap();
    assert_eq!(value(&f), "saved");
    f.write("note", "obstruction");
    assert!(matches!(f.owner().redo(), Err(Error::UnsavedChanges)));
    assert_eq!(value(&f), "obstruction");
    f.write("note", "saved");
    f.owner().redo().unwrap();
    assert_eq!(value(&f), "dirty");
    assert_eq!(f.owner().status().unwrap().len(), 1);
    f.owner().undo().unwrap();
    assert_eq!(value(&f), "saved");
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn captured_phase_requires_exact_retry_and_record_integrity() {
    let f = Fixture::new(&[("note", "saved")]);
    f.write("note", "dirty");
    let id = Uuid::new_v4();
    let args = serde_json::json!({"test":"undo"});
    let mut c = f.owner();
    c.request("undo", id, &args).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "navigation_captured");
    }
    assert!(matches!(c.undo(), Err(Error::RecoveryPending)));
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    f.write("note", "later");
    let mut c = f.owner();
    c.request("undo", id, &args).unwrap();
    assert!(matches!(c.undo(), Err(Error::RecoveryPending)));
    f.write("note", "dirty");
    let mut c = f.owner();
    c.request("undo", id, &args).unwrap();
    c.undo().unwrap();
    f.write("note", "later");
    assert!(f.owner().request("undo", id, &args).unwrap().is_some());
    assert_eq!(value(&f), "later");
    f.write("note", "saved");
    let head: serde_json::Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    fs::remove_file(f.store.join(format!(
        "recovery/navigation-state-{}.json",
        head["head"].as_str().unwrap()
    )))
    .unwrap();
    assert!(matches!(f.owner().redo(), Err(Error::Integrity(_))));
    assert!(matches!(f.owner().verify(), Err(Error::Integrity(_))));
}
