mod common;
use common::Fixture;
use ntv_core::{Context, Error};
use serial_test::serial;
use std::{fs, os::unix::ffi::OsStringExt, path::Path};
fn hashes(root: &Path) -> std::collections::BTreeMap<String, String> {
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|r| r.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            (
                e.path().display().to_string(),
                blake3::hash(&fs::read(e.path()).unwrap())
                    .to_hex()
                    .to_string(),
            )
        })
        .collect()
}
#[test]
#[serial]
fn inspections_preserve_exact_pending_state_until_owner_resume() {
    let f = Fixture::new(&[("a", "one")]);
    f.grant("a");
    let work = f.work("worker");
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    let mut c = Context::discover(&f.root).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "temp_written");
    }
    assert!(c.undo().is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let before = hashes(f.temp.path());
    for _ in 0..3 {
        assert!(matches!(
            Context::discover(&f.root),
            Err(Error::RecoveryPending)
        ));
    }
    assert!(matches!(c.status_report(), Err(Error::RecoveryPending)));
    assert!(matches!(c.verify(), Err(Error::RecoveryPending)));
    assert!(matches!(ntv_core::resume(&work), Err(Error::OwnerOnly)));
    assert_eq!(before, hashes(f.temp.path()));
    assert!(ntv_core::resume(&f.root).unwrap().resumed);
    assert_eq!(fs::read(f.root.join("a")).unwrap(), b"one");
    assert!(!ntv_core::resume(&f.root).unwrap().resumed);
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn unsupported_entries_report_bounded_escaped_paths_and_block_save() {
    let f = Fixture::new(&[("good", "old")]);
    f.write("good", "new");
    std::os::unix::fs::symlink("good", f.root.join("link\nname")).unwrap();
    f.write("vendor/.Git/file", "opaque");
    f.write("e\u{301}", "NFD");
    let invalid = std::ffi::OsString::from_vec(vec![b'n', 0xff]);
    fs::write(f.root.join(invalid), b"bad").unwrap();
    f.write(".NTV-TMP-orphan", "retain me");
    let pipe = std::ffi::CString::new(f.root.join("pipe").as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    let before = hashes(&f.store);
    let report = f.owner().status_report().unwrap();
    assert!(report.incomplete);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.diagnostics.len(), 6);
    assert!(report.diagnostics.iter().any(|d| d.path == "link\\nname"));
    assert!(report.diagnostics.iter().any(|d| d.path == "vendor/.Git"));
    assert!(report.diagnostics.iter().any(|d| d.path == "n\\xff"));
    assert!(f.owner().save("refuse").is_err());
    assert_eq!(before, hashes(&f.store));
    assert_eq!(
        fs::read(f.root.join(".NTV-TMP-orphan")).unwrap(),
        b"retain me"
    );
}
#[test]
#[serial]
fn closed_subtree_diagnostics_match_absence_and_never_read_secret_canary() {
    let f = Fixture::new(&[
        ("open/a", "ok"),
        ("closed/data", "fake-unique-secret-reliability-42"),
    ]);
    f.grant("open");
    let work = f.work("worker");
    let c = Context::discover(&work).unwrap();
    let absent = serde_json::to_value(c.status_report().unwrap()).unwrap();
    fs::create_dir(work.join("closed")).unwrap();
    std::os::unix::fs::symlink(f.root.join("closed/data"), work.join("closed/leak")).unwrap();
    Fixture::write_at(&work, "closed/.Git/data", "fake-canary-hidden-23");
    assert_eq!(
        absent,
        serde_json::to_value(c.status_report().unwrap()).unwrap()
    );
    assert!(matches!(
        Context::discover(&work).unwrap().save("closed addition"),
        Err(Error::Unavailable)
    ));
}
#[test]
#[serial]
fn stale_navigation_refuses_before_capture_and_one_context_can_keep_working() {
    let f = Fixture::new(&[("a", "one")]);
    let mut stale = f.owner();
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    f.write("a", "dirty");
    let before = hashes(&f.store);
    assert!(matches!(stale.undo(), Err(Error::StaleView)));
    assert_eq!(before, hashes(&f.store));
    f.write("a", "two");
    let mut c = f.owner();
    c.undo().unwrap();
    c.redo().unwrap();
    c.undo().unwrap();
    f.write("a", "three");
    c.save("three").unwrap();
    assert!(matches!(c.redo(), Err(Error::NoRedo)));
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn unchanged_save_receipt_recovers_once_without_a_new_navigation_step() {
    let f = Fixture::new(&[("a", "one")]);
    let before = f.owner().store.state().unwrap();
    let id = uuid::Uuid::new_v4();
    let args = serde_json::json!({"intent":"nothing changed"});
    let mut c = f.owner();
    c.request("save", id, &args).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "metadata_updated");
    }
    assert!(c.save("nothing changed").is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    ntv_core::resume(&f.root).unwrap();
    let c = f.owner();
    let receipt = c.request("save", id, &args).unwrap().unwrap();
    assert_eq!(receipt.data["unchanged"], true);
    assert_eq!(before.head, c.store.state().unwrap().head);
    assert!(matches!(f.owner().undo(), Err(Error::NoEarlierChange)));
    f.owner().verify().unwrap();
}
#[test]
#[serial]
fn oversized_orphan_navigation_refuses_reclamation_before_loading() {
    let f = Fixture::new(&[("a", "one")]);
    f.write("a", "two");
    Fixture::save(&f.root, "two");
    fs::create_dir_all(f.store.join("recovery")).unwrap();
    let file = fs::File::create(f.store.join(format!(
        "recovery/navigation-state-{}.json",
        uuid::Uuid::new_v4()
    )))
    .unwrap();
    file.set_len(9 * 1024 * 1024).unwrap();
    let before = hashes(&f.store);
    let selection = ntv_core::retention::ArchiveSelection {
        keep_from: "current".into(),
        all: true,
        paths: vec![],
        output: f.temp.path().join("pack"),
    };
    assert!(matches!(
        f.owner().archive_preview(selection),
        Err(Error::HistoryLimit)
    ));
    assert_eq!(before, hashes(&f.store));
}

#[test]
#[serial]
fn worker_navigation_refuses_denied_obstructions_before_publication() {
    use ntv_core::authorization::Capability;
    let f = Fixture::new(&[("open/a", "one"), ("closed/data", "fake-canary-nav-849")]);
    f.grant("open");
    let work = common::work_with_operations(
        &f.owner(),
        "edit",
        "agent",
        "worker",
        &[Capability::Inspect, Capability::Save, Capability::Undo],
    )
    .path;
    Fixture::write_at(&work, "open/a", "two");
    Fixture::save(&work, "two");
    let mut c = Context::discover(&work).unwrap();
    Fixture::write_at(&work, "closed/extra", "preserve denied extra");
    let before = hashes(f.temp.path());
    assert!(matches!(c.undo(), Err(Error::Unavailable)));
    assert_eq!(before, hashes(f.temp.path()));
    assert!(!f.store.join("transaction.json").exists());
    fs::rename(work.join("closed"), f.temp.path().join("preserved-extra")).unwrap();
    c.undo().unwrap();
    Fixture::write_at(&work, "closed/extra", "preserve denied redo extra");
    let before = hashes(f.temp.path());
    assert!(matches!(c.redo(), Err(Error::Unavailable)));
    assert_eq!(before, hashes(f.temp.path()));
    assert!(!f.store.join("transaction.json").exists());
}
