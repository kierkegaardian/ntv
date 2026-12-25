use super::*;
use std::collections::BTreeMap;

/// Captures stay in custody past the first failed installation (in digest
/// order), as when installing one by one; earlier ones are released.
#[test]
fn a_failed_parallel_install_releases_only_the_sequential_prefix() {
    for failing in [0, 5, 9] {
        let dir = tempfile::tempdir().unwrap();
        let (root, spool) = (dir.path().join("project"), dir.path().join("spool"));
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&spool).unwrap();
        std::fs::set_permissions(&spool, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let mut blobs = BTreeMap::new();
        for i in 0..10 {
            let name = format!("f{i}");
            std::fs::write(root.join(&name), format!("content {i}")).unwrap();
            let before = std::fs::metadata(root.join(&name)).unwrap();
            let (blob, digest, ..) =
                CapturedBlob::capture_into(&spool, &root, Path::new(&name), before, &mut None)
                    .unwrap();
            blobs.insert(digest, blob);
        }
        let store = Store::new(dir.path().join("store"));
        store.create_layout().unwrap();
        // A directory where the object should go makes that one install fail.
        let digest = blobs.keys().nth(failing).unwrap();
        std::fs::create_dir_all(store.object_path(digest).unwrap()).unwrap();
        assert!(store.install_all(&blobs).is_err());
        drop(blobs);
        let kept = std::fs::read_dir(&spool).unwrap().count();
        assert_eq!(kept, 10 - failing, "failing at {failing}");
    }
}

/// Within one verification a content that many saves share is read once,
/// but never believed after it changed.
#[test]
fn one_verification_reads_shared_content_once_and_notices_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("store"));
    store.create_layout().unwrap();
    let digest = blake3::hash(b"shared").to_hex().to_string();
    store.install_blob(&digest, b"shared").unwrap();
    let path = store.object_path(&digest).unwrap();
    let known = |s: &Store| s.verified.borrow().as_ref().map(|v| v.len());
    assert_eq!(store.verified_blob_size(&digest).unwrap(), 6);
    assert_eq!(known(&store), None, "remembered only while verifying");
    *store.verified.borrow_mut() = Some(Default::default());
    assert_eq!(store.verified_blob_size(&digest).unwrap(), 6);
    assert_eq!(known(&store), Some(1));
    // Same length, other bytes: only its stamp tells.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, b"Shared").unwrap();
    assert!(store.verified_blob_size(&digest).is_err());
    std::fs::remove_file(&path).unwrap();
    assert!(store.verified_blob_size(&digest).is_err());
}
