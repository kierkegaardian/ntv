use crate::Error;
use crate::store::Store;
use crate::trees::relative;
use crate::trees_test_support::*;
use std::fs;

#[test]
fn unexpected_files_among_saved_folders_are_refused() {
    // Review round 3 (P2): every file below `trees/` is checked.
    for (format, name) in [
        (4, "orphan.bin"),
        (4, "x.json"),
        (5, "orphan.bin"),
        (5, "nested/node.json"),
        (5, "not-a-digest.json"),
    ] {
        let (_t, store) = store(format);
        let path = store.root.join("trees").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{}").unwrap();
        assert!(
            matches!(store.verify_tree_nodes(), Err(Error::Integrity(_))),
            "{format} {name}"
        );
    }
    let (_t, five) = store(5);
    five.install_manifest(&tree(2, 2, None)).unwrap();
    fs::write(five.root.join("trees/.ntv-tmp-left"), b"partial").unwrap();
    five.verify_tree_nodes().unwrap();
}

#[test]
fn format_4_records_never_carry_modes() {
    // Review round 3 (P2): embedded lists (retention plans, conflicts,
    // selective plans) are checked too, not only flat lists and journals.
    let (_t, four) = store(4);
    four.verify_no_modes_before_format_5().unwrap();
    let entry = serde_json::json!({"path": "a", "blob": "b".repeat(64), "size": 1, "mode": 420});
    fs::create_dir_all(four.root.join("conflicts")).unwrap();
    fs::write(
        four.root.join("conflicts/w.json"),
        serde_json::to_vec(&serde_json::json!({"conflicts": [{"base_entries": [entry]}]})).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        four.verify_no_modes_before_format_5(),
        Err(Error::Integrity(_))
    ));
    let (_t5, five) = store(5);
    five.verify_no_modes_before_format_5().unwrap();
}

#[test]
fn oversized_node_files_are_refused_before_reading() {
    // Review round 7 (P2): a huge file at a node name in a live store fails
    // the size check from its metadata, without reading it all.
    let (_t, store) = store(5);
    store.install_manifest(&tree(1, 1, None)).unwrap();
    let digest = "f".repeat(64);
    let path = store.root.join(relative(&digest));
    fs::File::create(&path)
        .unwrap()
        .set_len(8 * 1024 * 1024 * 1024)
        .unwrap();
    assert!(matches!(
        store.verify_tree_nodes(),
        Err(Error::Integrity(_))
    ));
    assert!(matches!(
        Store::new(store.root.clone()).tree_node(&digest),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn a_node_replaced_while_read_is_refused() {
    // Review round 8 (P1): the old descriptor read fine, but the name now
    // holds another file: the fence check refuses instead of approving it.
    let (_t, store) = store(5);
    let (digest, _) = store.install_manifest(&tree(2, 2, None)).unwrap();
    let reader = Store::new(store.root.clone());
    let root = reader.manifest_root(&digest).unwrap().unwrap();
    let path = store.root.join(relative(&root.tree));
    let swap = path.clone();
    super::AFTER_READ.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            let other = swap.with_extension("other");
            fs::write(&other, b"{}").unwrap();
            fs::rename(&other, &swap).unwrap();
        }))
    });
    let result = reader.verify_tree_files(&root);
    super::AFTER_READ.with(|h| *h.borrow_mut() = None);
    assert!(result.is_err(), "{result:?}");
    assert!(path.exists());
}

#[test]
fn oversized_or_linked_records_are_refused_without_reading_them() {
    // Review round 8 (P2): manifests, format 4 records and existing nodes.
    let (_t, five) = store(5);
    let digest = "e".repeat(64);
    fs::File::create(five.root.join(format!("manifests/{digest}.json")))
        .unwrap()
        .set_len(4 << 30)
        .unwrap();
    assert!(matches!(five.manifest(&digest), Err(Error::Integrity(_))));
    let manifest = tree(1, 1, None);
    let nodes = crate::trees::build(&manifest).unwrap();
    fs::create_dir_all(five.root.join("trees")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", five.root.join(relative(&nodes[0].0))).unwrap();
    assert!(
        Store::new(five.root.clone())
            .install_manifest(&manifest)
            .is_err()
    );
    let (_t4, four) = store(4);
    fs::create_dir_all(four.root.join("recovery")).unwrap();
    fs::File::create(four.root.join("recovery/huge.json"))
        .unwrap()
        .set_len(4 << 30)
        .unwrap();
    assert!(matches!(
        four.verify_no_modes_before_format_5(),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn existing_records_are_checked_without_following_or_reading_unbounded() {
    // Review round 9 (P2): a manifest, node or object name already taken by a
    // link, a pipe or a wrong-size file is refused (no follow, no hang).
    let (_t, store) = store(5);
    let manifest = tree(1, 1, None);
    let (digest, relative_path) = store.install_manifest(&manifest).unwrap();
    let path = store.root.join(&relative_path);
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("/dev/zero", &path).unwrap();
    assert!(crate::fsutil::install_verified(&path, &bytes, &digest).is_err());
    fs::remove_file(&path).unwrap();
    let fifo = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(crate::fsutil::install_verified(&path, &bytes, &digest).is_err());
    fs::remove_file(&path).unwrap();
    fs::File::create(&path).unwrap().set_len(4 << 30).unwrap();
    assert!(crate::fsutil::install_verified(&path, &bytes, &digest).is_err());
    fs::remove_file(&path).unwrap();
    crate::fsutil::install_verified(&path, &bytes, &digest).unwrap();
    // `trees` itself must be a folder.
    let (_t4, four) = crate::trees_test_support::store(4);
    fs::write(four.root.join("trees"), b"x").unwrap();
    assert!(matches!(four.verify_tree_nodes(), Err(Error::Integrity(_))));
}

#[test]
fn an_existing_record_replaced_while_checked_is_refused() {
    // Review round 10 (P2): `install_verified` fences its check of an
    // existing file; backup reads entries through the same bounded, fenced
    // reader as nodes (`a_node_replaced_while_read_is_refused`).
    let (_t, store) = store(5);
    let (digest, relative_path) = store.install_manifest(&tree(1, 1, None)).unwrap();
    let path = store.root.join(&relative_path);
    let bytes = fs::read(&path).unwrap();
    let swap = path.clone();
    let size = bytes.len();
    super::AFTER_READ.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            let other = swap.with_extension("other");
            fs::write(&other, vec![b'x'; size]).unwrap();
            fs::rename(&other, &swap).unwrap();
        }))
    });
    let result = crate::fsutil::install_verified(&path, &bytes, &digest);
    super::AFTER_READ.with(|h| *h.borrow_mut() = None);
    assert!(result.is_err());
}

#[test]
fn trees_in_a_format_4_store_are_refused_by_every_reader() {
    // Review round 18 (P2): the tree fast paths (`manifest_changes`, used by
    // navigation, and `manifest_root`, used by `tree_step_changes`) check the
    // store format like `manifest` does.
    let (_t, store) = store(5);
    let (a, _) = store.install_manifest(&tree(3, 2, None)).unwrap();
    let (b, _) = store.install_manifest(&tree(3, 2, Some((1, 1)))).unwrap();
    assert_eq!(store.manifest_changes(&a, &b).unwrap().len(), 1);
    let mut project = store.project().unwrap();
    project.format = 4;
    store.write_json("project.json", &project).unwrap();
    let four = Store::new(store.root.clone());
    for result in [
        four.manifest_root(&a).map(|_| ()),
        four.manifest_changes(&a, &b).map(|_| ()),
        four.manifest(&a).map(|_| ()),
    ] {
        assert!(matches!(result, Err(Error::Integrity(_))), "{result:?}");
    }
}

fn snapshot_with(store: &Store, manifest: &str) -> crate::model::Snapshot {
    let snapshot = crate::model::Snapshot {
        navigation: None,
        recovery_record: None,
        format: crate::model::FORMAT_VERSION,
        id: uuid::Uuid::new_v4(),
        sequence: 1,
        manifest: manifest.into(),
        parent: None,
        actor: "owner".into(),
        intent: "test".into(),
        created_at: Store::now(),
    };
    let path = format!("snapshots/{}.json", snapshot.id);
    store.write_json(&path, &snapshot).unwrap();
    snapshot
}

#[test]
fn shortcuts_and_malformed_roots_are_refused() {
    // Review round 19 (P2): equal-digest shortcuts in `manifest_changes` and
    // navigation `step_changes` still refuse a tree in a format 4 store, and a
    // root naming an invalid folder digest is never taken for a tree.
    let (_t, saved) = store(5);
    let (a, _) = saved.install_manifest(&tree(2, 2, None)).unwrap();
    let (before, after) = (snapshot_with(&saved, &a), snapshot_with(&saved, &a));
    let mut project = saved.project().unwrap();
    project.format = 4;
    saved.write_json("project.json", &project).unwrap();
    let four = Store::new(saved.root.clone());
    let changes = four.manifest_changes(&a, &a);
    assert!(matches!(changes, Err(Error::Integrity(_))), "{changes:?}");
    let mut nav = crate::navigation::Navigation::empty(after.id);
    nav.past.push(crate::navigation::Step {
        before: before.id,
        after: after.id,
        paths: None,
        work_after: None,
        unsaved: false,
    });
    let mut head = after.clone();
    let installed = four.install_navigation(&mut head, nav);
    assert!(
        matches!(installed, Err(Error::Integrity(_))),
        "{installed:?}"
    );
    assert!(
        !four.root.join("recovery").exists()
            || fs::read_dir(four.root.join("recovery"))
                .unwrap()
                .next()
                .is_none()
    );
    // Malformed roots (review round 20) are refused by every reader, through
    // the equal-digest shortcuts too, in both formats.
    for format in [5, 4] {
        let (_t2, other) = store(format);
        let bad = [
            format!(r#"{{"format":3,"tree":"{}","list":1}}"#, "A".repeat(64)),
            format!(r#"{{"format":3,"tree":"{}","list":7}}"#, "a".repeat(64)),
            format!(r#"{{"format":3,"tree":"{}","extra":1}}"#, "a".repeat(64)),
        ];
        for bytes in bad {
            let digest = blake3::hash(bytes.as_bytes()).to_hex().to_string();
            fs::write(other.root.join(format!("manifests/{digest}.json")), &bytes).unwrap();
            assert!(matches!(
                other.manifest_root(&digest),
                Err(Error::Integrity(_))
            ));
            assert!(other.manifest(&digest).is_err(), "{bytes}");
            assert!(other.manifest_changes(&digest, &digest).is_err(), "{bytes}");
            let (before, after) = (
                snapshot_with(&other, &digest),
                snapshot_with(&other, &digest),
            );
            let mut nav = crate::navigation::Navigation::empty(after.id);
            nav.past.push(crate::navigation::Step {
                before: before.id,
                after: after.id,
                paths: None,
                work_after: None,
                unsaved: false,
            });
            let mut head = after.clone();
            assert!(other.install_navigation(&mut head, nav).is_err(), "{bytes}");
            let recovery = other.root.join("recovery");
            assert!(!recovery.exists() || fs::read_dir(recovery).unwrap().next().is_none());
        }
    }
}
