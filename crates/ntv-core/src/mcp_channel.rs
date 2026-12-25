//! The `ntv work run --mcp` broker socket: a Unix stream socket the
//! unconfined NTV process binds in the run's private TMPDIR
//! (`TMPDIR/bin/mcp.sock`, beside the relay copy of `ntv`), which only that
//! run's sandbox may reach. A connection is served only if its peer is a
//! live process of this run (a descendant of this NTV process, which is the
//! subreaper of everything the run starts) with the same user ID.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

pub const SOCKET_NAME: &str = "mcp.sock";

/// Where NTV binds the broker for a run with this private TMPDIR.
pub fn socket_path(temporary: &Path) -> PathBuf {
    temporary.join("bin").join(SOCKET_NAME)
}

/// With `--mcp`: a copy of this program at TMPDIR/bin/ntv, which the run
/// finds first on PATH, so `ntv mcp --connect` runs inside although NTV's own
/// install may lie in a protected data location. The copy holds no
/// authority; the broker socket beside it is the only route to the tools.
pub(crate) fn install_relay(temporary: &Path) -> crate::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let bin = temporary.join("bin");
    std::fs::DirBuilder::new().mode(0o700).create(&bin)?;
    let copy = bin.join("ntv");
    std::fs::copy("/proc/self/exe", &copy)?;
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Inside the run: the broker socket beside this executable (the relay copy
/// found first on PATH), whatever environment the MCP client passed on.
pub fn relay_socket() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("this program has no directory"))?;
    Ok(dir.join(SOCKET_NAME))
}

fn peer_option<T>(fd: RawFd, option: libc::c_int) -> Option<T> {
    // SAFETY: plain C structs/ints for which all-zero bytes are valid.
    let mut value: T = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<T>() as libc::socklen_t;
    // SAFETY: reads a fixed-size option into a zeroed local of that size.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            option,
            (&mut value as *mut T).cast(),
            &mut size,
        )
    };
    (rc == 0 && size as usize == std::mem::size_of::<T>()).then_some(value)
}

/// The parent process ID from `/proc/PID/stat` (the command name may hold
/// spaces and parentheses, so read after the last `)`).
fn parent_of(pid: libc::pid_t) -> Option<libc::pid_t> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Steps followed up the parent chain before giving up (refused).
const MAX_DEPTH: usize = 4096;

/// True if the peer of the connected socket `fd` is a live descendant of
/// this process with this process's user ID. Fails closed: an unreadable
/// chain, a peer that is gone, or no process descriptor refuses it.
pub fn peer_in_run(fd: RawFd) -> bool {
    let Some(credentials) = peer_option::<libc::ucred>(fd, libc::SO_PEERCRED) else {
        return false;
    };
    // SAFETY: getuid has no preconditions.
    if credentials.uid != unsafe { libc::getuid() } {
        return false;
    }
    // A descriptor for the very process that connected: if it is still
    // alive after the walk, its process ID was not reused meanwhile.
    let raw = match peer_option::<libc::c_int>(fd, libc::SO_PEERPIDFD) {
        Some(raw) if raw >= 0 => raw,
        _ => return false,
    };
    // SAFETY: the kernel returned a new descriptor we now own.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    let me = std::process::id() as libc::pid_t;
    let mut pid = credentials.pid;
    let mut descendant = false;
    for _ in 0..MAX_DEPTH {
        if pid <= 1 || pid == me {
            break;
        }
        match parent_of(pid) {
            Some(parent) if parent == me => {
                descendant = true;
                break;
            }
            Some(parent) => pid = parent,
            None => break,
        }
    }
    // SAFETY: signal 0 on a process descriptor only checks it is alive.
    let alive = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            pidfd.as_raw_fd(),
            0,
            std::ptr::null::<libc::siginfo_t>(),
            0u32,
        )
    } == 0;
    descendant && alive
}

/// The link NTV itself writes for `view` now: its project and view with the
/// stored view version, serialized as NTV writes it. Read from the store's
/// project and view records only (under the store lock), never from the
/// work's `.ntv`, which the run can write.
pub fn expected_link(store: &Path, view: uuid::Uuid) -> crate::Result<Vec<u8>> {
    let store = crate::store::Store::new(store.to_path_buf());
    let _lock = store.lock()?;
    let project = store.project()?;
    let record = store.view(view)?;
    if record.project_id != project.id {
        return Err(crate::Error::InvalidLocator);
    }
    let expected = crate::model::Locator {
        format: crate::model::FORMAT_VERSION,
        project_id: project.id,
        view_id: record.id,
        view_version: record.version,
        store_path: None,
    };
    Ok(serde_json::to_vec_pretty(&expected)?)
}

/// The exact bytes of `directory/.ntv` if it is a regular file, opened
/// without following a symbolic link.
pub fn read_link_file(directory: &Path) -> Option<Vec<u8>> {
    crate::fsutil::read_regular_no_follow(directory, Path::new(".ntv")).ok()
}

/// Wake anything blocked on `fd` (accept and reads fail or end, writes fail).
pub fn shut_down(fd: RawFd) {
    // SAFETY: shutdown on a descriptor; failure (already closed) is harmless.
    unsafe { libc::shutdown(fd, libc::SHUT_RDWR) };
}
