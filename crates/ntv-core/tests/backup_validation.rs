#[path = "common/bundle.rs"]
mod bundle;
mod common;
use bundle::Bundle;
use common::Fixture;
use ntv_core::{check_backup, retention::ArchiveSelection};
use serial_test::serial;
use std::{fs, path::Path};

fn rejects(f: &Fixture, original: &Bundle, edit: impl FnOnce(&mut Bundle)) {
    let mut broken = original.clone();
    edit(&mut broken);
    let path = f.temp.path().join("bad-backup");
    for write in [Bundle::write, Bundle::write_json] {
        write(&broken, &path);
        let before = bundle::fingerprint(f.temp.path());
        assert!(check_backup(&f.root, &path).is_err());
        assert!(ntv_core::restore_backup(&path, &f.temp.path().join("must-not-exist")).is_err());
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
}

/// Unchanged, both files these tests put together are good ones.
fn accepts(f: &Fixture, original: &Bundle) {
    let path = f.temp.path().join("same-backup");
    for (n, write) in [Bundle::write, Bundle::write_json].iter().enumerate() {
        write(original, &path);
        let (report, guard) = check_backup(&f.root, &path).unwrap();
        assert_eq!(report.files, original.payload.files.len());
        drop(guard);
        let store = f.temp.path().join(format!("same-store-{n}"));
        ntv_core::restore_backup(&path, &store).unwrap();
        for file in &original.payload.files {
            assert!(store.join(&file.path).is_file(), "{}", file.path);
        }
    }
}

#[test]
#[serial]
fn complete_validation_rejects_rechecksummed_semantic_damage() {
    let f = Fixture::new(&[("file", "valid")]);
    f.grant("file");
    f.work("task");
    let path = f.temp.path().join("backup");
    f.owner().backup(&path).unwrap();
    let original = Bundle::load(&path);
    accepts(&f, &original);
    // NTV writes byte for byte what the tests put together.
    let again = f.temp.path().join("again");
    original.write(&again);
    assert_eq!(fs::read(&path).unwrap(), fs::read(&again).unwrap());
    rejects(&f, &original, |b| {
        b.payload.project_id = uuid::Uuid::new_v4()
    });
    for prefix in [
        "objects/",
        "snapshots/",
        "operations/",
        "manifests/",
        "views/",
    ] {
        rejects(&f, &original, |b| {
            let n = b
                .payload
                .files
                .iter()
                .position(|f| f.path.starts_with(prefix))
                .unwrap();
            b.payload.files.remove(n);
        });
    }
    rejects(&f, &original, |b| {
        b.edit("state.json", |v| v["next_operation"] = 500.into())
    });
    rejects(&f, &original, |b| {
        b.edit("project.json", |v| {
            v["id"] = uuid::Uuid::new_v4().to_string().into()
        })
    });
    rejects(&f, &original, |b| {
        b.payload
            .files
            .retain(|f| f.path != "policies/current.json")
    });
    rejects(&f, &original, |b| {
        b.edit("policies/current.json", |v| v["format"] = 99.into())
    });
    rejects(&f, &original, |b| {
        b.edit("policies/current.json", |v| {
            v["rules"][0]["path"] = "../escape".into()
        })
    });
    rejects(&f, &original, |b| {
        b.payload.files.retain(|f| !f.path.starts_with("views/"))
    });
    rejects(&f, &original, |b| {
        let file = b
            .payload
            .files
            .iter_mut()
            .find(|f| f.path.starts_with("objects/"))
            .unwrap();
        file.bytes_base64 = "Y29ycnVwdA==".into();
    });
    rejects(&f, &original, |b| {
        let name = b
            .payload
            .files
            .iter()
            .find(|f| f.path.starts_with("executions/"))
            .unwrap()
            .path
            .clone();
        b.edit(&name, |v| {
            v["assignment_id"] = uuid::Uuid::new_v4().to_string().into()
        });
    });
    rejects(&f, &original, |b| {
        let name = b
            .payload
            .files
            .iter()
            .find(|f| f.path.starts_with("snapshots/"))
            .unwrap()
            .path
            .clone();
        b.edit(&name, |v| v["manifest"] = "../../outside".into());
    });
    for name in [
        "../escape",
        "/absolute",
        "objects/../escape",
        "objects/./alias",
        "objects//alias",
        "objects/trailing/",
        "objects\\alias",
        "objects/.NTV/item",
        "objects/.Git/item",
        "objects/.NTV-TMP-test",
        "objects/\0bad",
        "STATE.JSON",
    ] {
        rejects(&f, &original, |b| {
            b.payload.files[0].path = name.into();
        });
    }
    rejects(&f, &original, |b| {
        b.payload.files.push(b.payload.files[0].clone())
    });
    rejects(&f, &original, |b| {
        let mut file = b.payload.files[0].clone();
        file.path = file.path.to_uppercase();
        b.payload.files.push(file);
    });
    rejects(&f, &original, |b| {
        let mut file = b.payload.files[0].clone();
        file.path += "/child";
        b.payload.files.push(file);
    });
}

#[test]
#[serial]
fn corrupt_truncated_wrong_project_and_oversize_bundles_fail() {
    let f = Fixture::new(&[("file", "valid")]);
    let good = f.temp.path().join("good");
    f.owner().backup(&good).unwrap();
    let bytes = fs::read(&good).unwrap();
    let bad = f.temp.path().join("bad");
    for data in [
        Vec::new(),
        b"not a backup".to_vec(),
        b"{\"not\": \"a backup\"}".to_vec(),
        bytes[..bytes.len() / 2].to_vec(),
        [&[0; 512], bytes.as_slice()].concat(),
        [bytes.clone(), b"garbage".to_vec()].concat(),
    ] {
        fs::write(&bad, data).unwrap();
        let before = bundle::fingerprint(f.temp.path());
        assert!(check_backup(&f.root, &bad).is_err());
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
    let mut wrong = Bundle::load(&good);
    wrong.checksum = "0".repeat(64);
    fs::write(&bad, serde_json::to_vec(&wrong).unwrap()).unwrap();
    assert!(check_backup(&f.root, &bad).is_err());
    // A genuine other project, not merely a checksum mismatch.
    let other = f.temp.path().join("other");
    fs::create_dir(&other).unwrap();
    ntv_core::start(&other, Some(&f.temp.path().join("other-store"))).unwrap();
    assert!(check_backup(&other, &good).is_err());
    // The JSON format is read whole, so it keeps its limits.
    let sparse = f.temp.path().join("huge");
    fs::write(&sparse, b"{").unwrap();
    let huge = fs::File::options().write(true).open(&sparse).unwrap();
    huge.set_len(1024 * 1024 * 1024 + 1).unwrap();
    assert!(matches!(
        check_backup(&f.root, &sparse),
        Err(ntv_core::Error::BackupEncodingTooLarge(1_073_741_825))
    ));
}

#[test]
#[serial]
fn archives_are_checked_from_bundle_only_and_missing_packs_block_restore() {
    let f = Fixture::new(&[("file", "old")]);
    f.write("file", "new");
    Fixture::save(&f.root, "boundary");
    let pack = f.temp.path().join("archive");
    let args = ArchiveSelection {
        keep_from: "current".into(),
        paths: vec![],
        all: true,
        output: pack.clone(),
    };
    let owner = f.owner();
    owner
        .archive(args.clone(), &owner.archive_preview(args).unwrap().id)
        .unwrap();
    let backup = f.temp.path().join("backup");
    owner.backup(&backup).unwrap();
    let original = Bundle::load(&backup);
    accepts(&f, &original);
    // Missing embedded data must fail even with the original external pack available.
    rejects(&f, &original, |b| {
        b.payload
            .files
            .retain(|f| !f.path.starts_with("retention/packs/"))
    });
    rejects(&f, &original, |b| {
        b.payload
            .files
            .iter_mut()
            .find(|f| f.path.starts_with("retention/packs/"))
            .unwrap()
            .bytes_base64 = "e30=".into();
    });
    fs::rename(&pack, f.temp.path().join("offline-archive")).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let (report, guard) = check_backup(&f.root, &backup).unwrap();
    assert_eq!(report.embedded_archives, 1);
    drop(guard);
    let (usage, guard) = ntv_core::usage(&f.root).unwrap();
    assert_eq!(usage.archive_references.archived_records, 1);
    assert_eq!(usage.archive_references.availability, "not_checked");
    assert_eq!(usage.local_by_category["archive_packs"].files, 0);
    drop(guard);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    assert!(
        f.owner()
            .backup(&f.temp.path().join("unavailable-backup"))
            .is_err()
    );
    ntv_core::restore_backup(&backup, &f.temp.path().join("restored")).unwrap();
    assert!(f.temp.path().join("restored/retention/packs").is_dir());
    assert!(!Path::new("/__ntv_bundle_memory__").exists());
}
