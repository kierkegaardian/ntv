mod common;
use common::Fixture;
use ntv_core::authorization::{AuditIdentity, Capability, ScopeRule, TaskScope};
use ntv_core::{Context, Error, RuleEffect};
use serial_test::serial;
use std::{fs, path::Path};

fn parser_scope() -> TaskScope {
    TaskScope {
        format: 1,
        rules: vec![ScopeRule {
            path: "parser".into(),
            effect: RuleEffect::Allow,
            read: true,
            write: true,
        }],
        operations: [Capability::Inspect, Capability::Save].into(),
    }
}

#[test]
#[serial]
fn same_principal_assignments_do_not_share_discovery_or_history() {
    let f = Fixture::new(&[("parser/a", "base"), ("other", "hidden")]);
    f.grant(".");
    let a = f
        .owner()
        .work_scoped(
            "first",
            "agent",
            Some("first"),
            Some(parser_scope()),
            AuditIdentity {
                executor: Some("worker A".into()),
                provider: Some("test-provider".into()),
                model: Some("test-model".into()),
            },
        )
        .unwrap();
    let b = f.work("second");
    Fixture::write_at(&b, "parser/a", "sibling");
    Fixture::save(&b, "private sibling intent");
    let mut worker = Context::discover(&a.path).unwrap();
    assert_eq!(
        worker
            .works()
            .unwrap()
            .iter()
            .map(|w| w.name.as_str())
            .collect::<Vec<_>>(),
        vec!["first"]
    );
    assert!(matches!(worker.inspect("second"), Err(Error::Unavailable)));
    assert!(matches!(worker.inspect("absent"), Err(Error::Unavailable)));
    assert!(matches!(
        worker.read(Path::new("other")),
        Err(Error::Unavailable)
    ));
    assert!(
        worker
            .history()
            .unwrap()
            .iter()
            .all(|o| o.intent != "private sibling intent")
    );
    Fixture::write_at(&a.path, "parser/a", "allowed");
    worker.save("parser fix").unwrap();
    let ops = fs::read_dir(f.store.join("operations"))
        .unwrap()
        .map(|p| fs::read_to_string(p.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert!(
        ops.iter()
            .any(|o| o.contains("test-model") && o.contains("parser fix"))
    );
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn revocation_blocks_existing_context_new_discovery_and_old_receipt() {
    let f = Fixture::new(&[("parser/a", "base")]);
    f.grant(".");
    let w = f.work("parser");
    let mut worker = Context::discover(&w).unwrap();
    Fixture::write_at(&w, "parser/a", "saved");
    let id = uuid::Uuid::new_v4();
    let args = serde_json::json!({"intent":"save"});
    worker.request("save", id, &args).unwrap();
    worker.save("save").unwrap();
    let original = serde_json::to_value(worker.request_result().unwrap()).unwrap();
    Fixture::write_at(&w, "parser/a", "later unsaved");
    assert_eq!(
        serde_json::to_value(worker.request("save", id, &args).unwrap()).unwrap(),
        original
    );
    let session = f.owner().execution_sessions("parser").unwrap()[0].id;
    f.owner().revoke_execution(session).unwrap();
    assert!(matches!(Context::discover(&w), Err(Error::SessionRevoked)));
    assert!(matches!(
        worker.read(Path::new("parser/a")),
        Err(Error::SessionRevoked)
    ));
    assert!(matches!(
        worker.request("save", id, &args),
        Err(Error::SessionRevoked)
    ));
    assert!(matches!(
        worker.save("after revoke"),
        Err(Error::SessionRevoked)
    ));
    assert_eq!(fs::read(w.join("parser/a")).unwrap(), b"later unsaved");
    f.owner().combine("parser").unwrap();
    assert_eq!(fs::read(f.root.join("parser/a")).unwrap(), b"saved");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn worker_operations_default_deny_and_scope_changes_stale_mutation() {
    let f = Fixture::new(&[("parser/a", "base"), ("other", "base")]);
    f.grant(".");
    let w = f.work("parser");
    let mut worker = Context::discover(&w).unwrap();
    assert!(matches!(worker.undo(), Err(Error::OperationDenied)));
    assert!(matches!(
        worker.export_git(&f.temp.path().join("export")),
        Err(Error::OperationDenied)
    ));
    f.owner()
        .task_scope("parser", Some(parser_scope()))
        .unwrap();
    assert!(matches!(
        worker.read(Path::new("other")),
        Err(Error::Unavailable)
    ));
    assert!(matches!(worker.save("stale"), Err(Error::RefreshRequired)));
    f.owner().refresh("parser").unwrap();
    assert!(!w.join("other").exists());
    Fixture::save(&w, "refreshed");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn project_grants_do_not_widen_snapshot_task_scope() {
    let f = Fixture::new(&[("parser/a", "base"), ("later", "keep")]);
    f.grant("parser");
    let w = f.work("parser");
    f.grant("later");
    f.owner().refresh("parser").unwrap();
    assert!(!w.join("later").exists());
    Fixture::write_at(&w, "later", "must not save");
    assert!(matches!(
        Context::discover(&w).unwrap().save("unauthorized addition"),
        Err(Error::Unavailable)
    ));
    assert_eq!(f.owner().read(Path::new("later")).unwrap(), b"keep");
}

#[test]
#[serial]
fn refresh_never_materializes_into_a_revoked_directory() {
    let f = Fixture::new(&[("parser/a", "base"), ("other", "private")]);
    f.grant(".");
    let w = f
        .owner()
        .work_scoped(
            "narrow",
            "agent",
            Some("narrow"),
            Some(parser_scope()),
            Default::default(),
        )
        .unwrap()
        .path;
    let id = f.owner().execution_sessions("narrow").unwrap()[0].id;
    f.owner().revoke_execution(id).unwrap();
    let scope = TaskScope::from_policy(&f.owner().store.policy().unwrap(), "agent");
    f.owner().task_scope("narrow", Some(scope)).unwrap();
    assert!(matches!(
        f.owner().refresh("narrow"),
        Err(Error::SessionRevoked)
    ));
    assert!(!w.join("other").exists());
    assert_eq!(fs::read(w.join("parser/a")).unwrap(), b"base");
}

#[test]
#[serial]
fn pending_revocation_blocks_a_cached_close_after_recovery() {
    let f = Fixture::new(&[("parser/a", "base")]);
    f.grant(".");
    let w = common::work_with_operations(
        &f.owner(),
        "close",
        "agent",
        "close",
        &[Capability::Inspect, Capability::Save, Capability::Close],
    )
    .path;
    let worker = Context::discover(&w).unwrap();
    let owner = f.owner();
    let id = owner.execution_sessions("close").unwrap()[0].id;
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared");
    }
    assert!(owner.revoke_execution(id).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let before: serde_json::Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    assert!(matches!(worker.close("close"), Err(Error::SessionRevoked)));
    let after: serde_json::Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    assert_eq!(
        after["next_operation"].as_u64().unwrap(),
        before["next_operation"].as_u64().unwrap() + 1
    );
    assert_eq!(
        serde_json::to_value(f.owner().inspect("close").unwrap()).unwrap()["status"],
        "active"
    );
}
