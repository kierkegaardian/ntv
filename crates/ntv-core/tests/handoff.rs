mod common;
use common::Fixture;
use ntv_core::{ConflictResolution, Context, Error, HandoffPhase, IssueOptions};
use serial_test::serial;
use std::{fs, path::Path};
use uuid::Uuid;

fn issue(f: &Fixture, id: Uuid, source: Uuid, options: IssueOptions) -> ntv_core::IssueResult {
    let owner = f.owner();
    owner
        .request(
            "session_replace",
            id,
            &serde_json::json!({"source":source,"options":options}),
        )
        .unwrap();
    owner
        .issue_execution("task", Some(source), options)
        .unwrap()
}

#[test]
#[serial]
fn replacement_preserves_saved_and_unsaved_states_in_separate_directories() {
    let f = Fixture::new(&[("code", "base\n")]);
    f.grant(".");
    let a = f.work("task");
    Fixture::write_at(&a, "code", "saved\n");
    Fixture::save(&a, "fix");
    Fixture::write_at(&a, "code", "experiment\n");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let r = issue(&f, Uuid::new_v4(), source, IssueOptions::default());
    assert!(!r.pending_conflicts);
    assert_ne!(a, r.directory);
    assert!(matches!(Context::discover(&a), Err(Error::SessionRevoked)));
    let b = Context::discover(&r.directory).unwrap();
    assert_eq!(b.read(Path::new("code")).unwrap(), b"saved\n");
    assert_eq!(fs::read(r.directory.join("code")).unwrap(), b"experiment\n");
    assert_eq!(fs::read(a.join("code")).unwrap(), b"experiment\n");
    assert_eq!(b.status().unwrap().len(), 1);
    f.owner().combine("task").unwrap();
    assert_eq!(fs::read(f.root.join("code")).unwrap(), b"saved\n");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn handoff_resolution_of_an_experiment_does_not_submit_it() {
    let f = Fixture::new(&[("code", "base\n"), ("fix", "base\n")]);
    f.grant(".");
    let a = f.work("task");
    Fixture::write_at(&a, "fix", "saved fix\n");
    Fixture::save(&a, "fix");
    Fixture::write_at(&a, "code", "unsaved experiment\n");
    f.write("code", "owner change\n");
    Fixture::save(&f.root, "owner advance");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let id = Uuid::new_v4();
    let r = issue(&f, id, source, IssueOptions::default());
    assert!(r.pending_conflicts);
    assert!(Context::discover(&r.directory).is_err());
    let info = f.owner().inspect_handoff(id).unwrap();
    assert_eq!(info["conflicts"][0]["phase"], "unsaved");
    let file = f.temp.path().join("resolution");
    fs::write(&file, "reviewed experiment\n").unwrap();
    f.owner()
        .resolve_handoff_file(id, HandoffPhase::Unsaved, Path::new("code"), &file)
        .unwrap();
    let done = issue(&f, id, source, IssueOptions::default());
    assert!(!done.pending_conflicts);
    assert_eq!(done.session_id, r.session_id);
    let b = Context::discover(&done.directory).unwrap();
    assert_eq!(b.read(Path::new("code")).unwrap(), b"owner change\n");
    assert_eq!(
        fs::read(done.directory.join("code")).unwrap(),
        b"reviewed experiment\n"
    );
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn revoke_capture_failure_is_resumable_without_new_session_identity() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    let a = f.work("task");
    Fixture::write_at(&a, "code", "dirty");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let id = Uuid::new_v4();
    let args = serde_json::json!({"source":source,"options":IssueOptions::default()});
    let owner = f.owner();
    owner.request("session_replace", id, &args).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "session_revoked");
    }
    assert!(
        owner
            .issue_execution("task", Some(source), IssueOptions::default())
            .is_err()
    );
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    assert!(matches!(Context::discover(&a), Err(Error::SessionRevoked)));
    let target = f.owner().inspect_handoff(id).unwrap()["replacement_session"].clone();
    assert!(matches!(
        f.owner().close("task"),
        Err(Error::RecoveryPending)
    ));
    let r = issue(&f, id, source, IssueOptions::default());
    assert_eq!(serde_json::json!(r.session_id), target);
    assert_eq!(fs::read(r.directory.join("code")).unwrap(), b"dirty");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn saved_and_unsaved_conflict_resolutions_are_distinct() {
    let f = Fixture::new(&[("code", "base")]);
    f.grant(".");
    let a = f.work("task");
    Fixture::write_at(&a, "code", "saved");
    Fixture::save(&a, "save");
    Fixture::write_at(&a, "code", "experiment");
    f.write("code", "owner");
    Fixture::save(&f.root, "advance");
    let source = f.owner().execution_sessions("task").unwrap()[0].id;
    let id = Uuid::new_v4();
    assert!(issue(&f, id, source, IssueOptions::default()).pending_conflicts);
    f.owner()
        .resolve_handoff(
            id,
            HandoffPhase::Saved,
            Path::new("code"),
            ConflictResolution::Project,
        )
        .unwrap();
    assert!(issue(&f, id, source, IssueOptions::default()).pending_conflicts);
    f.owner()
        .resolve_handoff(
            id,
            HandoffPhase::Unsaved,
            Path::new("code"),
            ConflictResolution::Work,
        )
        .unwrap();
    let r = issue(&f, id, source, IssueOptions::default());
    assert!(!r.pending_conflicts);
    assert_eq!(
        Context::discover(&r.directory)
            .unwrap()
            .read(Path::new("code"))
            .unwrap(),
        b"owner"
    );
    assert_eq!(fs::read(r.directory.join("code")).unwrap(), b"experiment");
}
