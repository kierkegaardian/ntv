mod common;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use ntv_core::{
    CombineResult, ConflictResolution, Context, Error, PrincipalKind, RuleEffect, recover_project,
    restore_backup, start,
};
use serial_test::serial;
use tempfile::TempDir;
use uuid::Uuid;
use walkdir::WalkDir;

const FAKE_CANARY: &str = "NTV_FAKE_CANARY_7c14c155_not_a_credential";

struct Fixture {
    temp: TempDir,
    project: PathBuf,
    store: PathBuf,
    previous_data: Option<std::ffi::OsString>,
}

struct EnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl EnvGuard {
    fn set(values: &[(&'static str, &str)]) -> Self {
        let previous = values
            .iter()
            .map(|(key, _)| (*key, std::env::var_os(key)))
            .collect();
        for (key, value) in values {
            unsafe { std::env::set_var(key, value) };
        }
        Self(previous)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.0.drain(..) {
            match value {
                Some(value) => unsafe { std::env::set_var(key, value) },
                None => unsafe { std::env::remove_var(key) },
            }
        }
    }
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        let store = temp.path().join("store");
        fs::create_dir(&project).unwrap();
        let previous_data = std::env::var_os("NTV_DATA_DIR");
        // Tests using Fixture are serialized; this keeps their registry and views disposable.
        unsafe { std::env::set_var("NTV_DATA_DIR", temp.path().join("data")) };
        Self {
            temp,
            project,
            store,
            previous_data,
        }
    }

    fn write(&self, path: &str, value: &[u8]) {
        let target = self.project.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, value).unwrap();
    }

    fn start(&self) -> Context {
        start(&self.project, Some(&self.store)).unwrap();
        Context::discover(&self.project).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(value) = self.previous_data.take() {
            unsafe { std::env::set_var("NTV_DATA_DIR", value) };
        } else {
            unsafe { std::env::remove_var("NTV_DATA_DIR") };
        }
    }
}

fn all_file_bytes(root: &Path) -> Vec<Vec<u8>> {
    WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| fs::read(entry.path()).unwrap())
        .collect()
}

#[test]
#[serial]
fn normal_workflow_is_external_deterministic_and_recoverable_after_move() {
    let fixture = Fixture::new();
    fixture.write("README.md", b"hello\n");
    fixture.write("src/main.rs", b"fn main() {}\n");
    let first = start(&fixture.project, Some(&fixture.store)).unwrap();
    assert!(!first.already_protected);
    assert!(fixture.project.join(".ntv").is_file());
    assert!(!fixture.project.join("objects").exists());
    assert!(!fixture.project.join("history").exists());
    assert!(fixture.store.join("objects").is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&fixture.store).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(fixture.project.join(".ntv"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    let second = start(&fixture.project, Some(&fixture.store)).unwrap();
    assert!(second.already_protected);
    let mut context = Context::discover(&fixture.project).unwrap();
    assert!(context.status().unwrap().is_empty());
    let saved = context.save("first working version").unwrap();
    assert_eq!(saved.changed, 0);

    let manifests = fs::read_dir(fixture.store.join("manifests"))
        .unwrap()
        .map(|entry| fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        manifests.len(),
        1,
        "identical trees reuse one deterministic manifest"
    );

    let locator: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.project.join(".ntv")).unwrap()).unwrap();
    let project_id = Uuid::parse_str(locator["project_id"].as_str().unwrap()).unwrap();
    let moved = fixture.temp.path().join("moved-old-view");
    fs::rename(&fixture.project, &moved).unwrap();
    assert!(
        Context::discover(&moved).is_err(),
        "a copied locator cannot rebind itself"
    );
    let recovered = fixture.temp.path().join("recovered");
    recover_project(project_id, &recovered).unwrap();
    assert_eq!(fs::read(recovered.join("README.md")).unwrap(), b"hello\n");
    assert!(
        fixture.store.exists(),
        "moving the source did not move history"
    );
}

#[test]
#[serial]
fn reserved_metadata_and_nested_store_are_never_imported() {
    let fixture = Fixture::new();
    fixture.write("visible.txt", b"visible\n");
    fixture.write(".git/config", b"must not import\n");
    let nested = fixture.project.join("nested-store");
    assert!(matches!(
        start(&fixture.project, Some(&nested)),
        Err(Error::StoreInsideView)
    ));
    assert!(!nested.exists());
    let context = fixture.start();
    assert_eq!(context.list(None).unwrap(), vec!["visible.txt"]);
    let export = fixture.temp.path().join("owner-export");
    context.export_git(&export).unwrap();
    assert!(!export.join(".git/config/config").exists());
    assert!(!export.join(".ntv").exists());
}

#[test]
#[serial]
fn unauthorized_view_is_absent_across_every_supported_surface() {
    let fixture = Fixture::new();
    fixture.write("safe/note.txt", b"safe text\n");
    fixture.write("owner-only.txt", FAKE_CANARY.as_bytes());
    let owner = fixture.start();
    use ntv_core::authorization::Capability::{Artifact, ExportGit, Inspect, Restore, Save};
    // Output is explicitly authorized in format 3; path default-deny still applies.
    let empty_work = common::work_with_operations(
        &owner,
        "default deny",
        "untrusted-agent",
        "default-deny",
        &[Inspect, Save, ExportGit],
    );
    let empty_agent = Context::discover(&empty_work.path).unwrap();
    assert!(empty_agent.list(None).unwrap().is_empty());
    empty_agent
        .export_git(&fixture.temp.path().join("empty-agent-git"))
        .unwrap();
    owner
        .share(
            Path::new("."),
            "restricted-agent",
            PrincipalKind::Agent,
            RuleEffect::Allow,
            true,
            true,
        )
        .unwrap();
    owner
        .share(
            Path::new("owner-only.txt"),
            "restricted-agent",
            PrincipalKind::Agent,
            RuleEffect::Deny,
            true,
            true,
        )
        .unwrap();
    let work = common::work_with_operations(
        &owner,
        "edit safe note",
        "restricted-agent",
        "restricted",
        &[Inspect, Save, Restore, Artifact, ExportGit],
    );
    let mut agent = Context::discover(&work.path).unwrap();

    assert_eq!(
        owner.read(Path::new("owner-only.txt")).unwrap(),
        FAKE_CANARY.as_bytes()
    );
    assert_eq!(agent.list(None).unwrap(), vec!["safe/note.txt"]);
    assert!(matches!(
        agent.read(Path::new("owner-only.txt")),
        Err(Error::Unavailable)
    ));
    assert!(agent.search(FAKE_CANARY).unwrap().is_empty());
    assert!(
        agent
            .status()
            .unwrap()
            .iter()
            .all(|change| change.path != "owner-only.txt")
    );
    assert!(
        agent
            .diff()
            .unwrap()
            .iter()
            .all(|change| change.path != "owner-only.txt")
    );
    assert!(agent.history().unwrap().iter().all(|entry| {
        entry.paths.iter().all(|path| path != "owner-only.txt")
            && !entry.intent.contains("owner-only.txt")
    }));

    let restored = fixture.temp.path().join("agent-restore");
    agent.restore("current", &restored).unwrap();
    let artifact = fixture.temp.path().join("agent-artifact");
    agent.artifact(&artifact).unwrap();
    let exported = fixture.temp.path().join("agent-git");
    agent.export_git(&exported).unwrap();
    for root in [&restored, &artifact, &exported] {
        assert!(!root.join("owner-only.txt").exists());
        assert!(all_file_bytes(root).iter().all(|bytes| {
            !bytes
                .windows(FAKE_CANARY.len())
                .any(|window| window == FAKE_CANARY.as_bytes())
        }));
    }
    assert!(
        agent
            .backup(&fixture.temp.path().join("denied.ntvb"))
            .is_err()
    );
    assert!(
        agent
            .share(
                Path::new("."),
                "restricted-agent",
                PrincipalKind::Agent,
                RuleEffect::Allow,
                true,
                true,
            )
            .is_err()
    );
    assert!(agent.combine("restricted").is_err());
    assert!(agent.forget_preview().is_err());
    let locator = fs::read_to_string(work.path.join(".ntv")).unwrap();
    assert!(!locator.contains("store_path"));
    assert!(!locator.contains(FAKE_CANARY));

    fs::write(
        work.path.join("owner-only.txt"),
        b"agent replacement attempt",
    )
    .unwrap();
    let mut agent = Context::discover(&work.path).unwrap();
    assert!(matches!(
        agent.save("replace hidden path"),
        Err(Error::Unavailable)
    ));
    assert_eq!(
        owner.read(Path::new("owner-only.txt")).unwrap(),
        FAKE_CANARY.as_bytes()
    );

    let locator_path = work.path.join(".ntv");
    let original_locator = fs::read(&locator_path).unwrap();
    let mut injected: serde_json::Value = serde_json::from_slice(&original_locator).unwrap();
    injected["unexpected_authority"] = serde_json::Value::Bool(true);
    fs::write(&locator_path, serde_json::to_vec(&injected).unwrap()).unwrap();
    assert!(matches!(
        Context::discover(&work.path),
        Err(Error::InvalidLocator)
    ));
    fs::write(&locator_path, &original_locator).unwrap();
    let mut injected: serde_json::Value = serde_json::from_slice(&original_locator).unwrap();
    injected["store_path"] =
        serde_json::Value::String(fixture.store.to_string_lossy().into_owned());
    fs::write(&locator_path, serde_json::to_vec(&injected).unwrap()).unwrap();
    assert!(matches!(
        Context::discover(&work.path),
        Err(Error::InvalidLocator)
    ));
}

#[test]
#[serial]
fn parallel_work_combines_and_conflicts_without_losing_hidden_state() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a0\n");
    fixture.write("b.txt", b"b0\n");
    fixture.write("owner-only.txt", FAKE_CANARY.as_bytes());
    let mut owner = fixture.start();
    for path in ["a.txt", "b.txt"] {
        owner
            .share(
                Path::new(path),
                "agent",
                PrincipalKind::Agent,
                RuleEffect::Allow,
                true,
                true,
            )
            .unwrap();
    }
    let one = owner.work("change a", "agent", Some("one")).unwrap();
    let two = owner.work("change b", "agent", Some("two")).unwrap();
    fs::write(one.path.join("a.txt"), b"a1\n").unwrap();
    fs::write(two.path.join("b.txt"), b"b1\n").unwrap();
    let work_state = Context::discover(&one.path)
        .unwrap()
        .save("a intent")
        .unwrap();
    Context::discover(&two.path)
        .unwrap()
        .save("b intent")
        .unwrap();
    assert!(matches!(
        owner.combine("one").unwrap(),
        CombineResult::Combined { .. }
    ));
    assert!(matches!(
        owner.combine("two").unwrap(),
        CombineResult::Combined { .. }
    ));
    assert_eq!(fs::read(fixture.project.join("a.txt")).unwrap(), b"a1\n");
    assert_eq!(fs::read(fixture.project.join("b.txt")).unwrap(), b"b1\n");
    assert_eq!(
        fs::read(fixture.project.join("owner-only.txt")).unwrap(),
        FAKE_CANARY.as_bytes()
    );
    let restored_work_state = fixture.temp.path().join("restored-work-state");
    owner
        .restore(&work_state.sequence.to_string(), &restored_work_state)
        .unwrap();
    assert_eq!(
        fs::read(restored_work_state.join("a.txt")).unwrap(),
        b"a1\n"
    );
    assert_eq!(
        fs::read(restored_work_state.join("owner-only.txt")).unwrap(),
        FAKE_CANARY.as_bytes()
    );

    let three = owner.work("first overlap", "agent", Some("three")).unwrap();
    let four = owner.work("second overlap", "agent", Some("four")).unwrap();
    fs::write(three.path.join("a.txt"), b"a2\n").unwrap();
    fs::write(four.path.join("a.txt"), b"a3\n").unwrap();
    Context::discover(&three.path)
        .unwrap()
        .save("first competing intention")
        .unwrap();
    Context::discover(&four.path)
        .unwrap()
        .save("second competing intention")
        .unwrap();
    owner.combine("three").unwrap();
    let (changes, pending) = owner.accept_plan("four").unwrap();
    assert!(changes.is_empty());
    assert_eq!(pending, ["a.txt"]);
    let conflict = owner.combine("four").unwrap();
    assert!(matches!(conflict, CombineResult::Conflicts { ref paths } if paths == &["a.txt"]));
    assert_eq!(fs::read(fixture.project.join("a.txt")).unwrap(), b"a2\n");
    owner
        .resolve("four", Path::new("a.txt"), ConflictResolution::Work)
        .unwrap();
    owner.combine("four").unwrap();
    assert_eq!(fs::read(fixture.project.join("a.txt")).unwrap(), b"a3\n");
    assert_eq!(
        fs::read(fixture.project.join("owner-only.txt")).unwrap(),
        FAKE_CANARY.as_bytes()
    );
}

#[test]
#[serial]
fn isolated_work_supports_rename_delete_and_session_stale_rejection() {
    let fixture = Fixture::new();
    fixture.write("scope/rename-me.txt", b"rename\n");
    fixture.write("scope/delete-me.txt", b"delete\n");
    fixture.write("hidden.txt", b"hidden\n");
    let mut owner = fixture.start();
    owner
        .share(
            Path::new("scope"),
            "agent",
            PrincipalKind::Agent,
            RuleEffect::Allow,
            true,
            true,
        )
        .unwrap();
    let work = owner
        .work("rename and delete", "agent", Some("files"))
        .unwrap();
    let mut first = Context::discover(&work.path).unwrap();
    let mut stale = Context::discover(&work.path).unwrap();
    fs::rename(
        work.path.join("scope/rename-me.txt"),
        work.path.join("scope/renamed.txt"),
    )
    .unwrap();
    fs::remove_file(work.path.join("scope/delete-me.txt")).unwrap();
    first.save("rename and delete permitted files").unwrap();
    assert!(matches!(
        stale.save("stale session writer"),
        Err(Error::StaleView)
    ));
    owner.combine("files").unwrap();
    assert!(!fixture.project.join("scope/rename-me.txt").exists());
    assert!(!fixture.project.join("scope/delete-me.txt").exists());
    assert!(fixture.project.join("scope/renamed.txt").is_file());
    assert_eq!(
        fs::read(fixture.project.join("hidden.txt")).unwrap(),
        b"hidden\n"
    );
}

#[test]
#[serial]
fn stale_writer_is_rejected_and_undo_preserves_unsaved_bytes_in_history() {
    let fixture = Fixture::new();
    fixture.write("note.txt", b"v1\n");
    let mut first = fixture.start();
    let mut stale = Context::discover(&fixture.project).unwrap();
    fs::write(fixture.project.join("note.txt"), b"v2\n").unwrap();
    first.save("v2").unwrap();
    assert!(matches!(stale.save("stale writer"), Err(Error::StaleView)));

    fs::write(fixture.project.join("note.txt"), b"unsaved\n").unwrap();
    let before = first.history().unwrap().len();
    first.undo().unwrap();
    assert_eq!(fs::read(fixture.project.join("note.txt")).unwrap(), b"v2\n");
    let history = first.history().unwrap();
    assert_eq!(history.len(), before + 2);
    assert!(
        history
            .iter()
            .any(|entry| entry.intent == "automatic safety save before undo")
    );
}

#[test]
#[serial]
fn symlinks_non_regular_files_and_locator_mismatch_fail_closed() {
    let fixture = Fixture::new();
    fixture.write("outside.txt", b"outside\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        fixture.temp.path().join("outside.txt"),
        fixture.project.join("link"),
    )
    .unwrap();
    assert!(matches!(
        start(&fixture.project, Some(&fixture.store)),
        Err(Error::Symlink(_))
    ));
    fs::remove_file(fixture.project.join("link")).unwrap();

    #[cfg(unix)]
    {
        let fifo = fixture.project.join("pipe");
        let value = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(value.as_ptr(), 0o600) }, 0);
        assert!(matches!(
            start(&fixture.project, Some(&fixture.store)),
            Err(Error::NonRegular(_))
        ));
        fs::remove_file(fifo).unwrap();
    }

    fixture.start();
    let locator_path = fixture.project.join(".ntv");
    let mut locator: serde_json::Value =
        serde_json::from_slice(&fs::read(&locator_path).unwrap()).unwrap();
    locator["project_id"] = serde_json::Value::String(Uuid::new_v4().to_string());
    fs::write(&locator_path, serde_json::to_vec(&locator).unwrap()).unwrap();
    assert!(matches!(
        Context::discover(&fixture.project),
        Err(Error::InvalidLocator)
    ));
}

#[test]
#[serial]
fn corruption_is_detected_and_native_backup_restores_manifest_bytes() {
    let fixture = Fixture::new();
    fixture.write("binary.dat", b"binary bytes\0ok");
    let context = fixture.start();
    let bundle = fixture.temp.path().join("project.ntvb");
    context.backup(&bundle).unwrap();
    let bundle_again = fixture.temp.path().join("project-again.ntvb");
    context.backup(&bundle_again).unwrap();
    assert_eq!(fs::read(&bundle).unwrap(), fs::read(&bundle_again).unwrap());

    let original_immutable = ["manifests", "snapshots", "objects"]
        .into_iter()
        .flat_map(|directory| {
            WalkDir::new(fixture.store.join(directory))
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
                .map(|entry| {
                    let relative = entry
                        .path()
                        .strip_prefix(&fixture.store)
                        .unwrap()
                        .to_path_buf();
                    (relative, fs::read(entry.path()).unwrap())
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let restored = fixture.temp.path().join("restored-store");
    unsafe { std::env::set_var("NTV_DATA_DIR", fixture.temp.path().join("restored-data")) };
    restore_backup(&bundle, &restored).unwrap();
    for (relative, bytes) in original_immutable {
        assert_eq!(fs::read(restored.join(relative)).unwrap(), bytes);
    }

    let object = WalkDir::new(fixture.store.join("objects"))
        .into_iter()
        .filter_map(Result::ok)
        .find(|entry| entry.file_type().is_file())
        .unwrap()
        .into_path();
    fs::write(object, b"corrupt").unwrap();
    assert!(matches!(context.verify(), Err(Error::Integrity(_))));
}

#[test]
#[serial]
fn malicious_bundle_paths_fail_before_installing_a_store() {
    let fixture = Fixture::new();
    for (index, malicious_path) in ["../escape", "/absolute", ".ntv/locator"]
        .into_iter()
        .enumerate()
    {
        let payload = serde_json::json!({
            "format": 1,
            "project_id": Uuid::new_v4(),
            "files": [{
                "path": malicious_path,
                "mode": 384,
                "bytes_base64": base64::engine::general_purpose::STANDARD.encode(b"malicious")
            }]
        });
        let checksum = blake3::hash(&serde_json::to_vec(&payload).unwrap())
            .to_hex()
            .to_string();
        let bundle = serde_json::json!({"checksum": checksum, "payload": payload});
        let bundle_path = fixture.temp.path().join(format!("malicious-{index}.ntvb"));
        fs::write(&bundle_path, serde_json::to_vec(&bundle).unwrap()).unwrap();
        let destination = fixture.temp.path().join(format!("rejected-store-{index}"));
        assert!(matches!(
            restore_backup(&bundle_path, &destination),
            Err(Error::Integrity(_))
        ));
        assert!(!destination.exists());
    }
    assert!(!fixture.temp.path().join("escape").exists());
}

#[test]
#[serial]
fn git_export_ignores_injected_global_hooks_and_ignore_rules() {
    let fixture = Fixture::new();
    fixture.write(".ignored-name", b"must be exported\n");
    fixture.write("safe.txt", b"safe\n");
    let context = fixture.start();
    let malicious = fixture.temp.path().join("malicious");
    fs::create_dir(&malicious).unwrap();
    let marker = fixture.temp.path().join("hook-ran");
    let hook = malicious.join("pre-commit");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let excludes = fixture.temp.path().join("global-ignore");
    fs::write(&excludes, b".ignored-name\n").unwrap();
    let config = fixture.temp.path().join("global-config");
    fs::write(
        &config,
        format!(
            "[core]\n\thooksPath = {}\n\texcludesFile = {}\n",
            malicious.display(),
            excludes.display()
        ),
    )
    .unwrap();
    let environment = EnvGuard::set(&[
        ("GIT_CONFIG_GLOBAL", config.to_str().unwrap()),
        ("GIT_DIR", marker.to_str().unwrap()),
        ("GIT_WORK_TREE", fixture.temp.path().to_str().unwrap()),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "core.hooksPath"),
        ("GIT_CONFIG_VALUE_0", malicious.to_str().unwrap()),
        ("GIT_AUTHOR_NAME", "Injected Author"),
    ]);
    let export = fixture.temp.path().join("git-export");
    context.export_git(&export).unwrap();
    drop(environment);
    assert!(!marker.exists());
    assert!(export.join(".ignored-name").is_file());
    assert!(!export.join(".ntv").exists());
    let output = std::process::Command::new("git")
        .args(["ls-files", "--error-unmatch", ".ignored-name"])
        .current_dir(&export)
        .output()
        .unwrap();
    assert!(output.status.success());
}
