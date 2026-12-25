//! Starting the confined command and ending the run: the parent is a child
//! subreaper, so everything the command starts stays its descendant even
//! after re-parenting or `setsid`. When the command exits, anything it left
//! running is stopped (SIGTERM, then SIGKILL after a grace period) and reaped
//! before NTV checks or saves the work directory.
use crate::landlock;
use crate::sandbox::RunRequest;
use crate::sandbox_paths::Grant;
use crate::{Error, Result};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Ended {
    pub exit_code: i32,
    pub signal: Option<i32>,
    pub stopped: usize,
}

const GRACE: Duration = Duration::from_secs(2);

fn os_error(what: &str) -> Error {
    Error::SandboxUnavailable(format!("{what}: {}", std::io::Error::last_os_error()))
}

/// Ignore SIGINT/SIGQUIT while the command runs (a terminal sends them to
/// the command too); the child restores the defaults before exec.
struct IgnoreInterrupts(libc::sighandler_t, libc::sighandler_t);
impl IgnoreInterrupts {
    fn new() -> Result<Self> {
        // SAFETY: replacing dispositions with SIG_IGN; restored on drop.
        let int = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
        if int == libc::SIG_ERR {
            return Err(os_error("cannot set up interrupt handling"));
        }
        let quit = unsafe { libc::signal(libc::SIGQUIT, libc::SIG_IGN) };
        if quit == libc::SIG_ERR {
            unsafe { libc::signal(libc::SIGINT, int) };
            return Err(os_error("cannot set up interrupt handling"));
        }
        Ok(Self(int, quit))
    }
}
impl Drop for IgnoreInterrupts {
    fn drop(&mut self) {
        // SAFETY: restoring dispositions returned by signal() in new().
        unsafe {
            libc::signal(libc::SIGINT, self.0);
            libc::signal(libc::SIGQUIT, self.1);
        }
    }
}

/// SIGCHLD at its default disposition while the command runs.
struct DefaultChildSignal(libc::sighandler_t);
impl DefaultChildSignal {
    fn new() -> Result<Self> {
        // SAFETY: setting a default disposition; restored on drop.
        let old = unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) };
        if old == libc::SIG_ERR {
            return Err(os_error("cannot set up child process handling"));
        }
        Ok(Self(old))
    }
}
impl Drop for DefaultChildSignal {
    fn drop(&mut self) {
        // SAFETY: restoring the disposition returned in new().
        unsafe { libc::signal(libc::SIGCHLD, self.0) };
    }
}

/// Process IDs whose parent is this process (still unreaped children, so
/// their IDs cannot be reused before this process reaps them).
fn children() -> Vec<libc::pid_t> {
    let me = std::process::id().to_string();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str()?.parse::<libc::pid_t>().ok())
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                // pid (comm) state ppid ...; comm may contain spaces/parens.
                stat.rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().nth(1).map(|p| p == me))
                    .unwrap_or(false)
            })
        })
        .collect()
}

/// Stop and reap everything left over; returns how many processes ended.
/// Fails (so nothing is saved) if something survives SIGKILL for long.
fn stop_leftovers() -> Result<usize> {
    #[cfg(debug_assertions)]
    if std::env::var_os("NTV_TEST_CLEANUP_FAIL").is_some() {
        return Err(Error::SandboxCleanup(
            "cleanup was made to fail (test)".into(),
            None,
        ));
    }
    let start = Instant::now();
    let mut reaped = 0;
    loop {
        let mut status = 0;
        // SAFETY: non-blocking reap of any child.
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid > 0 {
            reaped += 1;
            continue;
        }
        if pid < 0 {
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::ECHILD) => return Ok(reaped), // nothing left
                Some(libc::EINTR) => continue,
                _ => {
                    return Err(Error::SandboxCleanup(
                        format!(
                            "waiting for the processes it left failed: {}",
                            std::io::Error::last_os_error()
                        ),
                        None,
                    ));
                }
            }
        }
        if start.elapsed() > GRACE * 5 {
            return Err(Error::SandboxCleanup(
                "processes it left running could not be stopped and may still run (sandboxed)"
                    .into(),
                None,
            ));
        }
        let signal = if start.elapsed() < GRACE {
            libc::SIGTERM
        } else {
            libc::SIGKILL
        };
        for child in children() {
            // SAFETY: an unreaped child of this process; its ID is not reused.
            unsafe { libc::kill(child, signal) };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn spawn_and_wait(
    request: &RunRequest<'_>,
    program: &Path,
    ruleset: RawFd,
    temporary: &Path,
    grants: Vec<Grant>,
) -> Result<Ended> {
    // SAFETY: a process attribute of NTV itself, checked.
    if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } != 0 {
        return Err(os_error("cannot keep track of the command's processes"));
    }
    // The lock's number in the command, taken before the spawn so nothing
    // else (such as the spawn's own error channel) can occupy it.
    // SAFETY: duplicating an open descriptor; the result is owned below.
    let reserved = unsafe { libc::fcntl(request.lock, libc::F_DUPFD_CLOEXEC, landlock::LOCK_FD) };
    if reserved < 0 {
        return Err(os_error("cannot pass the work's lock to the command"));
    }
    // SAFETY: a new descriptor owned here.
    let reserved = unsafe { std::os::fd::OwnedFd::from_raw_fd(reserved) };
    let mut command = Command::new(program);
    command
        .arg0(request.program)
        .args(request.args)
        .current_dir(request.work)
        .env("TMPDIR", temporary);
    if request.broker.is_some() {
        // The relay copy (mcp_channel::install_relay) first on PATH.
        let mut path = std::ffi::OsString::from(temporary.join("bin"));
        if let Some(old) = std::env::var_os("PATH").filter(|p| !p.is_empty()) {
            path.push(":");
            path.push(old);
        }
        command.env("PATH", path);
    }
    if request.stdout_to_stderr {
        command.stdout(Stdio::from(std::io::stderr().as_fd().try_clone_to_owned()?));
    }
    // SAFETY: the closure makes only async-signal-safe system calls.
    unsafe {
        let (lock, parent) = (reserved.as_raw_fd(), std::process::id() as libc::pid_t);
        command.pre_exec(move || landlock::enforce_in_child(ruleset, lock, parent));
    }
    let _ignore = IgnoreInterrupts::new()?;
    // An inherited ignored SIGCHLD would make the kernel reap children
    // itself, hiding them from the waits below; default it for the run.
    let _children = DefaultChildSignal::new()?;
    let mut child = command.spawn().map_err(|e| {
        Error::SandboxUnavailable(format!("the command could not start confined: {e}"))
    })?;
    drop(grants);
    // Whatever the direct wait reports, stop and reap the rest first.
    let status = child.wait();
    #[cfg(debug_assertions)]
    let status = match std::env::var_os("NTV_TEST_WAIT_FAIL") {
        Some(_) => status.and(Err(std::io::Error::other("simulated wait failure"))),
        None => status,
    };
    let stopped = stop_leftovers()?;
    // The command started: whatever failed now, its effects may stay.
    let status = status.map_err(|e| {
        Error::RanNotSaved(
            format!("The command started, but waiting for it failed: {e}."),
            None,
        )
    })?;
    let (exit_code, signal) = match (status.code(), status.signal()) {
        (Some(code), _) => (code, None),
        (None, Some(sig)) => (128 + sig, Some(sig)),
        (None, None) => (1, None),
    };
    Ok(Ended {
        exit_code,
        signal,
        stopped,
    })
}
