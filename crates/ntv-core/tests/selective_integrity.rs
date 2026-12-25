mod common;
use common::Fixture;
use ntv_core::{Context, Error, selective_preview};
use serial_test::serial;
use std::{fs, path::PathBuf};
use uuid::Uuid;

fn setup() -> (Fixture, Vec<String>, String, Uuid) {
    let f = Fixture::new(&[("a", "old"), ("b", "base")]);
    f.write("a", "new");
    Fixture::save(&f.root, "new");
    let p = selective_preview(&f.root, "1", &["a".into()]).unwrap().0;
    (f, p.paths, p.plan, Uuid::new_v4())
}
fn request(f: &Fixture, id: Uuid) -> Context {
    let c = f.owner();
    c.request("restore", id, &serde_json::json!({"trial":"recovery"}))
        .unwrap();
    c
}
fn marker(f: &Fixture, prefix: &str) -> PathBuf {
    fs::read_dir(f.store.join("recovery"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
        .unwrap()
}

#[test]
#[serial]
fn missing_or_corrupt_result_record_refuses_undo_and_verification_without_touching_dirt() {
    for corrupt in [false, true] {
        let (f, paths, token, id) = setup();
        request(&f, id)
            .restore_selected("1", &paths, &token)
            .unwrap();
        f.write("b", "unrelated dirt");
        let record = marker(&f, "selected-result-");
        if corrupt {
            let mut value: serde_json::Value =
                serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
            value["paths"] = serde_json::json!(["a", "b"]);
            fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
        } else {
            fs::rename(&record, f.temp.path().join("retained-record")).unwrap();
        }
        assert!(f.owner().verify().is_err());
        assert!(matches!(f.owner().undo(), Err(Error::Integrity(_))));
        assert_eq!(fs::read(f.root.join("a")).unwrap(), b"old");
        assert_eq!(fs::read(f.root.join("b")).unwrap(), b"unrelated dirt");
    }
}

#[test]
#[serial]
fn missing_preparation_record_refuses_retry_and_verification() {
    let (f, paths, _, id) = setup();
    f.write("a", "dirty");
    let p = selective_preview(&f.root, "1", &paths).unwrap().0;
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "selected_safety_saved");
    }
    assert!(matches!(
        request(&f, id).restore_selected("1", &paths, &p.plan),
        Err(Error::RecoveryPending)
    ));
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    fs::rename(
        marker(&f, "selected-plan-"),
        f.temp.path().join("retained-record"),
    )
    .unwrap();
    assert!(f.owner().verify().is_err());
    assert!(matches!(
        request(&f, id).restore_selected("1", &paths, &p.plan),
        Err(Error::Integrity(_))
    ));
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"dirty");
}

#[test]
#[serial]
fn undo_records_history_even_when_working_files_already_match_inverse() {
    let (f, paths, token, id) = setup();
    request(&f, id)
        .restore_selected("1", &paths, &token)
        .unwrap();
    f.write("a", "new");
    f.write("b", "unrelated");
    let before = f.owner().history().unwrap().len();
    assert_eq!(f.owner().undo().unwrap().changed, 0);
    assert!(f.owner().history().unwrap().len() > before);
    assert_eq!(
        f.owner()
            .status()
            .unwrap()
            .iter()
            .map(|c| c.path.as_str())
            .collect::<Vec<_>>(),
        ["b"]
    );
    f.owner().verify().unwrap();
}
