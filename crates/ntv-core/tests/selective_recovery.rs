mod common;
use common::Fixture;
use ntv_core::{Error, selective_preview};
use serial_test::serial;
use std::{fs, os::unix::fs::PermissionsExt};
use uuid::Uuid;

fn preview(f: &Fixture, state: &str, paths: &[&str]) -> ntv_core::SelectivePreview {
    selective_preview(
        &f.root,
        state,
        &paths.iter().map(|p| (*p).into()).collect::<Vec<_>>(),
    )
    .unwrap()
    .0
}
fn apply(f: &Fixture, state: &str, paths: &[&str]) {
    let p = preview(f, state, paths);
    let mut c = f.owner();
    c.request(
        "restore",
        Uuid::new_v4(),
        &serde_json::json!({"plan":p.plan}),
    )
    .unwrap();
    c.restore_selected(state, &p.paths, &p.plan).unwrap();
}
fn bytes(f: &Fixture, path: &str) -> Vec<u8> {
    fs::read(f.root.join(path)).unwrap()
}

#[test]
#[serial]
fn selected_dirty_capture_undo_and_redo_leave_unrelated_work_unsaved() {
    let f = Fixture::new(&[("a", "old"), ("b", "baseline")]);
    f.write("a", "saved");
    Fixture::save(&f.root, "new");
    f.write("a", "experiment");
    f.write("b", "unrelated");
    let p = preview(&f, "1", &["a"]);
    assert_eq!(p.preserved_unsaved, ["a"]);
    assert_eq!(p.changes.len(), 1);
    apply(&f, "1", &["a"]);
    assert_eq!(bytes(&f, "a"), b"old");
    assert_eq!(bytes(&f, "b"), b"unrelated");
    assert_eq!(
        f.owner()
            .status()
            .unwrap()
            .iter()
            .map(|c| c.path.as_str())
            .collect::<Vec<_>>(),
        ["b"]
    );
    f.owner().undo().unwrap();
    assert_eq!(bytes(&f, "a"), b"experiment");
    assert_eq!(f.owner().status().unwrap()[0].path, "b");
    f.owner().redo().unwrap();
    assert_eq!(bytes(&f, "a"), b"old");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn folder_recovery_handles_add_remove_binary_empty_and_execute_modes() {
    let f = Fixture::new(&[
        ("dir/gone", "old"),
        ("dir/script", "script"),
        ("outside", "keep"),
    ]);
    fs::set_permissions(f.root.join("dir/script"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(f.root.join("dir/binary"), [0, 255, 3]).unwrap();
    f.write("dir/empty", "");
    let old = f.owner().save("old modes").unwrap().sequence.to_string();
    fs::remove_file(f.root.join("dir/gone")).unwrap();
    f.write("dir/extra", "new");
    f.write("dir/binary", "text");
    f.write("dir/empty", "content");
    fs::set_permissions(f.root.join("dir/script"), fs::Permissions::from_mode(0o600)).unwrap();
    Fixture::save(&f.root, "changes");
    let p = preview(&f, &old, &["dir"]);
    assert!(
        p.changes
            .iter()
            .any(|c| c.manual_reason.as_deref() == Some("binary_or_text_limit"))
    );
    apply(&f, &old, &["dir"]);
    assert_eq!(bytes(&f, "dir/gone"), b"old");
    assert!(!f.root.join("dir/extra").exists());
    assert_eq!(bytes(&f, "dir/binary"), [0, 255, 3]);
    assert!(bytes(&f, "dir/empty").is_empty());
    assert_eq!(
        fs::metadata(f.root.join("dir/script"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(f.root.join("dir/binary"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        // Format 5 restores the saved mode (written under umask 022).
        0o644
    );
    f.owner().undo().unwrap();
    assert_eq!(bytes(&f, "dir/extra"), b"new");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn stale_plan_does_not_capture_or_overwrite_new_edits() {
    let f = Fixture::new(&[("a", "old"), ("b", "old")]);
    f.write("a", "new");
    Fixture::save(&f.root, "new");
    let p = preview(&f, "1", &["a"]);
    f.write("b", "later");
    let mut c = f.owner();
    let before = c.history().unwrap().len();
    c.request(
        "restore",
        Uuid::new_v4(),
        &serde_json::json!({"plan":p.plan}),
    )
    .unwrap();
    assert!(matches!(
        c.restore_selected("1", &p.paths, &p.plan),
        Err(Error::StaleView)
    ));
    assert_eq!(bytes(&f, "a"), b"new");
    assert_eq!(c.history().unwrap().len(), before);
}

#[test]
#[serial]
fn refuses_worker_unsafe_paths_ignored_overlap_and_symlinks() {
    let f = Fixture::new(&[("a", "old"), ("excluded/leaf", "runtime")]);
    f.grant("a");
    let work = f.work("worker");
    for state in ["1", "999999"] {
        assert!(matches!(
            selective_preview(&work, state, &["a".into()]),
            Err(Error::OwnerOnly)
        ));
        assert!(matches!(
            ntv_core::Context::discover_selected(&work),
            Err(Error::OwnerOnly)
        ));
    }
    for path in ["../a", "/a", ".NTV", "a/.GiT", "a//b", "missing"] {
        assert!(selective_preview(&f.root, "1", &[path.into()]).is_err());
    }
    fs::remove_file(f.root.join("excluded/leaf")).unwrap();
    Fixture::save(&f.root, "remove before exclusion");
    f.owner()
        .ignore(std::path::Path::new("excluded/not-delivered"), false)
        .unwrap();
    assert!(matches!(
        selective_preview(&f.root, "1", &["excluded".into()]),
        Err(Error::IgnoredCollision)
    ));
    std::os::unix::fs::symlink("a", f.root.join("link")).unwrap();
    assert!(selective_preview(&f.root, "1", &["link".into()]).is_err());
    assert_eq!(bytes(&f, "a"), b"old");
}

#[test]
#[serial]
fn namespace_obstruction_fails_before_preservation_and_complete_folder_swap_succeeds() {
    let f = Fixture::new(&[("dir/a", "old")]);
    fs::remove_file(f.root.join("dir/a")).unwrap();
    fs::remove_dir(f.root.join("dir")).unwrap();
    f.write("dir", "file");
    Fixture::save(&f.root, "file");
    let before = f.owner().history().unwrap().len();
    assert!(selective_preview(&f.root, "1", &["dir/a".into()]).is_err());
    assert_eq!(f.owner().history().unwrap().len(), before);
    apply(&f, "1", &["dir"]);
    assert_eq!(bytes(&f, "dir/a"), b"old");
    f.owner().undo().unwrap();
    assert_eq!(bytes(&f, "dir"), b"file");
}

#[test]
#[serial]
fn partial_archive_target_does_not_pin_unselected_missing_content() {
    let f = Fixture::new(&[("a", "old a"), ("b", "old b")]);
    f.write("a", "new a");
    f.write("b", "new b");
    Fixture::save(&f.root, "new");
    let c = f.owner();
    let selection = ntv_core::retention::ArchiveSelection {
        keep_from: "current".into(),
        paths: vec!["b".into()],
        all: false,
        output: f.temp.path().join("archive"),
    };
    let plan = c.archive_preview(selection.clone()).unwrap();
    c.archive(selection, &plan.id).unwrap();
    assert!(matches!(
        selective_preview(&f.root, "1", &["b".into()]),
        Err(Error::HistoryArchived)
    ));
    f.write("a", "unsaved");
    apply(&f, "1", &["a"]);
    f.owner().verify().unwrap();
    f.owner().undo().unwrap();
    assert_eq!(bytes(&f, "a"), b"unsaved");
    f.owner().verify().unwrap();
}
