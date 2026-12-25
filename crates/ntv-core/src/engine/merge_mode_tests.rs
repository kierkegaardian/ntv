use super::*;
#[test]
fn legacy_unknown_mode_is_false_but_true_changes_are_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::new(temp.path().join("store"));
    store.create_layout().unwrap();
    let make = |bytes: &[u8], executable: Option<bool>| {
        let blob = blake3::hash(bytes).to_hex().to_string();
        store.install_blob(&blob, bytes).unwrap();
        Manifest {
            format: 1,
            entries: vec![ManifestEntry {
                path: "script".into(),
                blob,
                size: bytes.len() as u64,
                executable,
                mode: None,
            }],
        }
    };
    let base = make(b"old", None);
    let project = make(b"owner change", Some(false));
    let work = make(b"old", Some(true));
    let (merged, conflicts) =
        merge_manifests(&store, &base, &project, &work, None, "owner", "worker").unwrap();
    assert!(conflicts.is_empty());
    assert_eq!(merged.entries[0].blob, project.entries[0].blob);
    assert_eq!(merged.entries[0].executable, Some(true));
    assert_eq!(base.entries[0].executable, None);
    let conflict = make(b"worker change", Some(true));
    assert_eq!(
        merge_manifests(&store, &base, &project, &conflict, None, "owner", "worker")
            .unwrap()
            .1
            .len(),
        1
    );
}

#[test]
fn supplied_resolution_content_records_no_mode() {
    // Review round 4 (P3): content supplied to resolve a conflict carries
    // only its executable flag; it restores as 0600/0700 until a later save.
    let temp = tempfile::tempdir().unwrap();
    let store = Store::new(temp.path().join("store"));
    store.create_layout().unwrap();
    let make = |bytes: &[u8], mode: u32| {
        let blob = blake3::hash(bytes).to_hex().to_string();
        store.install_blob(&blob, bytes).unwrap();
        Manifest {
            format: 2,
            entries: vec![ManifestEntry {
                path: "f".into(),
                blob,
                size: bytes.len() as u64,
                executable: Some(false),
                mode: Some(mode),
            }],
        }
    };
    let (base, project, work) = (
        make(b"base", 0o640),
        make(b"owner", 0o640),
        make(b"agent", 0o640),
    );
    let (_, conflicts) =
        merge_manifests(&store, &base, &project, &work, None, "owner", "worker").unwrap();
    let mut resolved = conflicts.clone();
    resolved[0].resolution = Some(ConflictResolution::Content {
        blob: project.entries[0].blob.clone(),
        size: project.entries[0].size,
        executable: false,
    });
    let (merged, left) = merge_manifests(
        &store,
        &base,
        &project,
        &work,
        Some(&resolved),
        "owner",
        "worker",
    )
    .unwrap();
    assert!(left.is_empty());
    assert_eq!(merged.entries[0].mode, None);
    assert_eq!(crate::modes::install_mode(&merged.entries[0]), 0o600);
}
