use super::locations::update_registry_limited;
use crate::setup_paths::SafeDir;
use std::fs;

#[test]
fn registry_limit_applies_before_read_and_before_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let root = SafeDir::open(temp.path(), false).unwrap();
    let id = uuid::Uuid::new_v4();
    let store = temp.path().join("store");
    assert!(update_registry_limited(&root, id, Some(&store), Some(1)).is_err());
    assert!(!temp.path().join("registry.json").exists());
    update_registry_limited(&root, id, Some(&store), Some(4096)).unwrap();
    let before = fs::read(temp.path().join("registry.json")).unwrap();
    assert!(
        update_registry_limited(
            &root,
            uuid::Uuid::new_v4(),
            Some(&store),
            Some(before.len() as u64)
        )
        .is_err()
    );
    assert_eq!(fs::read(temp.path().join("registry.json")).unwrap(), before);
    fs::OpenOptions::new()
        .write(true)
        .open(temp.path().join("registry.json"))
        .unwrap()
        .set_len(1024 * 1024 * 1024)
        .unwrap();
    assert!(update_registry_limited(&root, id, Some(&store), Some(4096)).is_err());
    assert_eq!(
        fs::metadata(temp.path().join("registry.json"))
            .unwrap()
            .len(),
        1024 * 1024 * 1024
    );
}
