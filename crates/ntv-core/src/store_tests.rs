use std::fs;

use base64::Engine;
use uuid::Uuid;

use super::*;
use crate::model::{Journal, JournalPayload, MutableUpdate, State};

fn initialized_store() -> (tempfile::TempDir, Store, State) {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::new(temp.path().join("store"));
    store.create_layout().unwrap();
    let state = State {
        format: FORMAT_VERSION,
        transaction_version: 1,
        head_version: 1,
        head: Uuid::new_v4(),
        next_operation: 2,
    };
    store.write_json("state.json", &state).unwrap();
    (temp, store, state)
}

#[test]
fn existing_mismatched_content_address_fails_closed() {
    let (_temp, store, _state) = initialized_store();
    let expected = b"expected bytes";
    let digest = blake3::hash(expected).to_hex().to_string();
    let path = store.object_path(&digest).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"torn bytes").unwrap();
    assert!(matches!(
        store.install_blob(&digest, expected),
        Err(Error::Integrity(_))
    ));
    assert_eq!(fs::read(path).unwrap(), b"torn bytes");
    assert_eq!(store.state().unwrap().transaction_version, 1);
}

#[test]
fn pre_journal_operation_is_preserved_and_does_not_block_retry() {
    let (_temp, store, state) = initialized_store();
    let orphan = Operation {
        combined: None,
        message: None,
        navigation: None,
        evidence: None,
        attribution: None,
        format: FORMAT_VERSION,
        sequence: state.next_operation,
        actor: "owner".into(),
        action: "save".into(),
        intent: "interrupted before journal".into(),
        time: Store::now(),
        affected_paths: Vec::new(),
        base_state: Some(state.head),
        resulting_state: Some(Uuid::new_v4()),
    };
    store.install_operation(&orphan).unwrap();
    let retry = Operation {
        combined: None,
        message: None,
        navigation: None,
        evidence: None,
        attribution: None,
        intent: "safe retry".into(),
        ..orphan
    };
    store.install_operation(&retry).unwrap();
    assert_eq!(
        fs::read_dir(store.root.join("recovery")).unwrap().count(),
        1
    );
    let committed: Operation = store
        .read_json(format!("operations/{:020}.json", state.next_operation))
        .unwrap();
    assert_eq!(committed.intent, "safe retry");
}

#[test]
fn malformed_journal_fails_closed_without_moving_committed_state() {
    let (_temp, store, state) = initialized_store();
    fs::write(store.root.join("transaction.json"), b"not complete json").unwrap();
    assert!(matches!(store.recover(), Err(Error::Integrity(_))));
    assert!(store.root.join("transaction.json").exists());
    assert_eq!(
        store.state().unwrap().transaction_version,
        state.transaction_version
    );
}

#[test]
fn complete_journal_applies_exactly_once_and_missing_required_file_blocks() {
    let (_temp, store, state) = initialized_store();
    fs::write(store.root.join("required"), b"ready").unwrap();
    let mut target = state.clone();
    target.transaction_version = 2;
    let payload = JournalPayload {
        publication: None,
        materialization: None,
        locator_updates: Vec::new(),
        format: FORMAT_VERSION,
        base_transaction_version: 1,
        resulting_state: target.clone(),
        required_files: vec!["required".into()],
        updates: vec![MutableUpdate {
            relative_path: "policies/replayed.json".into(),
            bytes_base64: base64::engine::general_purpose::STANDARD.encode(b"once"),
        }],
    };
    store.apply_transaction(payload.clone()).unwrap();
    assert_eq!(store.state().unwrap().transaction_version, 2);
    assert_eq!(
        fs::read(store.root.join("policies/replayed.json")).unwrap(),
        b"once"
    );

    let checksum = blake3::hash(&serde_json::to_vec(&payload).unwrap())
        .to_hex()
        .to_string();
    store
        .write_json("transaction.json", &Journal { checksum, payload })
        .unwrap();
    store.recover().unwrap();
    assert_eq!(store.state().unwrap().transaction_version, 2);
    assert!(!store.root.join("transaction.json").exists());

    let mut blocked = target;
    blocked.transaction_version = 3;
    let payload = JournalPayload {
        publication: None,
        materialization: None,
        locator_updates: Vec::new(),
        format: FORMAT_VERSION,
        base_transaction_version: 2,
        resulting_state: blocked,
        required_files: vec!["missing".into()],
        updates: Vec::new(),
    };
    let checksum = blake3::hash(&serde_json::to_vec(&payload).unwrap())
        .to_hex()
        .to_string();
    store
        .write_json("transaction.json", &Journal { checksum, payload })
        .unwrap();
    assert!(matches!(store.recover(), Err(Error::Integrity(_))));
    assert_eq!(store.state().unwrap().transaction_version, 2);
}
