//! `ntv work run`: start one command with only its work directory (and a
//! private temporary directory) writable, a small read-only system allowlist,
//! and NTV's history, data and other project directories out of reach. The
//! sandbox is Landlock, applied in the child just before exec; the parent
//! stays unconfined and waits. Anything that cannot be applied fully refuses
//! the run: there is no weaker fallback.
use crate::landlock::{self, Ruleset};
use crate::sandbox_paths::Allowlist;
use crate::sandbox_system::{DEVICES, SYSTEM_READ, resolve_program};
use crate::{Error, Result};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub use crate::sandbox_paths::Protected;

pub struct RunRequest<'a> {
    pub work: &'a Path,
    pub read: &'a [PathBuf],
    pub write: &'a [PathBuf],
    pub program: &'a OsStr,
    pub args: &'a [OsString],
    /// Where a relative command path is resolved (the caller's directory).
    pub cwd: &'a Path,
    /// Send the command's standard output to standard error (JSON mode keeps
    /// standard output for the one result object).
    pub stdout_to_stderr: bool,
    /// The work's run lock (`hold_work`), kept open in the command too.
    pub lock: std::os::fd::RawFd,
    /// With `--mcp`: called with the private TMPDIR once the relay copy is
    /// in place and before the command starts; it binds the broker socket
    /// (`mcp_channel::socket_path`) and starts serving.
    pub broker: Option<BrokerStart<'a>>,
}

pub type BrokerStart<'a> = &'a dyn Fn(&Path) -> Result<()>;

#[derive(Debug, serde::Serialize)]
pub struct RunReport {
    pub mechanism: &'static str,
    pub abi: i64,
    pub exit_code: i32,
    pub signal: Option<i32>,
    pub readable: Vec<PathBuf>,
    pub writable: Vec<PathBuf>,
    pub network: &'static str,
    /// Processes the command left running, stopped once it exited.
    pub stopped_processes: usize,
    /// A private temporary directory that could not be removed afterwards.
    pub temporary_left: Option<PathBuf>,
}

/// A process with a terminal could push keystrokes into it (TIOCSTI) that
/// the shell runs after the command ends, outside the sandbox. A terminal
/// counts if any standard stream is one or a controlling terminal exists.
fn refuse_terminal_injection() -> Result<()> {
    #[cfg(debug_assertions)]
    let simulated = std::env::var("NTV_TEST_LEGACY_TIOCSTI").ok();
    #[cfg(not(debug_assertions))]
    let simulated: Option<String> = None;
    let setting = simulated.unwrap_or_else(|| {
        std::fs::read_to_string("/proc/sys/dev/tty/legacy_tiocsti").unwrap_or_default()
    });
    if setting.trim() == "0" {
        return Ok(());
    }
    // SAFETY: isatty inspects descriptors; the /dev/tty probe is closed at once.
    let terminal = (0..3).any(|fd| unsafe { libc::isatty(fd) } == 1)
        || unsafe {
            let fd = libc::open(
                c"/dev/tty".as_ptr(),
                libc::O_RDONLY | libc::O_NOCTTY | libc::O_CLOEXEC,
            );
            if fd >= 0 {
                libc::close(fd);
            }
            fd >= 0
        };
    if !terminal {
        return Ok(());
    }
    Err(Error::SandboxUnavailable(
        "this kernel lets programs type into the terminal (dev.tty.legacy_tiocsti); \
         set it to 0, or run without a terminal"
            .into(),
    ))
}

fn allowlist(request: &RunRequest<'_>, protected: Protected) -> Result<(Allowlist, PathBuf)> {
    let mut list = Allowlist::new(protected, request.work)?;
    for dir in SYSTEM_READ.iter().map(Path::new).filter(|p| p.exists()) {
        let access = if dir == Path::new("/proc") {
            landlock::READ_FILE | landlock::READ_DIR
        } else {
            landlock::READ
        };
        list.allow(
            dir,
            access,
            &format!("the system directory {}", dir.display()),
        )?;
    }
    let device = landlock::READ_FILE
        | landlock::WRITE_FILE
        | landlock::READ_DIR
        | landlock::IOCTL_DEV
        | landlock::TRUNCATE;
    for node in DEVICES.iter().map(Path::new).filter(|p| p.exists()) {
        list.allow(node, device, &format!("the device {}", node.display()))?;
    }
    // Name resolution often reads a resolver file linked from /etc.
    if let Ok(target) = std::fs::canonicalize("/etc/resolv.conf") {
        list.allow_caller(&target, landlock::READ_FILE, "the resolver configuration")?;
    }
    let program = resolve_program(request.program, request.cwd)?;
    list.allow_caller(
        &program,
        landlock::READ_FILE | landlock::EXECUTE,
        "the command",
    )?;
    for path in request.read {
        list.allow_caller(path, landlock::READ, &format!("--read {}", path.display()))?;
    }
    for path in request.write {
        list.allow_caller(
            path,
            landlock::ALL_FS,
            &format!("--write {}", path.display()),
        )?;
    }
    list.check_standard_streams()?;
    list.check_work_links()?;
    list.inventory()?;
    Ok((list, program))
}

/// A new private directory for the command's TMPDIR, created only after its
/// parent passed the protected-location check, with mode exactly 0700.
fn private_temporary(list: &Allowlist) -> Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let parent = list.check_temporary_parent(&std::env::temp_dir())?;
    let path = parent.join(format!("ntv-run-{}", uuid::Uuid::new_v4().simple()));
    // Created 0700 (less after umask), then exactly 0700; removed on failure.
    std::fs::DirBuilder::new().mode(0o700).create(&path)?;
    if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)) {
        let _ = std::fs::remove_dir(&path);
        return Err(e.into());
    }
    Ok(path)
}

/// Run the command confined, wait for it and everything it started, and
/// report how it ended.
pub fn run(request: &RunRequest<'_>, protected: Protected) -> Result<RunReport> {
    refuse_terminal_injection()?;
    let mut ruleset = Ruleset::new()?;
    let (mut list, program) = allowlist(request, protected)?;
    let temporary = private_temporary(&list)?;
    let report = list
        .allow(
            &temporary,
            landlock::ALL_FS,
            "the temporary directory (TMPDIR)",
        )
        .and_then(|()| match request.broker {
            Some(start) => {
                crate::mcp_channel::install_relay(&temporary).and_then(|()| start(&temporary))
            }
            None => Ok(()),
        })
        .and_then(|()| confined(request, list, &program, &mut ruleset, &temporary));
    let left = std::fs::remove_dir_all(&temporary).err().map(|_| temporary);
    // A failure still reports a private temporary directory left behind.
    let report = match (report, &left) {
        (Err(e), Some(path)) => Err(with_leftover(e, path)),
        (report, _) => report,
    };
    report.map(|mut r| {
        r.temporary_left = left;
        r
    })
}

fn confined(
    request: &RunRequest<'_>,
    list: Allowlist,
    program: &Path,
    ruleset: &mut Ruleset,
    temporary: &Path,
) -> Result<RunReport> {
    let grants = list.into_parts();
    let (mut readable, mut writable) = (Vec::new(), Vec::new());
    for grant in &grants {
        ruleset.allow(&grant.fd, grant.access)?;
        // Reported by capability: a grant can be in both lists.
        for (right, list) in [
            (landlock::READ_FILE, &mut readable),
            (landlock::WRITE_FILE, &mut writable),
        ] {
            if grant.access & right != 0 && !list.contains(&grant.path) {
                list.push(grant.path.clone());
            }
        }
    }
    let ended =
        crate::sandbox_process::spawn_and_wait(request, program, ruleset.raw(), temporary, grants)?;
    Ok(RunReport {
        mechanism: "landlock",
        abi: ruleset.abi,
        exit_code: ended.exit_code,
        signal: ended.signal,
        readable,
        writable,
        network: "allowed",
        stopped_processes: ended.stopped,
        temporary_left: None,
    })
}

fn with_leftover(error: Error, path: &Path) -> Error {
    let note = format!(
        " (its temporary directory could not be removed: {})",
        path.display()
    );
    match error {
        Error::RanNotSaved(s, _) => Error::RanNotSaved(s + &note, Some(path.to_owned())),
        Error::SandboxCleanup(s, _) => Error::SandboxCleanup(s + &note, Some(path.to_owned())),
        Error::SandboxUnavailable(s) => Error::SandboxUnavailable(s + &note),
        Error::SandboxPath(s) => Error::SandboxPath(s + &note),
        other => other,
    }
}

/// One run per work at a time: an exclusive lock on the work directory, held
/// by the caller from before the command starts until after any save, so a
/// run never saves another run's live edits. A second run gets `BUSY`.
pub fn hold_work(work: &Path) -> Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(work.as_os_str().as_bytes())
        .map_err(|_| Error::SandboxPath("the work directory is not a usable path".into()))?;
    // SAFETY: a NUL-terminated path; the descriptor is owned below.
    let fd = unsafe {
        libc::open(
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: a new descriptor owned here.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: flock on an open descriptor.
    if unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = std::io::Error::last_os_error();
        return Err(match error.raw_os_error() {
            Some(libc::EWOULDBLOCK) => Error::Busy,
            _ => error.into(),
        });
    }
    Ok(fd)
}

/// Opens `/dev/null` on any closed standard descriptor (0, 1, 2), so that
/// later descriptors never take those numbers. Returns, per descriptor,
/// whether it now leads nowhere: it was closed, or it is `/dev/null` (the
/// Rust runtime already replaces closed standard streams with it).
pub fn fill_standard_streams() -> Result<[bool; 3]> {
    let mut closed = [false; 3];
    for fd in 0..3 {
        // SAFETY: F_GETFD only inspects the descriptor.
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } >= 0 {
            // SAFETY: fstat on an open descriptor into a zeroed struct.
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            let null = unsafe { libc::fstat(fd, &mut st) } == 0
                && st.st_mode & libc::S_IFMT == libc::S_IFCHR
                && st.st_rdev == libc::makedev(1, 3);
            closed[fd as usize] = null;
            continue;
        }
        closed[fd as usize] = true;
        // SAFETY: opening /dev/null; the lowest free number is the closed one.
        let opened = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDWR) };
        if opened != fd {
            return Err(Error::SandboxUnavailable(
                "a closed standard stream could not be filled".into(),
            ));
        }
    }
    Ok(closed)
}
