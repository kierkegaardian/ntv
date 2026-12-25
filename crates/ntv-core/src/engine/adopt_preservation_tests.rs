use super::adopt_preservation::{compare, inspect};
use crate::setup_paths::SafeDir;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

fn fixture() -> (tempfile::TempDir, SafeDir, SafeDir) {
    let temp = tempfile::tempdir().unwrap();
    let source = SafeDir::open(&temp.path().join("source"), true).unwrap();
    let copy = SafeDir::open(&temp.path().join("copy"), true).unwrap();
    let canary = format!("FAKE-PRESERVATION-{}", uuid::Uuid::new_v4());
    for tree in [&source, &copy] {
        tree.write_new("file", canary.as_bytes(), false).unwrap();
        let runtime = tree.child("runtime", true).unwrap();
        runtime
            .write_new("ignored", b"must also be preserved", false)
            .unwrap();
        runtime.child("empty", true).unwrap();
        symlink(
            "/unavailable-fixture-target",
            runtime.anchored().join("link"),
        )
        .unwrap();
    }
    (temp, source, copy)
}

#[test]
fn preservation_includes_opaque_files_links_modes_and_empty_directories() {
    let (_temp, source, copy) = fixture();
    let report = compare(&source, &copy).unwrap();
    assert_eq!(report.files, 2);
    assert_eq!(report.symlinks, 1);
    assert_eq!(report.directories, 2);
    assert_eq!(report, compare(&source, &copy).unwrap());
    fs::write(copy.path.join("runtime/ignored"), b"different").unwrap();
    assert!(compare(&source, &copy).is_err());
    fs::write(copy.path.join("runtime/ignored"), b"must also be preserved").unwrap();
    fs::set_permissions(copy.path.join("file"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(compare(&source, &copy).is_err());
    fs::set_permissions(copy.path.join("file"), fs::Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(copy.path.join("runtime/link")).unwrap();
    symlink(
        "/different-unavailable-fixture-target",
        copy.path.join("runtime/link"),
    )
    .unwrap();
    assert!(compare(&source, &copy).is_err());
}

#[test]
fn preservation_rejects_shared_files_nested_bindings_and_oversized_input() {
    let (_temp, source, copy) = fixture();
    assert!(compare(&source, &source).is_err());
    let nested = source.child("nested", true).unwrap();
    assert!(compare(&source, &nested).is_err());
    source
        .child("runtime", false)
        .unwrap()
        .write_new(".ntv", b"fake binding", false)
        .unwrap();
    assert!(inspect(&source).is_err());
    fs::remove_file(source.path.join("runtime/.ntv")).unwrap();
    fs::hard_link(source.path.join("file"), copy.path.join("shared")).unwrap();
    assert!(inspect(&source).is_err());
    fs::remove_file(copy.path.join("shared")).unwrap();
    let huge = fs::File::create(source.path.join("huge")).unwrap();
    huge.set_len(8 * 1024 * 1024 * 1024 + 1).unwrap();
    assert!(inspect(&source).is_err());
}
