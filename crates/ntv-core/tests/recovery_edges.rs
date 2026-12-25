#[path = "common/bundle.rs"]
mod bundle;
mod common;
use common::Fixture;
use ntv_core::{backup_coverage, rehearse_backup, retention::ArchiveSelection};
use serial_test::serial;
use std::{fs, os::unix::fs::PermissionsExt};
use uuid::Uuid;

#[test]
#[serial]
fn rehearsal_refuses_broadened_permissions_in_published_and_ready_attempts() {
    for ready in [true, false] {
        let f = Fixture::new(&[("file", "saved")]);
        let backup = f.temp.path().join("backup");
        f.owner().backup(&backup).unwrap();
        let out = f.temp.path().join("out");
        let id = Uuid::new_v4();
        if ready {
            unsafe {
                std::env::set_var("NTV_TEST_FAILPOINT", "rehearsal_ready");
            }
        }
        let first = rehearse_backup(&f.root, &backup, &out, id);
        if ready {
            assert!(first.is_err());
        } else {
            let (_, g) = first.unwrap();
            drop(g);
        }
        unsafe {
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
        let target = if ready {
            fs::read_dir(f.temp.path().join(format!(".ntv-rehearsal-{id}")))
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("attempt-")
                })
                .unwrap()
        } else {
            out.clone()
        };
        fs::set_permissions(target.join("store"), fs::Permissions::from_mode(0o755)).unwrap();
        let before = bundle::fingerprint(f.temp.path());
        assert!(rehearse_backup(&f.root, &backup, &out, id).is_err());
        assert_eq!(before, bundle::fingerprint(f.temp.path()));
    }
}

#[test]
#[serial]
fn archived_coverage_requires_unarchive_and_deleted_content_is_partial() {
    let f = Fixture::new(&[("selected", "old"), ("pin", "old")]);
    f.write("selected", "new");
    Fixture::save(&f.root, "cutoff");
    let c = f.owner();
    let args = ArchiveSelection {
        keep_from: "current".into(),
        paths: vec!["selected".into()],
        all: false,
        output: f.temp.path().join("archive"),
    };
    let plan = c.archive_preview(args.clone()).unwrap();
    c.archive(args.clone(), &plan.id).unwrap();
    let packed = f.temp.path().join("packed");
    c.backup(&packed).unwrap();
    let (r, g) = backup_coverage(&f.root, &packed, false).unwrap();
    assert_eq!(r.states[0].coverage, "covered");
    assert_eq!(r.states[0].archived_paths, ["selected"]);
    drop(g);
    let preview = c.archive_delete_preview(&args.output).unwrap();
    c.archive_delete(&args.output, preview["checksum"].as_str().unwrap())
        .unwrap();
    let deleted = f.temp.path().join("deleted");
    c.backup(&deleted).unwrap();
    let (r, g) = backup_coverage(&f.root, &deleted, false).unwrap();
    assert_eq!(r.states[0].coverage, "partial");
    assert_eq!(r.states[0].unavailable_paths, ["selected"]);
    assert!(r.current_saved_covered);
    drop(g);
    let (r, g) = rehearse_backup(
        &f.root,
        &packed,
        &f.temp.path().join("rehearsal"),
        Uuid::new_v4(),
    )
    .unwrap();
    assert_eq!(r.embedded_archives, 1);
    drop(g);
}

#[test]
#[serial]
fn divergent_backup_is_not_covered_by_matching_sequence_numbers() {
    let f = Fixture::new(&[("file", "base")]);
    let backup = f.temp.path().join("base-backup");
    f.owner().backup(&backup).unwrap();
    let original_data = f.temp.path().join("data");
    let other_data = f.temp.path().join("fork-data");
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &other_data);
    }
    let id = ntv_core::restore_backup(&backup, &f.temp.path().join("fork-store")).unwrap();
    let fork = f.temp.path().join("fork");
    ntv_core::recover_project(id, &fork).unwrap();
    Fixture::write_at(&fork, "file", "fork edit");
    Fixture::save(&fork, "fork saved");
    let fork_backup = f.temp.path().join("fork-backup");
    ntv_core::Context::discover(&fork)
        .unwrap()
        .backup(&fork_backup)
        .unwrap();
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &original_data);
    }
    f.write("file", "original edit");
    Fixture::save(&f.root, "original saved");
    let (r, g) = backup_coverage(&f.root, &fork_backup, false).unwrap();
    assert!(!r.current_saved_covered);
    assert_eq!(r.states.last().unwrap().coverage, "missing");
    assert_eq!(r.backup_only_states.len(), 1);
    drop(g);
}
