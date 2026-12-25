mod common;
use common::Fixture;
use ntv_core::{CombineResult, Context, Error, PrincipalKind, RuleEffect};
use serial_test::serial;
use std::{fs, path::Path};

#[test]
#[serial]
fn refresh_does_not_expand_task_scope_or_delete_newly_granted_unseen_files() {
    let f = Fixture::new(&[("safe/a", "base"), ("later", "keep")]);
    f.grant("safe");
    let w = f.work("edit");
    Fixture::write_at(&w, "safe/a", "dirty change");
    f.grant("later");
    f.owner().refresh("edit").unwrap();
    assert!(
        !w.join("later").exists(),
        "project grants do not widen a stored task scope"
    );
    assert_eq!(
        fs::read_to_string(w.join("safe/a")).unwrap(),
        "dirty change"
    );
    Fixture::save(&w, "ready");
    f.owner().combine("edit").unwrap();
    assert_eq!(fs::read_to_string(f.root.join("later")).unwrap(), "keep");
}

#[test]
#[serial]
fn revoked_dirty_bytes_are_preserved_but_never_proposed() {
    let f = Fixture::new(&[("safe/a", "base"), ("revoked", "original")]);
    f.grant(".");
    let w = f.work("edit");
    Fixture::write_at(&w, "safe/a", "permitted");
    Fixture::write_at(&w, "revoked", "revoked local draft");
    f.owner()
        .share(
            Path::new("revoked"),
            "agent",
            PrincipalKind::Agent,
            RuleEffect::Deny,
            true,
            true,
        )
        .unwrap();
    let restricted = Context::discover(&w).unwrap();
    assert!(
        !restricted
            .status()
            .unwrap()
            .iter()
            .any(|c| c.path == "revoked")
    );
    assert!(
        !restricted
            .diff()
            .unwrap()
            .iter()
            .any(|c| c.path == "revoked")
    );
    f.owner().refresh("edit").unwrap();
    assert!(!w.join("revoked").exists());
    assert!(
        walkdir::WalkDir::new(f.store.join("objects"))
            .into_iter()
            .filter_map(Result::ok)
            .any(|e| e.file_type().is_file()
                && fs::read(e.path()).unwrap() == b"revoked local draft")
    );
    f.owner().combine("edit").unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("revoked")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("safe/a")).unwrap(),
        "permitted"
    );
}

#[test]
#[serial]
fn exclusions_leave_outputs_alone_and_block_obstructing_files() {
    let f = Fixture::new(&[("a", "base")]);
    f.owner().ignore(Path::new("target"), false).unwrap();
    f.write("target/build", "generated");
    assert!(f.owner().status().unwrap().is_empty());
    f.grant(".");
    let w = f.work("edit");
    Fixture::write_at(&w, "a", "agent");
    Fixture::save(&w, "edit");
    f.owner().combine("edit").unwrap();
    f.owner().undo().unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("target/build")).unwrap(),
        "generated"
    );
    f.owner().ignore(Path::new("target"), true).unwrap();
    assert!(
        f.owner()
            .status()
            .unwrap()
            .iter()
            .any(|c| c.path == "target/build")
    );
}

#[test]
#[serial]
fn supplied_resolution_and_close_keep_history_inspectable() {
    let f = Fixture::new(&[("a", "base")]);
    f.grant(".");
    let a = f.work("first");
    let b = f.work("second");
    Fixture::write_at(&a, "a", "left");
    Fixture::write_at(&b, "a", "right");
    Fixture::save(&a, "left");
    Fixture::save(&b, "right");
    f.owner().combine("first").unwrap();
    assert!(matches!(
        f.owner().combine("second").unwrap(),
        CombineResult::Conflicts { .. }
    ));
    let file = f.temp.path().join("resolution");
    fs::write(&file, b"both explicitly combined").unwrap();
    f.owner()
        .resolve_file("second", Path::new("a"), &file)
        .unwrap();
    f.owner().combine("second").unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "both explicitly combined"
    );
    let third = f.work("third");
    f.owner().close("third").unwrap();
    assert!(third.exists());
    assert!(matches!(
        Context::discover(&third),
        Err(Error::SessionRevoked)
    ));
    assert_eq!(f.owner().works().unwrap().len(), 3);
}

#[test]
#[serial]
fn saved_request_replays_without_capturing_later_edits() {
    let f = Fixture::new(&[("a", "base")]);
    f.write("a", "first");
    let id = uuid::Uuid::new_v4();
    let args = serde_json::json!({"description":"save first"});
    let mut owner = f.owner();
    assert!(owner.request("save", id, &args).unwrap().is_none());
    owner.save("save first").unwrap();
    let original = owner.request_result().unwrap().unwrap();
    let count = f.owner().history().unwrap().len();
    f.write("a", "later unsaved");
    let owner = f.owner();
    let replay = owner.request("save", id, &args).unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(original).unwrap(),
        serde_json::to_value(replay).unwrap()
    );
    assert_eq!(f.owner().history().unwrap().len(), count);
    assert_eq!(
        fs::read_to_string(f.root.join("a")).unwrap(),
        "later unsaved"
    );
    assert!(!f.owner().status().unwrap().is_empty());
    assert!(matches!(
        f.owner()
            .request("save", id, &serde_json::json!({"description":"different"})),
        Err(Error::RequestMismatch)
    ));
}

#[test]
#[serial]
fn output_publication_recovers_after_rename_without_overwriting() {
    let f = Fixture::new(&[("a", "base")]);
    let out = f.temp.path().join("artifact");
    let c = f.owner();
    let id = uuid::Uuid::new_v4();
    c.request("artifact", id, &serde_json::json!({"to":out}))
        .unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "output_published");
    }
    assert!(c.publish("artifact", None, &out).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    ntv_core::resume(&f.root).unwrap();
    let c = f.owner();
    let reply = c
        .request("artifact", id, &serde_json::json!({"to":out}))
        .unwrap()
        .unwrap();
    assert_eq!(reply.outcome, "completed");
    assert_eq!(fs::read_to_string(out.join("a")).unwrap(), "base");
}

#[test]
#[serial_test::serial]
fn refresh_is_an_undo_boundary_and_cannot_delete_hidden_owner_files() {
    let f = Fixture::new(&[("edit.txt", "base")]);
    f.grant("edit.txt");
    use ntv_core::authorization::Capability::{Inspect, Save, Undo};
    let work = common::work_with_operations(
        &f.owner(),
        "boundary",
        "agent",
        "boundary",
        &[Inspect, Save, Undo],
    )
    .path;
    Fixture::write_at(&work, "edit.txt", "work");
    Fixture::save(&work, "edit");
    f.write("hidden.txt", "owner-only");
    Fixture::save(&f.root, "owner addition");
    f.owner().refresh("boundary").unwrap();
    assert!(ntv_core::Context::discover(&work).unwrap().undo().is_err());
    Fixture::write_at(&work, "edit.txt", "later");
    Fixture::save(&work, "later");
    ntv_core::Context::discover(&work).unwrap().undo().unwrap();
    f.owner().combine("boundary").unwrap();
    assert_eq!(
        std::fs::read_to_string(f.root.join("hidden.txt")).unwrap(),
        "owner-only"
    );
    assert_eq!(
        std::fs::read_to_string(f.root.join("edit.txt")).unwrap(),
        "work"
    );
}

#[test]
#[serial_test::serial]
fn verification_rejects_broken_work_references() {
    let f = Fixture::new(&[("edit.txt", "base")]);
    f.grant("edit.txt");
    f.work("broken");
    let path = f.store.join("sessions/broken.json");
    let mut session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    session["current_snapshot"] = serde_json::json!(uuid::Uuid::new_v4());
    std::fs::write(path, serde_json::to_vec(&session).unwrap()).unwrap();
    assert!(f.owner().verify().is_err());
}

#[test]
#[serial_test::serial]
fn receipt_cannot_report_completion_before_state_publication() {
    let f = Fixture::new(&[("edit", "base")]);
    let observer = f.owner();
    f.write("edit", "save");
    let writer = f.owner();
    let id = uuid::Uuid::new_v4();
    let args = serde_json::json!({"intent":"save"});
    writer.request("save", id, &args).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "metadata_updated");
    }
    assert!(
        f.owner()
            .request("save", uuid::Uuid::new_v4(), &args)
            .unwrap()
            .is_none()
    );
    let mut writer = writer;
    assert!(writer.save("save").is_err());
    assert!(matches!(
        observer.request("save", id, &args),
        Err(ntv_core::Error::RecoveryPending)
    ));
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    ntv_core::resume(&f.root).unwrap();
    assert!(f.owner().request("save", id, &args).unwrap().is_some());
}

#[test]
#[serial_test::serial]
fn verification_checks_unreferenced_immutable_content_too() {
    let f = Fixture::new(&[]);
    let digest = blake3::hash(b"orphan before journal").to_hex().to_string();
    let path = f
        .store
        .join("objects")
        .join(&digest[..2])
        .join(&digest[2..]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"corrupted orphan").unwrap();
    assert!(f.owner().verify().is_err());
}

#[test]
#[serial_test::serial]
fn verification_rejects_noncanonical_shards_instead_of_checking_another_file() {
    let f = Fixture::new(&[("file", "healthy")]);
    let digest = blake3::hash(b"healthy").to_hex().to_string();
    let path = f
        .store
        .join("objects")
        .join(&digest[..1])
        .join(&digest[1..]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"corrupt duplicate path").unwrap();
    assert!(f.owner().verify().is_err());
}
