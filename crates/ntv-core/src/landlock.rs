//! Landlock through direct system calls (no binding crate). The ruleset is
//! built in the parent, where failures are ordinary errors; the child only
//! enforces it between fork and exec (`enforce_in_child`).
use crate::{Error, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

pub const EXECUTE: u64 = 1 << 0;
pub const WRITE_FILE: u64 = 1 << 1;
pub const READ_FILE: u64 = 1 << 2;
pub const READ_DIR: u64 = 1 << 3;
pub const TRUNCATE: u64 = 1 << 14;
pub const IOCTL_DEV: u64 = 1 << 15;
/// Every filesystem right up to ABI 9 (bit 16 restricts connecting to
/// pathname UNIX sockets, which closes D-Bus/agent-socket routes out).
pub const ALL_FS: u64 = (1 << 17) - 1;
/// Rights that may be granted on a non-directory.
pub const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;
pub const READ: u64 = EXECUTE | READ_FILE | READ_DIR;
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
const SCOPE_SIGNAL: u64 = 1 << 1;
const CREATE_RULESET_VERSION: u32 = 1 << 0;
const RULE_PATH_BENEATH: libc::c_int = 1;
/// ABI 9 is the first that can refuse pathname UNIX socket connections;
/// without it a confined process could ask a session service to run code
/// outside the sandbox, so older kernels are refused, never used weaker.
pub const MINIMUM_ABI: i64 = 9;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

/// The kernel's highest Landlock ABI, or `None` when Landlock is missing or
/// disabled. Debug builds can simulate an older or absent kernel for tests.
pub fn abi() -> Option<i64> {
    #[cfg(debug_assertions)]
    if let Some(value) = std::env::var_os("NTV_TEST_LANDLOCK_ABI") {
        return value
            .to_str()
            .and_then(|v| v.parse().ok())
            .filter(|v| *v > 0);
    }
    // SAFETY: a null attribute with size 0 and the version flag only queries.
    let version = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<RulesetAttr>(),
            0usize,
            CREATE_RULESET_VERSION,
        )
    };
    (version > 0).then_some(version)
}

pub struct Ruleset {
    fd: OwnedFd,
    pub abi: i64,
}

fn unavailable(what: &str) -> Error {
    Error::SandboxUnavailable(format!("{what}: {}", std::io::Error::last_os_error()))
}

impl Ruleset {
    /// A ruleset handling every filesystem right and both IPC scopes; the
    /// network stays unrestricted.
    pub fn new() -> Result<Self> {
        let abi = match abi() {
            None => {
                return Err(Error::SandboxUnavailable(
                    "Landlock is not available in this kernel".into(),
                ));
            }
            Some(v) if v < MINIMUM_ABI => {
                return Err(Error::SandboxUnavailable(format!(
                    "this kernel's Landlock is version {v}; version {MINIMUM_ABI} or newer is needed"
                )));
            }
            Some(v) => v,
        };
        let attr = RulesetAttr {
            handled_access_fs: ALL_FS,
            handled_access_net: 0,
            scoped: SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL,
        };
        // SAFETY: attr is a valid, fully initialized struct of the given size.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &attr as *const RulesetAttr,
                std::mem::size_of::<RulesetAttr>(),
                0u32,
            )
        };
        if fd < 0 {
            return Err(unavailable("cannot create the Landlock ruleset"));
        }
        // SAFETY: the kernel returned a new descriptor (close-on-exec) we own.
        let fd = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
        Ok(Self { fd, abi })
    }

    /// Allow `access` beneath the object `target` refers to.
    pub fn allow(&mut self, target: &OwnedFd, access: u64) -> Result<()> {
        let attr = PathBeneathAttr {
            allowed_access: access,
            parent_fd: target.as_raw_fd(),
        };
        // SAFETY: attr is a valid packed path-beneath attribute.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_landlock_add_rule,
                self.fd.as_raw_fd(),
                RULE_PATH_BENEATH,
                &attr as *const PathBeneathAttr,
                0u32,
            )
        };
        if rc != 0 {
            return Err(unavailable("cannot add a Landlock rule"));
        }
        Ok(())
    }

    pub fn raw(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

/// Runs in the forked child before exec; only async-signal-safe calls.
/// Order: default SIGINT/SIGQUIT (the parent ignores them while waiting),
/// no new privileges, enforce the ruleset, then mark every inherited
/// descriptor above stderr close-on-exec so none crosses into the command.
/// Lowest descriptor number at which the command keeps the work's run lock
/// (the lock lasts while any of its processes keeps it open).
pub const LOCK_FD: RawFd = 250;

pub fn enforce_in_child(ruleset: RawFd, lock: RawFd, parent: libc::pid_t) -> std::io::Result<()> {
    // SAFETY: each call is a plain system call with valid arguments.
    unsafe {
        if libc::signal(libc::SIGINT, libc::SIG_DFL) == libc::SIG_ERR
            || libc::signal(libc::SIGQUIT, libc::SIG_DFL) == libc::SIG_ERR
        {
            return Err(std::io::Error::last_os_error());
        }
        // An inherited blocked mask would keep Ctrl-C from the command.
        let mut unblock: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut unblock);
        libc::sigaddset(&mut unblock, libc::SIGINT);
        libc::sigaddset(&mut unblock, libc::SIGQUIT);
        if libc::sigprocmask(libc::SIG_UNBLOCK, &unblock, std::ptr::null_mut()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // Stop with NTV if it dies; if it already has, do not start at all.
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
            || libc::getppid() != parent
        {
            return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
        }
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0u32) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // Every inherited descriptor above stderr is closed at exec except
        // the run lock, reserved by the parent at `lock` (>= LOCK_FD, so it
        // never collides with the standard streams or the spawn channel).
        let all = libc::syscall(
            libc::SYS_close_range,
            3u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        );
        if all != 0 || libc::fcntl(lock, libc::F_SETFD, 0) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}
