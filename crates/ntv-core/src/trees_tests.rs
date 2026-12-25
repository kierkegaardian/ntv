use super::*;
use crate::store::Store;
use std::fs;

use crate::trees_test_support::*;

#[test]
fn round_trip_is_exact_and_path_ordered() {
    let (_t, store) = store(5);
    let manifest = tree(3, 4, None);
    let (digest, relative) = store.install_manifest(&manifest).unwrap();
    assert_eq!(relative, format!("manifests/{digest}.json"));
    // A fresh process (no memo) reads the same entries back.
    let fresh = Store::new(store.root.clone());
    assert_eq!(fresh.manifest(&digest).unwrap(), manifest);
    // Same content, same identity.
    assert_eq!(store.install_manifest(&manifest).unwrap().0, digest);
}

#[test]
fn a_one_file_change_stores_only_its_folders() {
    let (_t, store) = store(5);
    let first = tree(100, 100, None);
    store.install_manifest(&first).unwrap();
    let full = node_bytes(&store);
    let nodes = fs::read_dir(store.root.join("trees")).unwrap().count();
    let second = tree(100, 100, Some((7, 3)));
    let (a, _) = store.install_manifest(&first).unwrap();
    let (b, _) = store.install_manifest(&second).unwrap();
    let added = node_bytes(&store) - full;
    // The root, d007 and d007/sub: three new nodes, a small fraction of all.
    assert_eq!(
        fs::read_dir(store.root.join("trees")).unwrap().count(),
        nodes + 3
    );
    assert!(added * 20 < full, "added {added} of {full}");
    let fresh = Store::new(store.root.clone());
    assert_eq!(
        fresh.manifest_changes(&a, &b).unwrap(),
        vec!["d007/sub/f003.txt".to_owned()]
    );
    assert_eq!(fresh.manifest(&b).unwrap(), second);
}

#[test]
fn comparisons_skip_unchanged_folders_and_see_modes() {
    let (_t, store) = store(5);
    let mut first = tree(20, 5, None);
    let (a, _) = store.install_manifest(&first).unwrap();
    let n = first.entries.iter().position(|e| e.path == "a/b").unwrap();
    first.entries[n] = file("a/b", "nested", Some(0o600));
    let (b, _) = store.install_manifest(&first).unwrap();
    let fresh = Store::new(store.root.clone());
    // "a/b" had no mode: a recorded one is not a change by itself.
    assert!(fresh.manifest_changes(&a, &b).unwrap().is_empty());
    let mut third = first.clone();
    let i = third
        .entries
        .iter()
        .position(|e| e.path == "a.txt")
        .unwrap();
    third.entries[i] = file("a.txt", "top", Some(0o700));
    let (c, _) = store.install_manifest(&third).unwrap();
    assert_eq!(
        fresh.manifest_changes(&b, &c).unwrap(),
        vec!["a.txt".to_owned()]
    );
    // Only the root differs, so no other folder is read.
    let reader = Store::new(store.root.clone());
    reader.manifest_changes(&b, &c).unwrap();
    assert_eq!(reader.trees.borrow().nodes.len(), 2);
    assert_eq!(
        reader
            .tree_entry(&reader.manifest_root(&c).unwrap().unwrap().tree, "a.txt")
            .unwrap(),
        Some(third.entries[i].clone())
    );
}

#[test]
fn damaged_or_malformed_folders_fail_closed() {
    let (_t, store) = store(5);
    let manifest = tree(2, 2, None);
    let (digest, _) = store.install_manifest(&manifest).unwrap();
    let root = store.manifest_root(&digest).unwrap().unwrap();
    let path = store.root.join(relative(&root.tree));
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"{}").unwrap();
    assert!(matches!(
        Store::new(store.root.clone()).manifest(&digest),
        Err(Error::Integrity(_))
    ));
    fs::write(&path, &original).unwrap();
    assert!(Store::new(store.root.clone()).manifest(&digest).is_ok());
    for bad in [
        r#"{"format":1,"entries":[{"name":"b","tree":"X"},{"name":"a","tree":"X"}]}"#,
        r#"{"format":1,"entries":[{"name":"..","blob":"B","size":1}]}"#,
        r#"{"format":1,"entries":[{"name":"x/y","blob":"B","size":1}]}"#,
        r#"{"format":1,"entries":[{"name":"x","blob":"B","size":1,"tree":"X"}]}"#,
        r#"{"format":1,"entries":[{"name":"x","blob":"B"}]}"#,
        r#"{"format":2,"entries":[]}"#,
        r#"{"format":1,"entries":[],"extra":1}"#,
        r#"{"format":1,"entries":[{"name":"A","blob":"B","size":1},{"name":"a","tree":"X"}]}"#,
        r#"{"format":1,"entries":[{"name":".git","tree":"X"}]}"#,
        r#"{"format":1,"entries":[{"name":"x","blob":"B","size":1,"executable":true,"mode":420}]}"#,
    ] {
        let text = bad.replace('X', &root.tree).replace('B', &"a".repeat(64));
        let d = blake3::hash(text.as_bytes()).to_hex().to_string();
        assert!(parse_node(&d, text.as_bytes()).is_err(), "{bad}");
    }
    // An empty folder below the root is refused.
    let empty = br#"{"format":1,"entries":[]}"#;
    let e = blake3::hash(empty).to_hex().to_string();
    fs::write(store.root.join(relative(&e)), empty).unwrap();
    let top = format!(r#"{{"format":1,"entries":[{{"name":"d","tree":"{e}"}}]}}"#);
    let t = blake3::hash(top.as_bytes()).to_hex().to_string();
    fs::write(store.root.join(relative(&t)), &top).unwrap();
    assert!(
        Store::new(store.root.clone())
            .expand_tree(&Root {
                format: 3,
                tree: t,
                list: 2
            })
            .is_err()
    );
    // A recorded mode must agree with the executable flag.
    let mut bad = tree(1, 1, None);
    let n = bad
        .entries
        .iter()
        .position(|e| e.mode == Some(0o644))
        .unwrap();
    bad.entries[n].executable = Some(true);
    assert!(store.install_manifest(&bad).is_err());
}

#[test]
fn format_4_stores_never_get_folders_or_modes() {
    let (_t, store) = store(4);
    let mut manifest = tree(2, 2, None);
    assert!(matches!(
        store.install_manifest(&manifest),
        Err(Error::Integrity(_))
    ));
    for entry in &mut manifest.entries {
        entry.mode = None;
    }
    let (digest, _) = store.install_manifest(&manifest).unwrap();
    assert!(!store.root.join("trees").exists());
    assert!(store.manifest_root(&digest).unwrap().is_none());
    assert_eq!(
        Store::new(store.root.clone()).manifest(&digest).unwrap(),
        manifest
    );
    // A root document planted in a format 4 store is refused.
    let (_t5, five) = self::store(5);
    let (root, _) = five.install_manifest(&tree(1, 1, None)).unwrap();
    let bytes = fs::read(five.root.join(format!("manifests/{root}.json"))).unwrap();
    fs::write(store.root.join(format!("manifests/{root}.json")), bytes).unwrap();
    assert!(Store::new(store.root.clone()).manifest(&root).is_err());
    let value = serde_json::json!({"entries":[{"path":"x","blob":"b","mode":420}]});
    assert!(crate::modes::refuse_json_in_format(4, &value).is_err());
    assert!(crate::modes::refuse_json_in_format(5, &value).is_ok());
    assert!(
        crate::modes::refuse_json_in_format(4, &serde_json::json!({"mode":"x","path":"p"})).is_ok()
    );
}

#[test]
fn flat_and_tree_manifests_compare_by_content() {
    let (_t, store) = store(5);
    let mut flat = tree(3, 3, None);
    for e in &mut flat.entries {
        e.mode = None;
    }
    let bytes = serde_json::to_vec(&flat).unwrap();
    let old = blake3::hash(&bytes).to_hex().to_string();
    fs::write(store.root.join(format!("manifests/{old}.json")), &bytes).unwrap();
    let (new, _) = store.install_manifest(&tree(3, 3, Some((1, 1)))).unwrap();
    assert_eq!(
        store.manifest_changes(&old, &new).unwrap(),
        vec!["d001/sub/f001.txt".to_owned()]
    );
}

#[test]
fn expansion_emits_path_order_without_sorting() {
    // The 0.7.0 status speed-up: `collect` visits siblings in an order that
    // yields full-path order, so the final sort is skipped.
    let (_t, store) = store(5);
    let names = [
        "a", "a.txt", "a-b", "a0", "a/b", "a/c/d", "a/c.e", "b/a", "C/x", "_", "z",
    ];
    let mut entries: Vec<_> = names
        .iter()
        .filter(|n| **n != "a")
        .map(|n| file(n, n, Some(0o644)))
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest = Manifest { format: 2, entries };
    let (digest, _) = store.install_manifest(&manifest).unwrap();
    let reader = Store::new(store.root.clone());
    let root = reader.manifest_root(&digest).unwrap().unwrap();
    let mut out = Vec::new();
    collect(
        &|d| reader.tree_node(d),
        &root.tree,
        "",
        0,
        &mut out,
        &mut Default::default(),
    )
    .unwrap();
    assert!(
        out.is_sorted_by(|a, b| a.path < b.path),
        "{:?}",
        out.iter().map(|e| &e.path).collect::<Vec<_>>()
    );
    assert_eq!(out, manifest.entries);
}
