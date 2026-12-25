//! What every sandboxed command may use by default, how the command is found,
//! and how other NTV projects are recognized on disk.
use crate::{Error, Result};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// System directories readable by default (when present).
/// Root-managed by the system; /opt is left out (it often holds
/// user-writable folders), grant parts of it with --read.
pub const SYSTEM_READ: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/etc", "/proc",
];
/// Device nodes usable by default: read, write and terminal control. Not
/// `/dev/pts`: that would open the user's other terminals. The command keeps
/// the terminal it was given (inherited descriptors and `/dev/tty`); new
/// pseudo-terminals it creates are reachable only through their master
/// (`TIOCGPTPEER`), not by name.
pub const DEVICES: &[&str] = &[
    "/dev/null",
    "/dev/zero",
    "/dev/full",
    "/dev/random",
    "/dev/urandom",
    "/dev/tty",
    "/dev/ptmx",
];

/// Locate `program` as the shell would: a name containing `/` is relative to
/// `cwd`; otherwise the first executable regular file on `PATH`.
pub fn resolve_program(program: &OsStr, cwd: &Path) -> Result<PathBuf> {
    let executable =
        |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0);
    if program.as_bytes().contains(&b'/') {
        let path = cwd.join(program);
        return executable(&path).then_some(path).ok_or_else(|| {
            Error::SandboxPath(format!(
                "{} is not an executable file",
                Path::new(program).display()
            ))
        });
    }
    let search = std::env::var_os("PATH").unwrap_or_default();
    // As the shell: relative entries (and an empty one, meaning ".") are
    // relative to the caller's directory.
    std::env::split_paths(&search)
        .map(|d| cwd.join(d))
        .map(|d| d.join(program))
        .find(|p| executable(p))
        .ok_or_else(|| {
            Error::SandboxPath(format!(
                "{} was not found on PATH",
                Path::new(program).display()
            ))
        })
}

/// Metadata of `path`, or `None` when it (or a parent) does not exist or a
/// parent is not a directory. Any other error fails closed.
pub(crate) fn probe(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(Error::SandboxPath(format!(
            "cannot check {}: {e}",
            path.display()
        ))),
    }
}

/// An NTV store (`project.json` with `objects/` and `manifests/`) or data
/// directory (`registry.json` with `registry.lock`), whatever its registry.
pub(crate) fn ntv_layout(dir: &Path) -> Result<bool> {
    Ok(store_layout(dir)? || data_layout(dir)?)
}

fn store_layout(dir: &Path) -> Result<bool> {
    let file = |n: &str| Ok::<_, Error>(probe(&dir.join(n))?.is_some_and(|m| m.is_file()));
    let folder = |n: &str| Ok::<_, Error>(probe(&dir.join(n))?.is_some_and(|m| m.is_dir()));
    Ok(file("project.json")? && folder("objects")? && folder("manifests")?)
}

/// A `.ntv` link (a project directory) or a store layout in `dir`.
fn store_or_view(dir: &Path) -> Result<bool> {
    Ok(probe(&dir.join(".ntv"))?.is_some_and(|m| !m.is_dir()) || store_layout(dir)?)
}

fn data_layout(dir: &Path) -> Result<bool> {
    Ok(
        probe(&dir.join("registry.json"))?.is_some_and(|m| m.is_file())
            && probe(&dir.join("registry.lock"))?.is_some(),
    )
}

/// Whether `real` or an ancestor is an NTV view (holds a `.ntv` link), store
/// or data directory.
pub(crate) fn inside_ntv(real: &Path) -> Result<bool> {
    for dir in real.ancestors() {
        if probe(&dir.join(".ntv"))?.is_some_and(|m| !m.is_dir()) || ntv_layout(dir)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether an ancestor of `work` other than its own data directory `data` is
/// an NTV view, store or data directory (another project enclosing it).
pub(crate) fn outside_ntv_except(work: &Path, data: &Path) -> Result<bool> {
    for dir in work.ancestors().skip(1) {
        // Its own data directory has a data layout; nothing else may be there.
        let other = if dir == data {
            store_or_view(dir)?
        } else {
            store_or_view(dir)? || data_layout(dir)?
        };
        if other {
            return Ok(true);
        }
    }
    Ok(false)
}
