#[path = "common/bundle.rs"]
mod bundle;
mod common;
use common::Fixture;
use fs2::FileExt;
use ntv_core::{Error, projects};
use serde_json::Value;
use serial_test::serial;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

fn report(root: &Path) -> Value {
    serde_json::to_value(projects(root, &[]).unwrap().0).unwrap()
}
fn empty(root: &Path) {
    assert!(report(root)["projects"].as_array().unwrap().is_empty());
}

#[test]
#[serial]
fn malformed_paths_and_symlinks_never_alias_registries_or_owner_bindings() {
    let f = Fixture::new(&[("source", "fake-path-trial-0da2c2ab")]);
    for value in [
        "",
        "a/../data",
        "a//data",
        "a/./data",
        "data/",
        "a\\data",
        "//data",
    ] {
        assert!(projects(&f.root, &[value.into()]).is_err(), "{value}");
    }
    let data = f.temp.path().join("data");
    let alias = f.temp.path().join("data-alias");
    symlink(&data, &alias).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert!(projects(&f.root, &[alias]).unwrap().0.projects.is_empty());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    let locator = f.root.join(".ntv");
    let original = f.root.join("held-locator");
    fs::rename(&locator, &original).unwrap();
    symlink(&original, &locator).unwrap();
    empty(f.temp.path());
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
}

#[test]
#[serial]
fn busy_stores_and_missing_locks_are_opaque_and_never_recreated() {
    let f = Fixture::new(&[("source", "fake-lock-trial-879b2fd6")]);
    let lock = fs::OpenOptions::new()
        .read(true)
        .open(f.store.join("lock"))
        .unwrap();
    lock.lock_exclusive().unwrap();
    let before = bundle::fingerprint(f.temp.path());
    empty(f.temp.path());
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    FileExt::unlock(&lock).unwrap();
    fs::remove_file(f.store.join("lock")).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    empty(f.temp.path());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn sparse_oversized_metadata_is_bounded_and_valid_json_state_damage_is_not_ready() {
    let f = Fixture::new(&[("source", "fake-limits-trial-5c2519ab")]);
    let state = f.store.join("state.json");
    let bytes = fs::read(&state).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&state)
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    assert_eq!(
        report(f.temp.path())["projects"][0]["code"],
        "METADATA_UNAVAILABLE"
    );
    fs::write(&state, &bytes).unwrap();
    let mut v: Value = serde_json::from_slice(&bytes).unwrap();
    v["transaction_version"] = 0.into();
    fs::write(&state, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(
        report(f.temp.path())["projects"][0]["code"],
        "METADATA_UNAVAILABLE"
    );
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    fs::write(&state, bytes).unwrap();
    for path in [
        f.store.join("project.json"),
        f.temp.path().join("data/registry.json"),
    ] {
        let bytes = fs::read(&path).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(4 * 1024 * 1024 + 1)
            .unwrap();
        empty(f.temp.path());
        fs::write(path, bytes).unwrap();
    }
}

#[test]
#[serial]
fn special_and_shared_metadata_and_permissive_stores_are_not_owner_proof() {
    let f = Fixture::new(&[("source", "fake-permissions-trial-921ad684")]);
    fs::set_permissions(&f.store, fs::Permissions::from_mode(0o755)).unwrap();
    empty(f.temp.path());
    fs::set_permissions(&f.store, fs::Permissions::from_mode(0o700)).unwrap();
    let project = f.store.join("project.json");
    let saved = f.store.join("saved-project");
    fs::rename(&project, &saved).unwrap();
    fs::hard_link(&saved, &project).unwrap();
    empty(f.temp.path());
    fs::remove_file(&project).unwrap();
    symlink(&saved, &project).unwrap();
    empty(f.temp.path());
    fs::remove_file(&project).unwrap();
    let c = std::ffi::CString::new(project.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let before = bundle::fingerprint(f.temp.path());
    empty(f.temp.path());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn missing_registry_is_empty_without_setup_and_view_enumeration_has_a_bound() {
    let f = Fixture::new(&[("source", "fake-enumeration-trial-534fe59d")]);
    let unused = f.temp.path().join("absent-data");
    let before = bundle::fingerprint(f.temp.path());
    assert!(
        projects(f.temp.path(), &[unused])
            .unwrap()
            .0
            .projects
            .is_empty()
    );
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    for index in 0..128 {
        fs::write(f.store.join(format!("views/unrecognized-{index}")), b"").unwrap();
    }
    empty(f.temp.path());
}

#[test]
#[serial]
fn impossible_saved_sequences_cannot_report_ready_or_admit_a_caller() {
    let f = Fixture::new(&[("source", "fake-sequence-trial-b8c923fa")]);
    let state_path = f.store.join("state.json");
    let bytes = fs::read(&state_path).unwrap();
    let state: Value = serde_json::from_slice(&bytes).unwrap();
    for next in [0, 1] {
        let mut v = state.clone();
        v["next_operation"] = next.into();
        fs::write(&state_path, serde_json::to_vec(&v).unwrap()).unwrap();
        assert_eq!(
            report(f.temp.path())["projects"][0]["code"],
            "METADATA_UNAVAILABLE"
        );
        assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    }
    fs::write(&state_path, bytes).unwrap();
    let snapshot = f.store.join(format!(
        "snapshots/{}.json",
        state["head"].as_str().unwrap()
    ));
    let mut v: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    v["sequence"] = state["next_operation"].clone();
    fs::write(snapshot, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(
        report(f.temp.path())["projects"][0]["code"],
        "METADATA_UNAVAILABLE"
    );
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
}

#[test]
#[serial]
fn project_with_only_stale_verified_directories_does_not_report_ready() {
    let f = Fixture::new(&[("source", "fake-stale-trial-2e1d1369")]);
    let locator = f.root.join(".ntv");
    let mut v: Value = serde_json::from_slice(&fs::read(&locator).unwrap()).unwrap();
    v["view_version"] = 0.into();
    fs::write(locator, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(report(f.temp.path())["projects"][0]["code"], "STALE_STATE");
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
}

#[test]
#[serial]
fn malformed_head_manifest_reference_is_metadata_unavailable_without_content_reads() {
    let f = Fixture::new(&[("source", "fake-reference-trial-833b7104")]);
    let state: Value =
        serde_json::from_slice(&fs::read(f.store.join("state.json")).unwrap()).unwrap();
    let head = f.store.join(format!(
        "snapshots/{}.json",
        state["head"].as_str().unwrap()
    ));
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&head).unwrap()).unwrap();
    snapshot["manifest"] = "not-a-manifest-digest".into();
    fs::write(head, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert_eq!(
        report(f.temp.path())["projects"][0]["code"],
        "METADATA_UNAVAILABLE"
    );
    assert!(matches!(projects(&f.root, &[]), Err(Error::Unavailable)));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}
