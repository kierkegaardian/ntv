#[path = "common/bundle.rs"]
mod bundle;
mod common;
use common::Fixture;
use ntv_core::{Error, adoption_preview};
use serial_test::serial;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

fn target(f: &Fixture) -> std::path::PathBuf {
    let path = f.temp.path().join("candidate");
    fs::create_dir(&path).unwrap();
    path
}

#[test]
#[serial]
fn capture_is_explicit_deterministic_and_write_free() {
    let f = Fixture::new(&[("owner", "saved")]);
    let target = target(&f);
    let canary = format!("FAKE-ADOPTION-{}", uuid::Uuid::new_v4());
    fs::write(target.join("secret.fixture"), &canary).unwrap();
    fs::write(target.join(".gitignore"), "secret.fixture\n").unwrap();
    assert!(
        std::process::Command::new("/usr/bin/git")
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["init", "--quiet", "--template="])
            .arg(&target)
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir(target.join("runtime")).unwrap();
    symlink("/unavailable", target.join("runtime/link")).unwrap();
    let excludes = vec!["runtime".into()];
    let before = bundle::fingerprint(f.temp.path());
    let first =
        serde_json::to_vec(&adoption_preview(&f.root, &target, &excludes).unwrap().0).unwrap();
    assert_eq!(
        first,
        serde_json::to_vec(&adoption_preview(&f.root, &target, &excludes).unwrap().0).unwrap()
    );
    assert!(!String::from_utf8(first).unwrap().contains(&canary));
    let (r, guard) = adoption_preview(&f.root, &target, &excludes).unwrap();
    assert!(r.capture_ready);
    assert_eq!(r.capture_files, 2); // .gitignore is data, never exclusion policy.
    assert_eq!(r.capture_bytes, canary.len() as u64 + 15);
    assert!(
        r.entries
            .iter()
            .any(|e| e.path == "runtime" && e.disposition == "excluded" && e.bytes.is_none())
    );
    assert!(
        r.entries
            .iter()
            .any(|e| e.path == ".git" && e.disposition == "external_metadata")
    );
    assert!(!r.entries.iter().any(|e| e.path.contains("runtime/")));
    drop(guard);
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    let changed = adoption_preview(
        &f.root,
        &target,
        &["runtime".into(), "secret.fixture".into()],
    )
    .unwrap()
    .0;
    assert_ne!(r.plan, changed.plan);
    fs::write(target.join("secret.fixture"), "changed").unwrap();
    let changed = adoption_preview(&f.root, &target, &excludes).unwrap().0;
    assert_ne!(r.plan, changed.plan);
    fs::set_permissions(
        target.join("secret.fixture"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert_ne!(
        changed.plan,
        adoption_preview(&f.root, &target, &excludes)
            .unwrap()
            .0
            .plan
    );
}

#[test]
#[serial]
fn restricted_caller_is_denied_before_target_probes_and_recovery() {
    let f = Fixture::new(&[("file", "old")]);
    let target = target(&f);
    f.grant("file");
    let work = f.work("restricted");
    let before = bundle::fingerprint(f.temp.path());
    for path in [&target, &f.temp.path().join("absent")] {
        assert!(matches!(
            adoption_preview(&work, path, &[]),
            Err(Error::OwnerOnly)
        ));
    }
    assert!(matches!(
        adoption_preview(&f.root, &work, &[]),
        Err(Error::OwnerOnly)
    ));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
    f.write("file", "new");
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "journal_prepared");
    }
    assert!(f.owner().save("pending").is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let before = bundle::fingerprint(f.temp.path());
    assert!(matches!(
        adoption_preview(&f.root, &target, &[]),
        Err(Error::RecoveryPending)
    ));
    assert_eq!(before, bundle::fingerprint(f.temp.path()));
}

#[test]
#[serial]
fn paths_links_and_portable_collisions_are_rejected() {
    let f = Fixture::new(&[]);
    let target = target(&f);
    for path in [
        "../candidate",
        "a//b",
        "a/./b",
        "a/",
        "",
        "a\\b",
        "//tmp",
        "./",
        ".//",
        "./.",
        "././",
    ] {
        assert!(
            matches!(
                adoption_preview(&f.root, Path::new(path), &[]),
                Err(Error::UnsafePath(_))
            ),
            "{path}"
        );
    }
    for value in ["../bad", "/bad", ".NTV", ".git", "a/./b", "a//b"] {
        assert!(adoption_preview(&f.root, &target, &[value.into()]).is_err());
    }
    let alias = f.temp.path().join("alias");
    symlink(&target, &alias).unwrap();
    assert!(adoption_preview(&f.root, &alias, &[]).is_err());
    symlink("/unavailable", target.join("link")).unwrap();
    assert!(
        !adoption_preview(&f.root, &target, &[])
            .unwrap()
            .0
            .capture_ready
    );
    assert!(
        adoption_preview(&f.root, &target, &["link".into()])
            .unwrap()
            .0
            .capture_ready
    );
    assert!(adoption_preview(&f.root, &target, &["link/child".into()]).is_err());
    fs::create_dir(target.join("nested")).unwrap();
    fs::write(target.join("nested/.ntv"), "not disclosed").unwrap();
    assert!(matches!(
        adoption_preview(&f.root, &target, &[]),
        Err(Error::OwnerOnly)
    ));
    fs::remove_file(target.join("nested/.ntv")).unwrap();
    fs::create_dir(target.join("nested/.git")).unwrap();
    let r = adoption_preview(&f.root, &target, &[]).unwrap().0;
    assert!(
        r.entries
            .iter()
            .any(|e| e.path == "nested/.git" && e.disposition == "blocked")
    );
    fs::create_dir(target.join("A")).unwrap();
    fs::create_dir(target.join("a")).unwrap();
    assert!(matches!(
        adoption_preview(&f.root, &target, &[]),
        Err(Error::PathCollision(_))
    ));
}

#[test]
#[serial]
fn oversized_and_special_inputs_block_without_reading() {
    let f = Fixture::new(&[]);
    let target = target(&f);
    fs::File::create(target.join("large"))
        .unwrap()
        .set_len(128 * 1024 * 1024 + 1)
        .unwrap();
    fs::write(target.join(".NTV"), "reserved").unwrap();
    let fifo = std::ffi::CString::new(target.join("pipe").as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let r = adoption_preview(&f.root, &target, &[]).unwrap().0;
    assert!(!r.capture_ready);
    assert_eq!(r.capture_files, 0);
    assert_eq!(
        r.entries
            .iter()
            .filter(|e| e.disposition == "blocked")
            .count(),
        3
    );
    assert!(r.entries.iter().all(|e| e.blake3.is_none()));
}

#[test]
#[serial]
fn unbound_preview_never_creates_registry_and_binds_directory_identity() {
    let f = Fixture::new(&[]);
    let target = target(&f);
    fs::write(target.join("file"), "data").unwrap();
    let from = f.temp.path().join("unbound");
    fs::create_dir(&from).unwrap();
    let unused = f.temp.path().join("unused-registry");
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &unused);
    }
    let (r, guard) = adoption_preview(&from, &target, &[]).unwrap();
    assert!(!unused.exists());
    fs::rename(&target, f.temp.path().join("original")).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join("file"), "data").unwrap();
    assert!(matches!(guard.revalidate(), Err(Error::StaleView)));
    assert_ne!(
        r.plan,
        adoption_preview(&from, &target, &[]).unwrap().0.plan
    );
    assert!(!unused.exists());
}
