#[path = "common/bundle.rs"]
mod bundle;
mod common;
#[path = "common/adoption_git.rs"]
mod git_fixture;
use common::Fixture;
use git_fixture::{commit, git, project};
use ntv_core::adoption_preview;
use serial_test::serial;
use std::fs;

#[test]
#[serial]
fn index_only_directory_is_new_against_an_unborn_saved_state() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    fs::write(p.join("new"), "index fixture").unwrap();
    git(&p, &["add", "new"], b"");
    fs::remove_file(p.join("new")).unwrap();
    fs::create_dir(p.join("new")).unwrap();
    fs::write(p.join("new/child"), "child fixture").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let g = adoption_preview(&f.root, &p, &[]).unwrap().0.git.unwrap();
    let row = g.files.iter().find(|v| v.path == "new").unwrap();
    assert!(!row.saved);
    assert_eq!(row.raw_working_state, "new");
    assert_eq!(row.ignore_status, "not_applicable");
    assert_eq!(row.index_stages, vec![0]);
    assert_eq!(g.counts["raw_modified"], 0);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn excluded_absent_paths_and_invalid_git_names_never_disclose_names() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    let hidden = format!("FAKE-EXCLUDED-{}", uuid::Uuid::new_v4());
    fs::create_dir(p.join("opaque")).unwrap();
    fs::write(p.join("opaque").join(&hidden), "fixture").unwrap();
    fs::write(p.join("absent"), "fixture").unwrap();
    commit(&p);
    fs::remove_file(p.join("opaque").join(&hidden)).unwrap();
    fs::remove_dir(p.join("opaque")).unwrap();
    fs::remove_file(p.join("absent")).unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let r = adoption_preview(&f.root, &p, &["opaque".into(), "absent".into()])
        .unwrap()
        .0;
    assert!(r.git.as_ref().unwrap().files.is_empty());
    assert!(!serde_json::to_string(&r).unwrap().contains(&hidden));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    fs::create_dir(p.join("opaque")).unwrap();
    fs::write(
        p.join("opaque").join(format!("{hidden}\\invalid")),
        "fixture",
    )
    .unwrap();
    commit(&p);
    let before = bundle::fingerprint(f.temp.path());
    let error = adoption_preview(&f.root, &p, &["opaque".into()])
        .err()
        .unwrap();
    assert!(!error.to_string().contains(&hidden));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn saved_file_replaced_by_directory_has_no_untracked_file_classification() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    fs::write(p.join("folder"), "saved").unwrap();
    fs::write(p.join(".gitignore"), "folder/\n").unwrap();
    commit(&p);
    git(&p, &["rm", "folder"], b"");
    fs::create_dir(p.join("folder")).unwrap();
    fs::write(p.join("folder/new"), "new").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let g = adoption_preview(&f.root, &p, &[]).unwrap().0.git.unwrap();
    let row = g.files.iter().find(|v| v.path == "folder").unwrap();
    assert_eq!(row.raw_working_state, "type_changed");
    assert_eq!(row.ignore_status, "not_applicable");
    assert_eq!(g.counts["untracked"], 0);
    assert_eq!(g.counts["ignored"], 1);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}
