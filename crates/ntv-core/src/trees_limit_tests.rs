use crate::Error;
use crate::model::Manifest;
use crate::store::Store;
use crate::trees::{Root, build, relative};
use crate::trees_limits::{MAX_DEPTH, MAX_FILES};
use std::fs;

use crate::trees_test_support::*;

#[test]
fn shared_folder_amplification_is_bounded() {
    // Review round 1 (P1): 40 nodes, each naming the next twice, describe
    // 2^40 paths. Reading, comparing and checking them must stop early.
    let (_t, store) = store(5);
    let blob = "a".repeat(64);
    let mut child = plant(
        &store,
        &format!(r#"{{"format":1,"entries":[{{"name":"f","blob":"{blob}","size":1}}]}}"#),
    );
    for _ in 0..40 {
        child = plant(
            &store,
            &format!(
                r#"{{"format":1,"entries":[{{"name":"a","tree":"{child}"}},{{"name":"b","tree":"{child}"}}]}}"#
            ),
        );
    }
    let root = Root {
        format: 3,
        tree: child.clone(),
        list: 2,
    };
    let reader = Store::new(store.root.clone());
    assert!(matches!(
        reader.expand_tree(&root),
        Err(Error::Integrity(_))
    ));
    let other = plant(
        &store,
        &format!(r#"{{"format":1,"entries":[{{"name":"a","tree":"{child}"}}]}}"#),
    );
    assert!(matches!(
        reader.tree_changes(&child, &other),
        Err(Error::Integrity(_))
    ));
    reader.verify_tree_files(&root).unwrap();
    // Saving more files than one list may hold is refused before writing.
    let too_many = Manifest {
        format: 2,
        entries: (0..MAX_FILES + 1)
            .map(|i| file(&format!("f{i:08}"), "x", Some(0o644)))
            .collect(),
    };
    assert!(build(&too_many).is_err());
}

#[test]
fn required_nodes_are_reread_from_disk() {
    // Review round 1 (P1): a node this process read earlier and that changed
    // on disk since must stop the transaction, not be trusted from memory.
    let (_t, store) = store(5);
    let first = tree(10, 10, None);
    let (a, _) = store.install_manifest(&first).unwrap();
    let reader = Store::new(store.root.clone());
    reader.manifest(&a).unwrap();
    let root = reader.manifest_root(&a).unwrap().unwrap();
    let top = reader.tree_node(&root.tree).unwrap();
    let kept = top.entries.iter().find_map(|e| e.tree.clone()).unwrap();
    fs::write(store.root.join(relative(&kept)), b"{}").unwrap();
    // The save re-checks the unchanged node and refuses before any journal.
    assert!(matches!(
        reader.install_manifest(&tree(10, 10, Some((9, 9)))),
        Err(Error::Integrity(_))
    ));
    // A journal's required-file check re-reads it too (replay never trusts memory).
    assert!(matches!(
        reader.verify_tree_files(&root),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn format_4_reads_refuse_planted_modes() {
    // Review round 1 (P2): a flat list carrying modes in a format 4 store.
    let (_t, store) = store(4);
    let manifest = tree(1, 1, None);
    let bytes = serde_json::to_vec(&manifest).unwrap();
    let digest = blake3::hash(&bytes).to_hex().to_string();
    fs::write(store.root.join(format!("manifests/{digest}.json")), &bytes).unwrap();
    assert!(matches!(store.manifest(&digest), Err(Error::Integrity(_))));
}

#[test]
fn writers_refuse_what_readers_would_refuse() {
    // Review round 2 (P1): deep folders repeated under many top-level names
    // are short as file paths but long as folder paths. The writer charges
    // exactly what reading charges, so it refuses before writing anything.
    let (_t, store) = store(5);
    // 4400 x 250 folder levels: about 1.1M folder paths, over 256 MiB of names.
    let deep = vec!["a"; 250].join("/");
    let wide = Manifest {
        format: 2,
        entries: (0..4400)
            .map(|i| file(&format!("t{i:04}/{deep}/f"), "x", Some(0o644)))
            .collect(),
    };
    assert!(matches!(
        store.install_manifest(&wide),
        Err(Error::Message(_))
    ));
    assert!(
        !store.root.join("trees").exists()
            || fs::read_dir(store.root.join("trees")).unwrap().count() == 0
    );
    // Depth: exactly the reader's limit is accepted and reads back; one more is refused.
    let at = format!("{}/f", vec!["d"; MAX_DEPTH].join("/"));
    let ok = Manifest {
        format: 2,
        entries: vec![file(&at, "x", Some(0o644))],
    };
    let (digest, _) = store.install_manifest(&ok).unwrap();
    assert_eq!(
        Store::new(store.root.clone()).manifest(&digest).unwrap(),
        ok
    );
    let over = format!("d/{at}");
    let too_deep = Manifest {
        format: 2,
        entries: vec![file(&over, "x", Some(0o644))],
    };
    assert!(matches!(
        store.install_manifest(&too_deep),
        Err(Error::Message(_))
    ));
}

#[test]
fn format_4_replay_refuses_planted_modes() {
    // Review round 2 (P3): a correctly checksummed format 4 journal carrying a
    // mode, in a materialization list or in a record update, is not replayed
    // and nothing in the store changes.
    use crate::model::{
        FORMAT_VERSION, Journal, JournalPayload, Locator, Materialization, MutableUpdate, State,
    };
    use base64::Engine;
    let (_t, store) = store(4);
    let state = State {
        format: FORMAT_VERSION,
        transaction_version: 1,
        head_version: 1,
        head: uuid::Uuid::new_v4(),
        next_operation: 2,
    };
    fs::write(
        store.root.join("state.json"),
        serde_json::to_vec_pretty(&state).unwrap(),
    )
    .unwrap();
    let mut next = state.clone();
    next.transaction_version = 2;
    let moded = Manifest {
        format: 2,
        entries: vec![file("a", "x", Some(0o644))],
    };
    let plan = Materialization {
        namespace_protocol: Some(1),
        id: uuid::Uuid::new_v4(),
        root: store.root.join("nowhere"),
        expected: moded.clone(),
        desired: moded.clone(),
        ignores: Vec::new(),
        locator: Locator {
            format: 1,
            project_id: uuid::Uuid::new_v4(),
            view_id: uuid::Uuid::new_v4(),
            view_version: 1,
            store_path: None,
        },
    };
    let update = MutableUpdate {
        relative_path: "conflicts/x.json".into(),
        bytes_base64: base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_vec(&serde_json::json!({"entries": moded.entries})).unwrap()),
    };
    for (materialization, updates) in [(Some(plan), Vec::new()), (None, vec![update])] {
        let payload = JournalPayload {
            publication: None,
            materialization,
            locator_updates: Vec::new(),
            format: FORMAT_VERSION,
            base_transaction_version: 1,
            resulting_state: next.clone(),
            required_files: Vec::new(),
            updates,
        };
        let checksum = blake3::hash(&serde_json::to_vec(&payload).unwrap())
            .to_hex()
            .to_string();
        let journal = serde_json::to_vec(&Journal { checksum, payload }).unwrap();
        fs::write(store.root.join("transaction.json"), &journal).unwrap();
        let before: Vec<_> = walk(&store.root);
        assert!(matches!(store.recover(), Err(Error::Integrity(_))));
        assert_eq!(walk(&store.root), before);
        assert_eq!(store.state().unwrap().transaction_version, 1);
    }
}

fn walk(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            out.push((
                entry.path().display().to_string(),
                fs::read(entry.path()).unwrap(),
            ));
        }
    }
    out
}

#[test]
fn folder_nodes_stay_within_backup_limits() {
    // Review round 6 (P1): one folder may not encode larger than
    // `MAX_NODE_BYTES` (native backup and adoption read every node whole).
    let (_t, store) = store(5);
    let name = "n".repeat(200);
    let wide = Manifest {
        format: 2,
        entries: (0..140_000)
            .map(|i| file(&format!("{name}{i:07}"), "x", Some(0o644)))
            .collect(),
    };
    assert!(matches!(
        store.install_manifest(&wide),
        Err(Error::Message(_))
    ));
    let big = vec![b' '; crate::trees_limits::MAX_NODE_BYTES + 1];
    let digest = blake3::hash(&big).to_hex().to_string();
    assert!(matches!(
        crate::trees::parse_node(&digest, &big),
        Err(Error::Integrity(_))
    ));
}
