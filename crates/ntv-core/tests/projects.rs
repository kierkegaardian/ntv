#[path = "common/bundle.rs"]
mod bundle;
mod common;
use common::Fixture;
use ntv_core::{Error, projects};
use serde_json::{Value, json};
use serial_test::serial;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn report(from: &Path, roots: &[PathBuf]) -> Value {
    let (report, guard) = projects(from, roots).unwrap();
    guard.revalidate().unwrap();
    serde_json::to_value(report).unwrap()
}
fn edit(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    change(&mut value);
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
fn id(f: &Fixture) -> uuid::Uuid {
    f.owner().project.id
}

#[test]
#[serial]
fn deterministic_overview_never_reads_source_content_or_writes_state() {
    let f = Fixture::new(&[("source", "FAKE-projects-source-4a3ca1ea")]);
    f.write("source", "unsaved");
    std::os::unix::fs::symlink("/nonexistent", f.root.join("opaque-link")).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let first = report(&f.root, &[]);
    assert_eq!(first, report(&f.root, &[]));
    assert_eq!(first, report(f.temp.path(), &[]));
    assert_eq!(first["projects"][0]["saved"]["state"], 1);
    assert_eq!(first["projects"][0]["code"], "READY");
    assert_eq!(
        first["projects"][0]["owner_directories"][0]["code"],
        "READY"
    );
    assert!(!first.to_string().contains("FAKE-projects-source"));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn caller_admission_denies_workers_invalid_bindings_and_inactive_owner_roots() {
    let f = Fixture::new(&[("source", "first")]);
    f.grant("source");
    let worker = f.work("restricted");
    for selections in [
        vec![],
        vec![f.temp.path().join("missing")],
        vec![f.temp.path().join("data")],
    ] {
        assert!(matches!(
            projects(&worker, &selections),
            Err(Error::Unavailable)
        ));
    }
    let recovered = f.temp.path().join("recovered");
    ntv_core::recover_project(id(&f), &recovered).unwrap();
    Fixture::write_at(&recovered, "source", "advanced");
    Fixture::save(&recovered, "advance recovered owner");
    // Locator and stored view still agree, but the inactive owner trails head.
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    let rows = report(&recovered, &[]);
    let dirs = rows["projects"][0]["owner_directories"].as_array().unwrap();
    assert_eq!(dirs.len(), 2);
    assert_eq!(dirs[0]["code"], "STALE_STATE");
    assert_eq!(dirs[1]["code"], "READY");
    edit(&recovered.join(".ntv"), |v| {
        v["view_id"] = json!(uuid::Uuid::new_v4())
    });
    assert!(matches!(projects(&recovered, &[]), Err(Error::Unavailable)));
}

#[test]
#[serial]
fn explicit_registries_deduplicate_selections_but_preserve_restored_instances() {
    let f = Fixture::new(&[("source", "first")]);
    let backup = f.temp.path().join("backup.ntvb");
    f.owner().backup(&backup).unwrap();
    let project = id(&f);
    let original = f.temp.path().join("data");
    let alternate = f.temp.path().join("alternate-data");
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &alternate);
    }
    ntv_core::restore_backup(&backup, &f.temp.path().join("restored-store")).unwrap();
    let recovered = f.temp.path().join("restored-owner");
    ntv_core::recover_project(project, &recovered).unwrap();
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &original);
    }
    let selected = [alternate.clone(), original.clone(), alternate.clone()];
    let before = bundle::fingerprint(f.temp.path());
    let overview = report(&f.root, &selected);
    assert_eq!(overview["projects"].as_array().unwrap().len(), 2);
    assert_eq!(overview["data_directories"].as_array().unwrap().len(), 2);
    assert_eq!(
        overview,
        report(&f.root, &[original.clone(), alternate.clone()])
    );
    assert_eq!(std::env::var_os("NTV_DATA_DIR").unwrap(), original);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    // Selecting the alternate root cannot authorize the caller with that root.
    assert!(matches!(
        projects(&recovered, &[alternate]),
        Err(Error::Unavailable)
    ));
}

#[test]
#[serial]
fn pending_corrupt_and_legacy_metadata_are_diagnostics_only_after_owner_proof() {
    let f = Fixture::new(&[("source", "first")]);
    let state = f.store.join("state.json");
    let saved_state = fs::read(&state).unwrap();
    fs::write(&state, "malformed").unwrap();
    assert_eq!(
        report(f.temp.path(), &[])["projects"][0]["code"],
        "METADATA_UNAVAILABLE"
    );
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    fs::write(&state, &saved_state).unwrap();
    let pending = f.store.join("transaction.json");
    fs::write(&pending, "FAKE-pending-projects-3641252a").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let r = report(f.temp.path(), &[]);
    assert_eq!(r["projects"][0]["code"], "RECOVERY_PENDING");
    assert!(r["projects"][0]["saved"].is_null());
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    fs::remove_file(pending).unwrap();
    for format in [1, 2, 3] {
        edit(&f.store.join("project.json"), |v| {
            v["format"] = json!(format)
        });
        assert_eq!(
            report(&f.root, &[])["projects"][0]["compatibility"],
            "UPGRADE_REQUIRED"
        );
    }
}

#[test]
#[serial]
fn owner_proof_failure_is_an_opaque_omission_not_authorized_by_another_project() {
    let f = Fixture::new(&[("source", "first")]);
    let other = f.temp.path().join("FAKE-HIDDEN-PROJECT-17dbfe0f");
    fs::create_dir(&other).unwrap();
    let other_store = f.temp.path().join("FAKE-HIDDEN-STORE-9807ae12");
    ntv_core::start(&other, Some(&other_store)).unwrap();
    let locator = fs::read(other.join(".ntv")).unwrap();
    let parsed: Value = serde_json::from_slice(&locator).unwrap();
    let view = other_store.join(format!(
        "views/{}.json",
        parsed["view_id"].as_str().unwrap()
    ));
    let bytes = fs::read(&view).unwrap();
    let mut baseline = None;
    for field in ["kind", "principal", "id", "project_id", "format", "root"] {
        fs::write(&view, &bytes).unwrap();
        edit(&view, |v| {
            v[field] = match field {
                "kind" => json!("work"),
                "format" => json!(9),
                "id" | "project_id" => json!(uuid::Uuid::new_v4()),
                "root" => json!(f.root),
                _ => json!("not-owner"),
            }
        });
        let before = bundle::fingerprint(f.temp.path());
        let r = report(&f.root, &[]);
        assert!(!r.to_string().contains("FAKE-HIDDEN"));
        if let Some(expected) = &baseline {
            assert_eq!(&r, expected);
        } else {
            baseline = Some(r);
        }
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
    fs::write(&view, &bytes).unwrap();
    fs::remove_file(other.join(".ntv")).unwrap();
    assert_eq!(report(&f.root, &[]), baseline.unwrap());
}

#[test]
#[serial]
fn retained_guard_refuses_changed_locator_registry_or_metadata_before_disclosure() {
    let f = Fixture::new(&[("source", "first")]);
    for path in [
        f.root.join(".ntv"),
        f.store.join("state.json"),
        f.temp.path().join("data/registry.json"),
    ] {
        let bytes = fs::read(&path).unwrap();
        let (_, guard) = projects(&f.root, &[]).unwrap();
        fs::write(&path, b"{}").unwrap();
        assert!(matches!(guard.revalidate(), Err(Error::Unavailable)));
        drop(guard);
        fs::write(path, bytes).unwrap();
    }
}
