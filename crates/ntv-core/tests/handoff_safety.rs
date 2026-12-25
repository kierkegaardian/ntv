mod common;
use common::Fixture;
use ntv_core::{Context, Error, IssueOptions};
use serial_test::serial;
use std::fs;
use uuid::Uuid;

fn begin(f: &Fixture, id: Uuid, source: Uuid, options: &IssueOptions) -> Context {
    let owner = f.owner();
    owner
        .request(
            "session_replace",
            id,
            &serde_json::json!({"source":source,"options":options}),
        )
        .unwrap();
    owner
}

#[test]
#[serial]
fn unavailable_source_is_revoked_before_capture_failure() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    let root = f.work("task");
    Fixture::write_at(&root, "code", "unsaved");
    let cached = Context::discover(&root).unwrap();
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let retained = f.temp.path().join("retained");
    fs::rename(&root, &retained).unwrap();
    let id = Uuid::new_v4();
    let options = IssueOptions::default();
    assert!(matches!(
        begin(&f, id, source, &options).issue_execution("task", Some(source), options.clone()),
        Err(Error::RecoveryPending)
    ));
    assert!(matches!(cached.status(), Err(Error::SessionRevoked)));
    assert_eq!(fs::read(retained.join("code")).unwrap(), b"unsaved");
    fs::rename(retained, &root).unwrap();
    let result = begin(&f, id, source, &options)
        .issue_execution("task", Some(source), options)
        .unwrap();
    assert_eq!(fs::read(result.directory.join("code")).unwrap(), b"unsaved");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn invalid_present_locator_cannot_use_saved_only() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    let root = f.work("task");
    Fixture::write_at(&root, "code", "unsaved");
    let cached = Context::discover(&root).unwrap();
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let locator = fs::read(root.join(".ntv")).unwrap();
    fs::remove_file(root.join(".ntv")).unwrap();
    let options = IssueOptions {
        saved_only: true,
        ..Default::default()
    };
    let id = Uuid::new_v4();
    assert!(matches!(
        begin(&f, id, source, &options).issue_execution("task", Some(source), options),
        Err(Error::RecoveryPending)
    ));
    assert!(matches!(cached.status(), Err(Error::SessionRevoked)));
    assert_eq!(fs::read(root.join("code")).unwrap(), b"unsaved");
    fs::write(root.join(".ntv"), locator).unwrap();
    f.owner().cancel_handoff(id).unwrap();
    let owner = f.owner();
    let options = IssueOptions::default();
    owner
        .request(
            "session_issue",
            Uuid::new_v4(),
            &serde_json::json!({"options":options}),
        )
        .unwrap();
    let result = owner.issue_execution("task", None, options).unwrap();
    assert_eq!(fs::read(result.directory.join("code")).unwrap(), b"unsaved");
    assert!(matches!(cached.status(), Err(Error::SessionRevoked)));
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn destination_write_failure_keeps_revocation_and_capture() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    let root = f.work("task");
    Fixture::write_at(&root, "code", "unsaved");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let id = Uuid::new_v4();
    let options = IssueOptions::default();
    let owner = begin(&f, id, source, &options);
    unsafe {
        std::env::set_var("NTV_TEST_DISK_FULL_AT", "handoff_destination");
    }
    let failed = owner.issue_execution("task", Some(source), options.clone());
    unsafe {
        std::env::remove_var("NTV_TEST_DISK_FULL_AT");
    }
    assert!(failed.is_err());
    assert!(matches!(
        Context::discover(&root),
        Err(Error::SessionRevoked)
    ));
    let info = f.owner().inspect_handoff(id).unwrap();
    Fixture::write_at(&root, "code", "later bytes");
    let result = begin(&f, id, source, &options)
        .issue_execution("task", Some(source), options)
        .unwrap();
    assert_eq!(
        serde_json::json!(result.session_id),
        info["replacement_session"]
    );
    assert_eq!(fs::read(result.directory.join("code")).unwrap(), b"unsaved");
    assert_eq!(fs::read(root.join("code")).unwrap(), b"later bytes");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn verify_rejects_corrupt_handoff_target_fields() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    f.work("task");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let id = Uuid::new_v4();
    let options = IssueOptions::default();
    begin(&f, id, source, &options)
        .issue_execution("task", Some(source), options)
        .unwrap();
    let path = walkdir::WalkDir::new(f.store.join("handoffs"))
        .into_iter()
        .filter_map(Result::ok)
        .find(|e| e.file_type().is_file())
        .unwrap()
        .into_path();
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (field, value) in [
        ("delivered_manifest", serde_json::json!("0".repeat(64))),
        ("status", serde_json::json!("revoked")),
        ("instance_id", serde_json::json!(Uuid::new_v4())),
        ("view_id", serde_json::json!(Uuid::new_v4())),
        ("revision", serde_json::json!(0)),
    ] {
        let mut corrupted = original.clone();
        corrupted["target"][field] = value;
        fs::write(&path, serde_json::to_vec(&corrupted).unwrap()).unwrap();
        assert!(f.owner().verify().is_err(), "accepted corrupt {field}");
    }
    fs::write(path, serde_json::to_vec(&original).unwrap()).unwrap();
    f.owner().verify().unwrap();
}
