mod common;
use common::Fixture;
use ntv_core::{Error, retention::ArchiveSelection};
use serial_test::serial;
use std::fs;

fn selection(f: &Fixture, name: &str) -> ArchiveSelection {
    ArchiveSelection {
        keep_from: "current".into(),
        paths: vec![],
        all: true,
        output: f.temp.path().join(name),
    }
}

#[test]
#[serial]
fn same_context_recovers_before_unarchive_and_never_overwrites_journal() {
    let f = Fixture::new(&[("file", "old")]);
    f.write("file", "new");
    Fixture::save(&f.root, "new");
    let owner = f.owner();
    let args = selection(&f, "pack");
    let plan = owner.archive_preview(args.clone()).unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared");
    }
    assert!(matches!(
        owner.archive(args.clone(), &plan.id),
        Err(Error::RecoveryPending)
    ));
    assert!(f.store.join("transaction.json").exists());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    // Reuse Context directly: the CLI's discovery must not be necessary.
    owner.unarchive(&args.output).unwrap();
    assert!(!f.store.join("transaction.json").exists());
    assert_eq!(fs::read_to_string(f.root.join("file")).unwrap(), "new");
    owner.verify().unwrap();
    assert_eq!(owner.archives().unwrap().archives.len(), 1);
}

#[test]
#[serial]
fn shared_bytes_remain_local_and_missing_live_content_is_corruption() {
    let f = Fixture::new(&[("selected", "shared bytes"), ("unselected", "shared bytes")]);
    f.write("selected", "changed");
    Fixture::save(&f.root, "cutoff");
    let owner = f.owner();
    let mut args = selection(&f, "pack");
    args.all = false;
    args.paths = vec!["selected".into()];
    let plan = owner.archive_preview(args.clone()).unwrap();
    assert!(plan.reclaim.is_empty());
    owner.archive(args, &plan.id).unwrap();
    let hash = blake3::hash(b"shared bytes").to_hex().to_string();
    let path = f
        .store
        .join(format!("objects/{}/{}", &hash[..2], &hash[2..]));
    assert!(path.exists());
    fs::remove_file(&path).unwrap();
    // Same digest listed in archive must not excuse the live unselected loss.
    assert!(owner.verify().is_err());
}

#[test]
#[serial]
fn archive_identity_does_not_change_after_new_work_and_partial_absence_is_not_restore() {
    let f = Fixture::new(&[("docs", "old docs")]);
    f.write("src", "introduced");
    Fixture::save(&f.root, "introduce");
    let mut owner = f.owner();
    f.write("src", "new");
    owner.save("cutoff").unwrap();
    let mut args = selection(&f, "pack");
    args.all = false;
    args.paths = vec!["src".into()];
    let plan = owner.archive_preview(args.clone()).unwrap();
    owner.archive(args.clone(), &plan.id).unwrap();
    assert!(matches!(
        owner.restore("1", &f.temp.path().join("old")),
        Err(Error::HistoryArchived)
    ));
    owner
        .restore_paths("1", &["docs".into()], &f.temp.path().join("docs-only"))
        .unwrap();
    owner.unarchive(&args.output).unwrap();
    owner.restore("1", &f.temp.path().join("full-old")).unwrap();
    assert!(!f.temp.path().join("full-old/src").exists());
}

#[test]
#[serial]
fn disjoint_archives_restore_independently() {
    let f = Fixture::new(&[("a", "a old"), ("b", "b old")]);
    f.write("a", "a new");
    f.write("b", "b new");
    Fixture::save(&f.root, "cutoff");
    let owner = f.owner();
    let mut a = selection(&f, "a.pack");
    a.all = false;
    a.paths = vec!["a".into()];
    let mut b = selection(&f, "b.pack");
    b.all = false;
    b.paths = vec!["b".into()];
    owner
        .archive(a.clone(), &owner.archive_preview(a.clone()).unwrap().id)
        .unwrap();
    owner
        .archive(b.clone(), &owner.archive_preview(b.clone()).unwrap().id)
        .unwrap();
    owner.unarchive(&a.output).unwrap();
    owner
        .restore_paths("1", &["a".into()], &f.temp.path().join("a.old"))
        .unwrap();
    assert!(matches!(
        owner.restore_paths("1", &["b".into()], &f.temp.path().join("b.old")),
        Err(Error::HistoryArchived)
    ));
    owner.unarchive(&b.output).unwrap();
    owner.verify().unwrap();
}
