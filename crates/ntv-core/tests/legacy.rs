mod common;
use common::Fixture;
use ntv_core::Context;
use serial_test::serial;
use std::{fs, path::Path};

#[test]
#[serial]
fn genuine_v1_journal_recovers_and_upgrade_preserves_immutable_bytes() {
    let f = Fixture::new(&[]);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1-pending-store");
    let target = f.temp.path().join("legacy");
    let mut immutable = Vec::new();
    for entry in walkdir::WalkDir::new(&source) {
        let entry = entry.unwrap();
        let relative = entry.path().strip_prefix(&source).unwrap();
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&destination).unwrap();
        } else {
            let bytes = fs::read(entry.path()).unwrap();
            fs::write(&destination, &bytes).unwrap();
            if ["objects", "manifests", "snapshots", "operations"]
                .iter()
                .any(|name| relative.starts_with(name))
            {
                immutable.push((destination, bytes));
            }
        }
    }
    // Source versioning retains files, not empty fixture directories. Recreate
    // these structural v1 directories in the disposable copy, preserving bytes.
    for name in ["sessions", "conflicts", "recovery"] {
        fs::create_dir_all(target.join(name)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(target.join("lock"), "lock").unwrap();
    let mut owner = Context::owner_for_upgrade(&target).unwrap();
    assert!(matches!(
        owner.save("old store mutation"),
        Err(ntv_core::Error::UpgradeRequired)
    ));
    owner.upgrade().unwrap();
    assert_eq!(
        owner.read(Path::new("note.txt")).unwrap(),
        b"legacy saved before interruption\n"
    );
    for (path, bytes) in immutable {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    owner.verify().unwrap();
    owner
        .share(
            Path::new("note.txt"),
            "reader",
            ntv_core::PrincipalKind::Agent,
            ntv_core::RuleEffect::Allow,
            true,
            false,
        )
        .unwrap();
    let registry = f.temp.path().join("data/registry.json");
    let mut registration: serde_json::Value =
        serde_json::from_slice(&fs::read(&registry).unwrap()).unwrap();
    registration["projects"][owner.project.id.to_string()] = serde_json::json!(target);
    fs::write(registry, serde_json::to_vec(&registration).unwrap()).unwrap();
    let work = owner.work("read-only legacy", "reader", None).unwrap();
    Context::discover(&work.path)
        .unwrap()
        .save("no changes")
        .unwrap();
    Context::discover(&work.path)
        .unwrap()
        .save("still no changes")
        .unwrap();
    assert!(!target.join("transaction.json").exists());
    let project = target.join("project.json");
    let mut bad: serde_json::Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    bad["format"] = serde_json::json!(999);
    fs::write(project, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert!(Context::owner_for_upgrade(&target).is_err());
}
