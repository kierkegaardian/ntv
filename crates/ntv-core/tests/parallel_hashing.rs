//! Parallel file hashing (0.6.6) gives exactly the sequential results:
//! the same manifests, stored objects and errors, and it still detects
//! edits that land during a scan. `NTV_HASH_WORKERS=1` is the sequential
//! path. Environment variables and the pause hook's occurrence counter are
//! process-wide, so these tests run one at a time.
use ntv_core::{Context, Error};
use serial_test::serial;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const EXCLUDED: &str = "target";

fn with_workers<T>(workers: usize, run: impl FnOnce() -> T) -> T {
    unsafe { std::env::set_var("NTV_HASH_WORKERS", workers.to_string()) };
    let result = run();
    unsafe { std::env::remove_var("NTV_HASH_WORKERS") };
    result
}

/// More files than one read batch, empty and duplicate files, a large file,
/// an executable, Unicode names and an excluded directory.
fn build(root: &Path) {
    for d in 0..5 {
        for i in 0..500 {
            write(
                root,
                &format!("d{d}/f{i:03}.txt"),
                format!("file {d} {i}\n").as_bytes(),
            );
        }
    }
    write(root, "empty/a", b"");
    write(root, "empty/b", b"");
    write(root, "dup/one", b"same bytes\n");
    write(root, "dup/two", b"same bytes\n");
    let large: Vec<u8> = (0..6 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    write(root, "large.bin", &large);
    write(root, "ünïcödé/日本語.txt", "テキスト\n".as_bytes());
    write(root, "ünïcödé/emoji-🙂.md", b"smile\n");
    write(root, "run.sh", b"#!/bin/sh\n");
    fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    write(
        root,
        &format!("{EXCLUDED}/ignored.bin"),
        b"never captured\n",
    );
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

/// Every file below `dir` (relative path → bytes).
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                out.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    out
}

struct Run {
    _temp: tempfile::TempDir,
    root: PathBuf,
    store: PathBuf,
    data: PathBuf,
}

fn start_tree(workers: usize, edit: impl FnOnce(&Path)) -> (Run, ntv_core::Result<()>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let data = temp.path().join("data");
    let store = temp.path().join("store");
    build(&root);
    edit(&root);
    unsafe { std::env::set_var("NTV_DATA_DIR", &data) };
    let started = with_workers(workers, || {
        ntv_core::start_requested(&root, Some(&store), None, Some(&[EXCLUDED.to_owned()]))
    });
    let run = Run {
        _temp: temp,
        root,
        store,
        data,
    };
    (run, started.map(|_| ()))
}

#[test]
#[serial]
fn parallel_start_stores_exactly_what_sequential_start_stores() {
    let (sequential, done) = start_tree(1, |_| {});
    done.unwrap();
    for workers in [2, 16] {
        let (parallel, done) = start_tree(workers, |_| {});
        done.unwrap();
        for part in ["objects", "manifests"] {
            assert_eq!(
                tree(&sequential.store.join(part)),
                tree(&parallel.store.join(part)),
                "{part} differ with {workers} workers"
            );
        }
        let objects = tree(&parallel.store.join("objects"));
        assert!(!objects.values().any(|b| b == b"never captured\n"));
        // The private spool is left empty and nothing is pending.
        let spool = parallel.data.join("capture-spool");
        assert!(!spool.exists() || fs::read_dir(&spool).unwrap().count() == 0);
        unsafe { std::env::set_var("NTV_DATA_DIR", &parallel.data) };
        let owner = Context::discover(&parallel.root).unwrap();
        assert!(owner.status_report().unwrap().changes.is_empty());
        owner.verify().unwrap();
    }
}

/// The reported error is the first in path order, as sequential hashing
/// reports it, however the workers finish.
#[test]
#[serial]
fn parallel_errors_are_the_sequential_errors() {
    let deny = |root: &Path, path: &str| {
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o000)).unwrap();
    };
    let unreadable =
        |e: &Error| matches!(e, Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied);
    let link = |e: &Error| matches!(e, Error::Symlink(p) if p == "d0/f000-link");
    // (case, setup, the error 0.6.5's sequential scan reports)
    type Case<'a> = (&'a str, &'a dyn Fn(&Path), &'a dyn Fn(&Error) -> bool);
    let cases: [Case; 3] = [
        (
            "two unreadable files",
            &|root| {
                // In one read batch, and in different batches.
                deny(root, "d0/f400.txt");
                deny(root, "d1/f100.txt");
                deny(root, "d4/f499.txt");
            },
            &unreadable,
        ),
        (
            "unreadable file before a symlink",
            &|root| {
                // The walk meets the link before the read batch is finished.
                deny(root, "d0/f010.txt");
                std::os::unix::fs::symlink("/nowhere", root.join("d0/f020-link")).unwrap();
            },
            &unreadable,
        ),
        (
            "symlink before an unreadable file",
            &|root| {
                std::os::unix::fs::symlink("/nowhere", root.join("d0/f000-link")).unwrap();
                deny(root, "d0/f100.txt");
            },
            &link,
        ),
    ];
    for (name, edit, sequential) in cases {
        let (_, expected) = start_tree(1, edit);
        let expected = expected.expect_err(name);
        assert!(sequential(&expected), "{name}: {expected:?}");
        let expected = format!("{expected:?}");
        for _ in 0..3 {
            let (run, actual) = start_tree(16, edit);
            assert_eq!(format!("{:?}", actual.expect_err(name)), expected, "{name}");
            assert!(
                !run.root.join(".ntv").exists(),
                "{name}: nothing is protected"
            );
        }
    }
}

#[test]
#[serial]
fn invalid_worker_counts_fail_closed() {
    for value in ["0", "17", "many", ""] {
        unsafe { std::env::set_var("NTV_HASH_WORKERS", value) };
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        write(&root, "a", b"a");
        unsafe { std::env::set_var("NTV_DATA_DIR", temp.path().join("data")) };
        let result = ntv_core::start(&root, Some(&temp.path().join("store")));
        unsafe { std::env::remove_var("NTV_HASH_WORKERS") };
        assert!(
            matches!(&result, Err(Error::Message(m)) if m.contains("NTV_HASH_WORKERS")),
            "{value:?}: {result:?}"
        );
        assert!(!root.join(".ntv").exists());
    }
}

/// Dates `d0` ahead: its files never settle, however slow the computer, and
/// only a settled file can go without a capture.
#[cfg(debug_assertions)]
fn never_settled(root: &Path) {
    let ahead = std::time::SystemTime::now() + Duration::from_secs(3600);
    for i in 0..500 {
        let file = fs::File::open(root.join(format!("d0/f{i:03}.txt"))).unwrap();
        file.set_modified(ahead).unwrap();
    }
}

/// When every capture fails just after creating its spool file, only the
/// first failure (the one a sequential scan stops at) keeps its partial
/// capture in custody; later workers' partial captures are released.
#[test]
#[serial]
#[cfg(debug_assertions)]
fn later_failed_captures_are_released() {
    // Right after the exclusive create, and once its identity is held.
    for point in ["capture_file_created", "capture_temporary_created"] {
        for workers in [1, 16] {
            unsafe {
                std::env::set_var("NTV_TEST_FAILPOINT", point);
                if workers > 1 {
                    // Four workers hold a partial capture before any fails.
                    std::env::set_var("NTV_TEST_RENDEZVOUS_AT", point);
                    std::env::set_var("NTV_TEST_RENDEZVOUS_COUNT", "4");
                    std::env::set_var("NTV_TEST_RENDEZVOUS_ID", point);
                }
            }
            let (run, result) = start_tree(workers, never_settled);
            unsafe {
                for name in [
                    "FAILPOINT",
                    "RENDEZVOUS_AT",
                    "RENDEZVOUS_COUNT",
                    "RENDEZVOUS_ID",
                ] {
                    std::env::remove_var(format!("NTV_TEST_{name}"));
                }
            }
            assert!(matches!(result, Err(Error::RecoveryPending)), "{result:?}");
            let spool = fs::read_dir(run.data.join("capture-spool"))
                .unwrap()
                .count();
            assert_eq!(spool, 1, "{point}, {workers} workers");
        }
    }
}

/// An edit that lands while workers are still reading the first pass is
/// detected by the stability pass; nothing is protected, and a later start
/// records the edited bytes.
#[test]
#[serial]
#[cfg(debug_assertions)]
fn edits_during_a_parallel_scan_are_detected() {
    let temp = tempfile::tempdir().unwrap();
    let (ready, resume) = (temp.path().join("ready"), temp.path().join("resume"));
    unsafe {
        // Batches finish in order, so by the 2000th read the first file
        // (read in the first batch) has long been hashed.
        std::env::set_var("NTV_TEST_PAUSE_AT", "scan_file_hashed");
        std::env::set_var("NTV_TEST_PAUSE_OCCURRENCE", "2000");
        std::env::set_var("NTV_TEST_READY_FILE", &ready);
        std::env::set_var("NTV_TEST_RESUME_FILE", &resume);
    }
    let edited: std::sync::Arc<std::sync::Mutex<Option<PathBuf>>> = Default::default();
    let target = edited.clone();
    let helper = thread::spawn(move || {
        while !ready.exists() {
            thread::sleep(Duration::from_millis(5));
        }
        // Same size, so only the content differs.
        let file = target.lock().unwrap().clone().unwrap().join("d0/f000.txt");
        fs::write(&file, b"FILE 0 0\n").unwrap();
        fs::write(&resume, b"go").unwrap();
    });
    let (run, result) = start_tree(16, |root| {
        *edited.lock().unwrap() = Some(root.to_path_buf());
    });
    helper.join().unwrap();
    unsafe {
        for name in [
            "NTV_TEST_PAUSE_AT",
            "NTV_TEST_PAUSE_OCCURRENCE",
            "NTV_TEST_READY_FILE",
            "NTV_TEST_RESUME_FILE",
        ] {
            std::env::remove_var(name);
        }
    }
    assert!(matches!(result, Err(Error::StaleView)), "{result:?}");
    assert!(!run.root.join(".ntv").exists());
    with_workers(16, || {
        ntv_core::start_requested(&run.root, Some(&run.store), None, Some(&[EXCLUDED.into()]))
    })
    .unwrap();
    let owner = Context::discover(&run.root).unwrap();
    let saved = owner.read(Path::new("d0/f000.txt")).unwrap();
    assert_eq!(saved, b"FILE 0 0\n");
}
