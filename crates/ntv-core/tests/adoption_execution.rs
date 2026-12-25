#[path = "common/bundle.rs"]
mod bundle;
#[path = "common/adoption_execute.rs"]
mod candidate;
mod common;
use candidate::Candidate;
use common::Fixture;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

#[test]
#[serial]
fn execution_preserves_original_and_replay_never_captures_later_edits() {
    let f = Fixture::new(&[("owner", "saved")]);
    let c = Candidate::new(&f);
    let source = bundle::fingerprint(&c.root);
    let copy = bundle::fingerprint(&c.options.preserved_copy);
    let result = c.execute(&f.root).unwrap();
    let after = bundle::fingerprint(&c.root);
    for (path, value) in source {
        if !path.is_empty() {
            assert_eq!(after[&path], value);
        }
    }
    assert_eq!(copy, bundle::fingerprint(&c.options.preserved_copy));
    let before = bundle::fingerprint(f.temp.path());
    assert_eq!(result, c.execute(&c.root).unwrap());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    fs::write(c.root.join("file"), b"later saved\n").unwrap();
    Fixture::save(&c.root, "later real change");
    fs::write(c.root.join("file"), b"later unsaved\n").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert_eq!(result, c.execute(&c.root).unwrap());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    Context::discover(&c.root).unwrap().verify().unwrap();
}

#[test]
#[serial]
fn caller_and_destination_boundaries_are_default_deny_before_writes() {
    let f = Fixture::new(&[("file", "saved")]);
    let mut c = Candidate::new(&f);
    f.grant("file");
    let work = f.work("worker");
    for target in [c.root.clone(), f.temp.path().join("missing")] {
        let before = bundle::fingerprint(f.temp.path());
        assert!(matches!(
            ntv_core::adoption_execute(&work, &target, &c.options),
            Err(Error::OwnerOnly)
        ));
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
    for protected in [&f.root, &work] {
        for relative in ["subdirectory", "missing/deep"] {
            for field in ["copy", "store", "data"] {
                let original_copy = c.options.preserved_copy.clone();
                let original_store = c.options.store.clone();
                let selected = protected.join(relative);
                match field {
                    "copy" => c.options.preserved_copy = selected,
                    "store" => c.options.store = selected,
                    _ => unsafe {
                        std::env::set_var("NTV_DATA_DIR", selected);
                    },
                }
                let before = bundle::fingerprint(f.temp.path());
                // Unbound caller isolates destination checks from caller registry lookup.
                let outcome = c.execute(f.temp.path());
                assert!(
                    matches!(outcome, Err(Error::OwnerOnly | Error::UnsafePath(_))),
                    "{field} {protected:?}/{relative}: {outcome:?}"
                );
                assert_eq!(before, bundle::fingerprint(f.temp.path()));
                c.options.preserved_copy = original_copy;
                c.options.store = original_store;
                unsafe {
                    std::env::set_var("NTV_DATA_DIR", f.temp.path().join("data"));
                }
            }
        }
    }
}

#[test]
#[serial]
fn preservation_privacy_paths_and_plan_mismatch_refuse_publication() {
    let f = Fixture::new(&[]);
    let mut c = Candidate::new(&f);
    fs::set_permissions(&c.options.preserved_copy, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(c.execute(&f.root).is_err());
    assert!(!c.root.join(".ntv").exists() && !c.options.store.exists());
    fs::set_permissions(&c.options.preserved_copy, fs::Permissions::from_mode(0o700)).unwrap();
    let original = c.options.plan.clone();
    c.options.plan = "0".repeat(64);
    assert!(matches!(c.execute(&f.root), Err(Error::StaleView)));
    c.options.plan = original;
    let alias = f.temp.path().join("copy-alias");
    symlink(&c.options.preserved_copy, &alias).unwrap();
    let copy = c.options.preserved_copy.clone();
    c.options.preserved_copy = alias;
    assert!(c.execute(&f.root).is_err());
    c.options.preserved_copy = copy.join("../preserved");
    assert!(matches!(c.execute(&f.root), Err(Error::UnsafePath(_))));
    assert!(!c.root.join(".ntv").exists() && !c.options.store.exists());
}

#[test]
#[serial]
fn frozen_metadata_and_receipt_paths_are_bound() {
    for altered in [
        "temporary",
        "project.json",
        "state.json",
        "view",
        "snapshot",
        "blob",
        "manifest",
    ] {
        let f = Fixture::new(&[]);
        let c = Candidate::new(&f);
        let (path, mut receipt) = c.pending(&f, "adopt_receipt_written");
        let temporary = std::path::PathBuf::from(receipt["temporary"].as_str().unwrap());
        if altered == "temporary" {
            receipt["temporary"] = serde_json::json!(f.temp.path().join("other"));
            fs::write(path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        } else {
            let relative = match altered {
                "view" => format!(
                    "views/{}.json",
                    receipt["locator"]["view_id"].as_str().unwrap()
                ),
                "snapshot" => format!(
                    "snapshots/{}.json",
                    receipt["adoption"]["snapshot_id"].as_str().unwrap()
                ),
                "manifest" => format!(
                    "manifests/{}.json",
                    receipt["adoption"]["manifest_digest"].as_str().unwrap()
                ),
                "blob" => {
                    let manifest = temporary.join(format!(
                        "manifests/{}.json",
                        receipt["adoption"]["manifest_digest"].as_str().unwrap()
                    ));
                    let mut value: serde_json::Value =
                        serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
                    // Format 5: follow folder nodes down to the first file.
                    while let Some(tree) = value
                        .get("tree")
                        .or_else(|| value["entries"][0].get("tree"))
                        .and_then(|t| t.as_str())
                        .map(str::to_owned)
                    {
                        value = serde_json::from_slice(
                            &fs::read(temporary.join(format!("trees/{tree}.json"))).unwrap(),
                        )
                        .unwrap();
                    }
                    let digest = value["entries"][0]["blob"].as_str().unwrap().to_owned();
                    format!("objects/{}/{}", &digest[..2], &digest[2..])
                }
                _ => altered.into(),
            };
            // Sparse oversized damage must fail before allocation or publication.
            fs::OpenOptions::new()
                .write(true)
                .open(temporary.join(relative))
                .unwrap()
                .set_len(1024 * 1024 * 1024)
                .unwrap();
        }
        assert!(c.execute(&f.root).is_err(), "{altered}");
        assert!(!c.root.join(".ntv").exists() && !c.options.store.exists());
    }
}

#[test]
#[serial]
fn interrupted_adoption_never_publishes_format_5_records_as_format_4() {
    // Review round 17: a pending adoption whose project says format 4 (its
    // starting-metadata receipt rewritten to match) must not be published
    // with a folder-tree manifest, or a flat one carrying modes.
    for flat in [false, true] {
        let f = Fixture::new(&[("a.txt", "a")]);
        let c = Candidate::new(&f);
        let (path, mut receipt) = c.pending(&f, "adopt_receipt_written");
        let temporary = std::path::PathBuf::from(receipt["temporary"].as_str().unwrap());
        if flat {
            let digest = receipt["adoption"]["manifest_digest"]
                .as_str()
                .unwrap()
                .to_owned();
            let manifest = temporary.join(format!("manifests/{digest}.json"));
            let mut root: serde_json::Value =
                serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
            let node: serde_json::Value = serde_json::from_slice(
                &fs::read(temporary.join(format!("trees/{}.json", root["tree"].as_str().unwrap())))
                    .unwrap(),
            )
            .unwrap();
            let mut entries = node["entries"].clone();
            entries[0]["path"] = entries[0]["name"].take();
            entries[0].as_object_mut().unwrap().remove("name");
            // Adoption records no modes; a crafted one must still be refused.
            entries[0]["mode"] = serde_json::json!(0o644);
            root = serde_json::json!({"format": 1, "entries": entries});
            let bytes = serde_json::to_vec(&root).unwrap();
            let new = blake3::hash(&bytes).to_hex().to_string();
            fs::write(temporary.join(format!("manifests/{new}.json")), &bytes).unwrap();
            receipt["adoption"]["manifest_digest"] = serde_json::json!(new);
            // Snapshot and head name the flat manifest too.
            for file in ["state.json".to_owned(), snapshot_path(&receipt)] {
                let text = fs::read_to_string(temporary.join(&file)).unwrap();
                fs::write(temporary.join(&file), text.replace(&digest, &new)).unwrap();
            }
        }
        let project = temporary.join("project.json");
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
        value["format"] = serde_json::json!(4);
        fs::write(&project, serde_json::to_vec(&value).unwrap()).unwrap();
        for file in [
            "project.json".to_owned(),
            "state.json".into(),
            snapshot_path(&receipt),
        ] {
            let bytes = fs::read(temporary.join(&file)).unwrap();
            receipt["adoption"]["initial_files"][file] =
                serde_json::json!([bytes.len(), blake3::hash(&bytes).to_hex().to_string()]);
        }
        // The receipt's own fingerprint (adopt_record::fingerprint), redone.
        let field = |k: &str| receipt.get(k).cloned().unwrap_or(serde_json::Value::Null);
        let print = serde_json::json!({
            "action":"ntv-adoption-v1", "root":field("root"), "store":field("store"),
            "temporary":field("temporary"),
            "exclusions":receipt.get("exclusions").cloned().unwrap_or(serde_json::json!([])),
            "root_identity":field("root_identity"),
            "store_parent_identity":field("store_parent_identity"),
            "data_identity":field("data_identity"), "store_identity":field("store_identity"),
            "locator":field("locator"), "proof":field("adoption")
        });
        receipt["fingerprint"] = serde_json::json!(
            blake3::hash(&serde_json::to_vec(&print).unwrap())
                .to_hex()
                .to_string()
        );
        fs::write(path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let error = c.execute(&f.root).unwrap_err();
        assert!(matches!(error, Error::Integrity(_)), "{flat}: {error:?}");
        assert!(!c.root.join(".ntv").exists() && !c.options.store.exists());
    }
}

fn snapshot_path(receipt: &serde_json::Value) -> String {
    format!(
        "snapshots/{}.json",
        receipt["adoption"]["snapshot_id"].as_str().unwrap()
    )
}
