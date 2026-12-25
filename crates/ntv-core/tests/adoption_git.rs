#[path = "common/bundle.rs"]
mod bundle;
mod common;
#[path = "common/adoption_git.rs"]
mod git_fixture;
use common::Fixture;
use git_fixture::{commit, git, project};
use ntv_core::{Error, adoption_preview};
use serial_test::serial;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

#[test]
#[serial]
fn inventories_independent_saved_index_raw_and_ignored_states_without_writes() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    for name in ["clean", "edit", "gone", "staged", "mode"] {
        fs::write(p.join(name), "original\n").unwrap();
    }
    fs::write(p.join(".gitignore"), "ignored.fixture\nruntime/\n").unwrap();
    commit(&p);
    fs::write(p.join("edit"), "local\n").unwrap();
    fs::remove_file(p.join("gone")).unwrap();
    fs::write(p.join("staged"), "staged\n").unwrap();
    git(&p, &["add", "staged"], b"");
    fs::write(p.join("staged"), "original\n").unwrap();
    fs::set_permissions(p.join("mode"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(p.join("new"), "untracked\n").unwrap();
    fs::write(p.join("intent"), "intent\n").unwrap();
    git(&p, &["add", "-N", "intent"], b"");
    let canary = format!("FAKE-GIT-INVENTORY-{}", uuid::Uuid::new_v4());
    fs::write(p.join("ignored.fixture"), &canary).unwrap();
    fs::create_dir(p.join("runtime")).unwrap();
    fs::write(p.join("runtime/local"), "opaque").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    let (r, guard) = adoption_preview(&f.root, &p, &["runtime".into()]).unwrap();
    drop(guard);
    assert_eq!(r.preview_version, 2);
    let g = r.git.as_ref().unwrap();
    assert!(g.has_saved_state);
    let file = |name: &str| g.files.iter().find(|v| v.path == name).unwrap();
    assert_eq!(file("clean").raw_working_state, "unchanged");
    assert_eq!(file("edit").raw_working_state, "modified");
    assert_eq!(file("mode").raw_working_state, "modified");
    assert_eq!(file("gone").raw_working_state, "missing");
    assert_eq!(file("staged").raw_working_state, "unchanged");
    assert!(file("staged").index_differs_from_saved);
    assert!(file("intent").intent_to_add);
    assert_eq!(file("new").ignore_status, "not_ignored");
    assert!(file("new").index_stages.is_empty());
    assert_eq!(file("ignored.fixture").ignore_status, "ignored");
    assert!(!g.files.iter().any(|e| e.path.starts_with("runtime")));
    let bytes = serde_json::to_vec(&r).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(&canary));
    assert_eq!(
        bytes,
        serde_json::to_vec(
            &adoption_preview(&f.root, &p, &["runtime".into()])
                .unwrap()
                .0
        )
        .unwrap()
    );
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    git(&p, &["add", "edit"], b"");
    assert_ne!(
        r.plan,
        adoption_preview(&f.root, &p, &["runtime".into()])
            .unwrap()
            .0
            .plan
    );
}

#[test]
#[serial]
fn unborn_sha256_unknown_rules_and_case_matching_are_explicit() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha256");
    fs::write(p.join(".gitignore"), "UPPER\n").unwrap();
    fs::write(p.join("upper"), "data").unwrap();
    git(&p, &["config", "core.ignoreCase", "true"], b"");
    let r = adoption_preview(&f.root, &p, &[]).unwrap().0;
    let g = r.git.unwrap();
    assert!(!g.has_saved_state);
    assert_eq!(
        g.files
            .iter()
            .find(|v| v.path == "upper")
            .unwrap()
            .ignore_status,
        "ignored"
    );
    let g = adoption_preview(&f.root, &p, &[".gitignore".into()])
        .unwrap()
        .0
        .git
        .unwrap();
    assert_eq!(
        g.files
            .iter()
            .find(|v| v.path == "upper")
            .unwrap()
            .ignore_status,
        "unknown"
    );
    git(&p, &["add", "-f", "upper", ".gitignore"], b"");
    git(&p, &["commit", "--quiet", "-m", "sha256 saved"], b"");
    let r = adoption_preview(&f.root, &p, &[]).unwrap().0;
    assert!(r.git.as_ref().unwrap().has_saved_state);
    assert!(
        r.git
            .unwrap()
            .files
            .iter()
            .all(|v| v.raw_working_state == "unchanged")
    );
}

#[test]
#[serial]
fn repository_callbacks_and_inherited_git_environment_never_execute() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    fs::write(p.join("source"), "LF\n").unwrap();
    commit(&p);
    fs::write(p.join("source"), "LF\r\n").unwrap();
    fs::write(p.join(".gitattributes"), "source filter=unsafe text\n").unwrap();
    let marker = f.temp.path().join("callback-ran");
    let callback = format!("touch {}", marker.display());
    for key in [
        "core.fsmonitor",
        "filter.unsafe.clean",
        "filter.unsafe.process",
        "core.sshCommand",
    ] {
        git(&p, &["config", key, &callback], b"");
    }
    git(
        &p,
        &["config", "include.path", "/unavailable/private-input"],
        b"",
    );
    let old = std::env::var_os("GIT_DIR");
    unsafe {
        std::env::set_var("GIT_DIR", f.store.clone());
    }
    let before = bundle::fingerprint(f.temp.path());
    let g = adoption_preview(&f.root, &p, &[]).unwrap().0.git.unwrap();
    unsafe {
        match old {
            Some(v) => std::env::set_var("GIT_DIR", v),
            None => std::env::remove_var("GIT_DIR"),
        }
    }
    assert_eq!(
        g.files
            .iter()
            .find(|v| v.path == "source")
            .unwrap()
            .raw_working_state,
        "modified"
    );
    assert!(!marker.exists());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn corrupt_and_external_git_data_fail_closed_without_source_changes() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    fs::write(p.join("file"), "data").unwrap();
    commit(&p);
    let id = String::from_utf8(git(&p, &["rev-parse", "HEAD:file"], b""))
        .unwrap()
        .trim()
        .to_owned();
    let object = p.join(".git/objects").join(&id[..2]).join(&id[2..]);
    let original = fs::read(&object).unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&object, b"corrupt").unwrap();
    let before = bundle::fingerprint(f.temp.path());
    assert!(adoption_preview(&f.root, &p, &[]).is_err());
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    fs::write(&object, original).unwrap();
    let alternate = p.join(".git/objects/info/alternates");
    fs::write(&alternate, "/unavailable/private-objects\n").unwrap();
    assert!(adoption_preview(&f.root, &p, &[]).is_err());
    fs::remove_file(alternate).unwrap();
    symlink(
        f.store.join("project.json"),
        p.join(".git/objects/info/linked"),
    )
    .unwrap();
    assert!(adoption_preview(&f.root, &p, &[]).is_err());
}

#[test]
#[serial]
fn conflicts_are_distinct_and_sparse_indexes_are_refused() {
    let f = Fixture::new(&[]);
    let p = project(&f, "sha1");
    fs::write(p.join("file"), "data").unwrap();
    commit(&p);
    let id = String::from_utf8(git(&p, &["rev-parse", "HEAD:file"], b""))
        .unwrap()
        .trim()
        .to_owned();
    let input = format!(
        "0 {}\tfile\n100644 {id} 1\tfile\n100644 {id} 2\tfile\n100644 {id} 3\tfile\n",
        "0".repeat(40)
    );
    git(&p, &["update-index", "--index-info"], input.as_bytes());
    let g = adoption_preview(&f.root, &p, &[]).unwrap().0.git.unwrap();
    assert_eq!(g.files[0].index_stages, vec![1, 2, 3]);
    assert!(g.files[0].index_differs_from_saved);
    git(&p, &["add", "file"], b"");
    git(&p, &["update-index", "--skip-worktree", "file"], b"");
    assert!(matches!(
        adoption_preview(&f.root, &p, &[]),
        Err(Error::Integrity(_))
    ));
}
