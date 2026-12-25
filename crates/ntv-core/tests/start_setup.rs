use ntv_core::{Context, Error, start_check, start_requested};
use serial_test::serial;
use std::{fs, path::Path};

struct Fixture {
    temp: tempfile::TempDir,
    previous: Option<std::ffi::OsString>,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("project")).unwrap();
        let previous = std::env::var_os("NTV_DATA_DIR");
        unsafe {
            std::env::set_var("NTV_DATA_DIR", temp.path().join("data"));
        }
        Self { temp, previous }
    }
    fn root(&self) -> std::path::PathBuf {
        self.temp.path().join("project")
    }
    fn store(&self) -> std::path::PathBuf {
        self.temp.path().join("store")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            match self.previous.take() {
                Some(v) => std::env::set_var("NTV_DATA_DIR", v),
                None => std::env::remove_var("NTV_DATA_DIR"),
            }
            std::env::remove_var("NTV_TEST_FAILPOINT");
        }
    }
}

#[test]
#[serial]
fn excludes_before_capture_and_repeats_preserve_unsaved_bytes() {
    let f = Fixture::new();
    let root = f.root();
    fs::write(root.join("source"), "first").unwrap();
    fs::create_dir(root.join("build")).unwrap();
    fs::write(root.join("build/generated"), "never captured").unwrap();
    let ignores = vec!["build".into()];
    let id = uuid::Uuid::new_v4();
    let check = start_check(&root, Some(&f.store()), Some(&ignores)).unwrap();
    assert_eq!(check.capture_bytes, 5);
    assert!(!f.temp.path().join("data").exists());
    start_requested(&root, Some(&f.store()), Some(id), Some(&ignores)).unwrap();
    let c = Context::discover(&root).unwrap();
    let state = fs::read(f.store().join("state.json")).unwrap();
    assert_eq!(c.ignored_paths().unwrap(), ignores);
    fs::write(root.join("source"), "unsaved").unwrap();
    start_requested(&root, Some(&f.store()), Some(id), Some(&ignores)).unwrap();
    assert_eq!(state, fs::read(f.store().join("state.json")).unwrap());
    assert_eq!(fs::read_to_string(root.join("source")).unwrap(), "unsaved");
    assert!(matches!(
        start_requested(&root, Some(&f.store()), Some(id), Some(&[])),
        Err(Error::RequestMismatch)
    ));
    let restored = f.temp.path().join("restored");
    c.restore("current", &restored).unwrap();
    assert!(!restored.join("build").exists());
    assert_eq!(
        fs::read_to_string(restored.join("source")).unwrap(),
        "first"
    );
}

#[test]
#[serial]
fn invalid_exclusions_stop_before_store_creation() {
    let f = Fixture::new();
    for p in [
        "../escape",
        "/absolute",
        ".NTV",
        ".git",
        "a//b",
        "a/./b",
        "a\\b",
    ] {
        assert!(
            start_requested(&f.root(), Some(&f.store()), None, Some(&[p.into()])).is_err(),
            "{p}"
        );
        assert!(!f.store().exists());
    }
    std::os::unix::fs::symlink(f.temp.path(), f.root().join("link")).unwrap();
    // A link is left out only by its own name (0.8.0), never as an ancestor.
    assert!(start_check(&f.root(), None, Some(&["link".into()])).is_ok());
    assert!(start_check(&f.root(), None, Some(&["link/project".into()])).is_err());
    assert!(start_check(&f.root(), None, None).is_err());
    fs::remove_file(f.root().join("link")).unwrap();
}

#[test]
#[serial]
fn interrupted_exclusions_resume_only_same_request() {
    let f = Fixture::new();
    let id = uuid::Uuid::new_v4();
    let ignores = vec!["generated".into()];
    fs::write(f.root().join("source"), "first").unwrap();
    fs::write(f.root().join("generated"), "private canary NTV_EXCLUDE_A7").unwrap();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "start_store_published");
    }
    assert!(start_requested(&f.root(), Some(&f.store()), Some(id), Some(&ignores)).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    assert!(matches!(
        start_requested(
            &f.root(),
            Some(&f.store()),
            Some(uuid::Uuid::new_v4()),
            Some(&ignores)
        ),
        Err(Error::RecoveryPending)
    ));
    start_requested(&f.root(), Some(&f.store()), Some(id), Some(&ignores)).unwrap();
    assert_eq!(
        Context::discover(&f.root())
            .unwrap()
            .ignored_paths()
            .unwrap(),
        ignores
    );
}

#[test]
#[serial]
fn interrupted_bootstrap_refuses_replaced_directory() {
    let f = Fixture::new();
    let id = uuid::Uuid::new_v4();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "start_store_published");
    }
    assert!(start_requested(&f.root(), Some(&f.store()), Some(id), None).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    fs::rename(f.root(), f.temp.path().join("preserved")).unwrap();
    fs::create_dir(f.root()).unwrap();
    assert!(matches!(
        start_requested(&f.root(), Some(&f.store()), Some(id), None),
        Err(Error::StaleView)
    ));
    assert!(!f.root().join(".ntv").exists());
}

#[test]
#[serial]
fn restricted_start_cannot_create_nested_owner_store() {
    let f = Fixture::new();
    start_requested(&f.root(), Some(&f.store()), None, None).unwrap();
    let c = Context::discover(&f.root()).unwrap();
    c.share(
        Path::new("src"),
        "worker",
        ntv_core::PrincipalKind::Agent,
        ntv_core::RuleEffect::Allow,
        true,
        true,
    )
    .unwrap();
    let work = c.work("test", "worker", Some("test")).unwrap();
    assert!(start_requested(&work.path, None, None, None).is_err());
    fs::create_dir(work.path.join("nested")).unwrap();
    assert!(start_requested(&work.path.join("nested"), None, None, None).is_err());
}

#[test]
#[serial]
fn symlink_data_root_cannot_receive_bootstrap_writes() {
    let f = Fixture::new();
    let outside = f.temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let alias = f.temp.path().join("alias");
    std::os::unix::fs::symlink(&outside, &alias).unwrap();
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &alias);
    }
    assert!(start_requested(&f.root(), Some(&f.store()), None, None).is_err());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
#[serial]
fn resumed_store_symlink_and_completed_root_substitution_are_rejected() {
    let f = Fixture::new();
    let id = uuid::Uuid::new_v4();
    unsafe {
        std::env::set_var("NTV_TEST_FAILPOINT", "start_store_published");
    }
    assert!(start_requested(&f.root(), Some(&f.store()), Some(id), None).is_err());
    unsafe {
        std::env::remove_var("NTV_TEST_FAILPOINT");
    }
    let preserved = f.temp.path().join("preserved-store");
    fs::rename(f.store(), &preserved).unwrap();
    std::os::unix::fs::symlink(&preserved, f.store()).unwrap();
    assert!(start_requested(&f.root(), Some(&f.store()), Some(id), None).is_err());
    assert!(!f.root().join(".ntv").exists());
    fs::remove_file(f.store()).unwrap();
    fs::rename(&preserved, f.store()).unwrap();
    start_requested(&f.root(), Some(&f.store()), Some(id), None).unwrap();
    let before = fs::read(f.store().join("state.json")).unwrap();
    let old = f.temp.path().join("preserved-root");
    fs::rename(f.root(), &old).unwrap();
    fs::create_dir(f.root()).unwrap();
    fs::copy(old.join(".ntv"), f.root().join(".ntv")).unwrap();
    assert!(matches!(
        start_requested(&f.root(), Some(&f.store()), Some(id), None),
        Err(Error::StaleView)
    ));
    assert_eq!(fs::read(f.store().join("state.json")).unwrap(), before);
}

#[test]
#[serial]
fn unsupported_registry_remains_byte_identical() {
    let f = Fixture::new();
    let data = f.temp.path().join("data");
    fs::create_dir(&data).unwrap();
    let bytes = b"{\"format\":999,\"projects\":{}}\n";
    fs::write(data.join("registry.json"), bytes).unwrap();
    assert!(matches!(
        start_requested(&f.root(), Some(&f.store()), None, None),
        Err(Error::Integrity(_))
    ));
    assert_eq!(fs::read(data.join("registry.json")).unwrap(), bytes);
    assert!(!f.root().join(".ntv").exists());
}

#[test]
#[serial]
fn bound_start_refuses_replacement_before_creating_data() {
    let f = Fixture::new();
    let identity = ntv_core::setup_paths::SafeDir::open(&f.root(), false)
        .unwrap()
        .identity()
        .unwrap();
    fs::rename(f.root(), f.temp.path().join("original")).unwrap();
    fs::create_dir(f.root()).unwrap();
    assert!(matches!(
        ntv_core::start_bound(&f.root(), Some(&f.store()), None, None, Some(identity)),
        Err(Error::StaleView)
    ));
    assert!(!f.temp.path().join("data").exists());
    assert!(!f.store().exists());
    assert!(!f.root().join(".ntv").exists());
}

/// 0.8.0: a symbolic link may be left out by name at start. It is never
/// read, followed or saved; any other link still stops the start.
#[test]
#[serial]
fn start_leaves_out_a_named_link_without_reading_it() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let root = f.root();
    let outside = f.temp.path().join("outside-secret");
    fs::write(&outside, "FAKE-CANARY-OUTSIDE-7c1e").unwrap();
    fs::write(root.join("source"), "first").unwrap();
    fs::create_dir(root.join("dir")).unwrap();
    symlink(&outside, root.join("link")).unwrap();
    symlink(f.temp.path(), root.join("dir/up")).unwrap();
    let both = vec!["dir/up".to_owned(), "link".to_owned()];
    // Not left out, or only one of them: refused, nothing created.
    for partial in [None, Some(&both[..1])] {
        assert!(matches!(
            start_requested(&root, Some(&f.store()), None, partial),
            Err(Error::Symlink(_))
        ));
        assert!(!root.join(".ntv").exists());
    }
    // A link is never an ancestor of a left-out path.
    for bad in ["link/child", "dir/up/project"] {
        assert!(start_check(&root, Some(&f.store()), Some(&[bad.to_owned()])).is_err());
    }
    let check = start_check(&root, Some(&f.store()), Some(&both)).unwrap();
    assert_eq!(check.capture_bytes, 5);
    start_requested(&root, Some(&f.store()), None, Some(&both)).unwrap();
    let mut c = Context::discover(&root).unwrap();
    assert_eq!(c.list(None).unwrap(), ["source"]);
    assert_eq!(c.ignored_paths().unwrap(), both);
    assert!(c.search("FAKE-CANARY").unwrap().is_empty());
    // The links are untouched and later saves keep leaving them out.
    assert_eq!(fs::read_link(root.join("link")).unwrap(), outside);
    fs::write(root.join("source"), "second").unwrap();
    assert_eq!(c.save("second").unwrap().changed, 1);
    assert_eq!(c.list(None).unwrap(), ["source"]);
    assert!(c.status_report().unwrap().diagnostics.is_empty());
}
