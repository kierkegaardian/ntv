use super::{adopt_capture::capture, adopt_scan::scan};
use crate::{Error, setup_paths::SafeDir};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

#[test]
fn bounded_capture_matches_approved_bytes_and_refuses_growth_or_substitution() {
    let temp = tempfile::tempdir().unwrap();
    let root = SafeDir::open(temp.path(), false).unwrap();
    let canary = format!("FAKE-ADOPTION-CAPTURE-{}", uuid::Uuid::new_v4());
    root.write_new("file", canary.as_bytes(), true).unwrap();
    let entries = scan(&root, &[]).unwrap();
    let captured = capture(&root, &entries).unwrap();
    assert_eq!(captured.manifest.entries.len(), 1);
    assert_eq!(captured.manifest.entries[0].executable, Some(true));
    assert_eq!(
        captured
            .blobs
            .iter()
            .next()
            .map(|(digest, b)| b.bytes(digest).unwrap())
            .unwrap(),
        canary.as_bytes()
    );
    let file = fs::OpenOptions::new()
        .write(true)
        .open(root.path.join("file"))
        .unwrap();
    file.set_len(128 * 1024 * 1024 + 1).unwrap();
    assert!(matches!(capture(&root, &entries), Err(Error::StaleView)));
    file.set_len(0).unwrap();
    fs::write(root.path.join("file"), canary.as_bytes()).unwrap();
    fs::set_permissions(root.path.join("file"), fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(capture(&root, &entries), Err(Error::StaleView)));
    fs::remove_file(root.path.join("file")).unwrap();
    symlink("/unavailable-capture-fixture", root.path.join("file")).unwrap();
    assert!(capture(&root, &entries).is_err());
}
