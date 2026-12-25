#[path = "common/bundle.rs"]
mod bundle;
#[path = "common/adoption_execute.rs"]
mod candidate;
mod common;
use candidate::Candidate;
use common::Fixture;
use ntv_core::Error;
use serial_test::serial;
use std::{fs, os::unix::fs::symlink};

#[test]
#[serial]
fn pending_locator_cannot_hide_corrupt_current_metadata() {
    for file in [
        "state.json",
        "policies/current.json",
        "project.json",
        "view",
        "head-version",
        "transaction-version",
    ] {
        let f = Fixture::new(&[]);
        let c = Candidate::new(&f);
        let (_, record) = c.pending(&f, "start_locator_updated");
        let path = c.options.store.join(if file == "view" {
            format!(
                "views/{}.json",
                record["locator"]["view_id"].as_str().unwrap()
            )
        } else if file.ends_with("-version") {
            "state.json".into()
        } else {
            file.into()
        });
        let original = fs::read(&path).unwrap();
        if file.ends_with("-version") {
            let mut value: serde_json::Value = serde_json::from_slice(&original).unwrap();
            if file == "head-version" {
                value["head_version"] = serde_json::json!(999);
            } else {
                value["transaction_version"] = serde_json::json!(0);
            }
            fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        } else {
            fs::write(&path, b"invalid metadata").unwrap();
        }
        let before = bundle::fingerprint(f.temp.path());
        assert!(c.execute(&f.root).is_err(), "{file}");
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
        fs::write(path, original).unwrap();
        c.execute(&f.root).unwrap();
    }
}

#[test]
#[serial]
fn aliases_are_refused_before_bound_target_disclosure() {
    let f = Fixture::new(&[]);
    let mut c = Candidate::new(&f);
    let plain = c.options.preserved_copy.clone();
    let mut errors = Vec::new();
    for (index, target) in [&f.root, &plain].into_iter().enumerate() {
        let alias = f.temp.path().join(format!("alias-{index}"));
        symlink(target, &alias).unwrap();
        c.options.preserved_copy = alias;
        let before = bundle::fingerprint(f.temp.path());
        errors.push(c.execute(&f.root).unwrap_err().to_string());
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
    assert_eq!(errors[0], errors[1]);
}

#[test]
#[serial]
fn locator_temporary_is_exact_and_bounded() {
    let f = Fixture::new(&[]);
    let c = Candidate::new(&f);
    let (_, record) = c.pending(&f, "adopt_locator_temporary_written");
    let path = c
        .root
        .join(record["adoption"]["locator_temporary"].as_str().unwrap());
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"different").unwrap();
    assert!(matches!(c.execute(&f.root), Err(Error::RecoveryPending)));
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(1024 * 1024 * 1024)
        .unwrap();
    assert!(matches!(c.execute(&f.root), Err(Error::Integrity(_))));
    fs::write(&path, original).unwrap();
    c.execute(&f.root).unwrap();
    assert!(!path.exists());
}
