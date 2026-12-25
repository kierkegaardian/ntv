use super::*;
use std::{fs, path::PathBuf, process::Child};
fn gone(pid: u32) -> bool {
    !PathBuf::from(format!("/proc/{pid}")).exists()
}
fn await_file(path: &Path) -> u32 {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(s) = fs::read_to_string(path)
            && let Ok(pid) = s.trim().parse()
        {
            return pid;
        }
        assert!(Instant::now() < until, "missing {}", path.display());
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn await_gone(pids: &[u32]) {
    let until = Instant::now() + Duration::from_secs(5);
    while pids.iter().any(|p| !gone(*p)) {
        assert!(Instant::now() < until, "remaining {pids:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn supervisor_fixture() {
    let Some(root) = std::env::var_os("NTV_SUPERVISOR_FIXTURE") else {
        return;
    };
    let root = PathBuf::from(root);
    let mut c = Command::new("/bin/sh");
    c.args([
        "-c",
        "echo $$ > \"$1\"; sleep 30 & echo $! > \"$2\"; wait",
        "--",
    ])
    .arg(root.join("leader"))
    .arg(root.join("descendant"));
    let mut owned = crate::git_supervisor::spawn(c).unwrap();
    fs::write(root.join("supervisor"), owned.child.id().to_string()).unwrap();
    let _ = owned.child.wait();
}
fn parent(root: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "git_process::tests::supervisor_fixture",
            "--nocapture",
        ])
        .env("NTV_SUPERVISOR_FIXTURE", root)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}
#[test]
fn parent_signals_clean_owned_group_and_supervisor() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGKILL] {
        let temp = tempfile::tempdir().unwrap();
        let mut p = parent(temp.path());
        let supervisor = await_file(&temp.path().join("supervisor"));
        let leader = await_file(&temp.path().join("leader"));
        let descendant = await_file(&temp.path().join("descendant"));
        assert_eq!(unsafe { libc::kill(p.id() as i32, signal) }, 0);
        p.wait().unwrap();
        // This test runner adopts the supervisor before launch; it can reap the orphan.
        await_gone(&[leader, descendant]);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let mut status = 0;
            let reaped = unsafe { libc::waitpid(supervisor as i32, &mut status, libc::WNOHANG) };
            if reaped == supervisor as i32 || gone(supervisor) {
                break;
            }
            // PID 1 may briefly retain a dead supervisor; it cannot run or retain FDs.
            let state = fs::read_to_string(format!("/proc/{supervisor}/stat")).unwrap_or_default();
            if reaped < 0 && state.split_whitespace().nth(2) == Some("Z") {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
#[test]
fn timeout_reaps_a_hanging_child_and_its_descendant() {
    let temp = tempfile::tempdir().unwrap();
    let mut c = Command::new("/bin/sh");
    c.args([
        "-c",
        "echo $$ > \"$1\"; sleep 30 & echo $! > \"$2\"; wait",
        "--",
    ])
    .arg(temp.path().join("leader"))
    .arg(temp.path().join("descendant"));
    let start = Instant::now();
    assert!(matches!(
        run(c, None, false, Duration::from_millis(250)),
        Err(Error::GitTimeout)
    ));
    assert!(start.elapsed() < Duration::from_secs(3));
    await_gone(&[
        await_file(&temp.path().join("leader")),
        await_file(&temp.path().join("descendant")),
    ]);
}
#[test]
fn leader_exit_with_inherited_stdout_and_repeated_calls_are_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let mut c = Command::new("/bin/sh");
    c.args(["-c", "sleep 30 & echo $! > \"$1\"; exit 0", "--"])
        .arg(temp.path().join("descendant"));
    assert!(matches!(
        run(c, None, false, Duration::from_secs(2)),
        Ok(Output::Bytes(_))
    ));
    await_gone(&[await_file(&temp.path().join("descendant"))]);
    for _ in 0..4 {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "printf exact"]);
        assert!(
            matches!(run(c,None,false,Duration::from_secs(2)),Ok(Output::Bytes(bytes)) if bytes==b"exact")
        );
    }
    assert!(
        run(
            Command::new("/nonexistent-ntv-test-program"),
            None,
            false,
            Duration::from_secs(2)
        )
        .is_err()
    );
}
