//! Checks for what Landlock cannot see: files already open on the standard
//! streams, hard links that make protected content reachable under an allowed
//! name, and where the private temporary directory may be created.
use crate::sandbox_paths::{Allowlist, identity_chain, refusal};
use crate::{Error, Result};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const STREAMS: [&str; 3] = ["standard input", "standard output", "standard error"];

impl Allowlist {
    /// Landlock does not restrict descriptors opened before the sandbox, so
    /// a file or directory given as stdin/stdout/stderr must pass the same
    /// check as an allowed path. Pipes, terminals and sockets are not files
    /// in any tree and pass.
    pub fn check_standard_streams(&self) -> Result<()> {
        for (fd, name) in STREAMS.iter().enumerate() {
            // SAFETY: fstat on a descriptor number into a zeroed struct.
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstat(fd as i32, &mut st) } != 0 {
                continue; // closed: nothing is inherited
            }
            let kind = st.st_mode & libc::S_IFMT;
            if kind != libc::S_IFREG && kind != libc::S_IFDIR {
                continue;
            }
            let link = std::fs::read_link(format!("/proc/self/fd/{fd}"))?;
            let shown = link.to_string_lossy();
            if kind == libc::S_IFREG && st.st_nlink == 0 && shown.ends_with(" (deleted)") {
                continue; // an anonymous file (a shell here-document, say)
            }
            if kind == libc::S_IFREG && st.st_nlink > 1 {
                return Err(Error::SandboxPath(format!(
                    "{name} is a file with several hard links; NTV cannot tell whether it is shared with protected files"
                )));
            }
            let id = (st.st_dev, st.st_ino);
            if link.starts_with(&self.work) {
                continue;
            }
            let mut ids = vec![id];
            ids.extend(link.parent().map(identity_chain).unwrap_or_default());
            if self.conflicts(&link, id, &ids)? {
                return Err(refusal(name));
            }
        }
        Ok(())
    }

    /// A hard link placed in the work directory before the run would make a
    /// protected file readable and writable under an allowed name; NTV never
    /// creates one there, so any regular file with several links refuses.
    pub fn check_work_links(&self) -> Result<()> {
        for entry in walkdir::WalkDir::new(&self.work).follow_links(false) {
            let entry = entry
                .map_err(|e| Error::SandboxPath(format!("cannot check the work directory: {e}")))?;
            let meta = entry
                .metadata()
                .map_err(|e| Error::SandboxPath(e.to_string()))?;
            if meta.file_type().is_file() && meta.nlink() > 1 {
                let relative = entry
                    .path()
                    .strip_prefix(&self.work)
                    .unwrap_or(entry.path());
                return Err(Error::SandboxPath(format!(
                    "the work directory holds a file with several hard links ({}); remove the extra link first",
                    relative.display()
                )));
            }
        }
        Ok(())
    }

    /// The parent for the private temporary directory must not be inside a
    /// protected location; it is checked before anything is created there.
    pub fn check_temporary_parent(&self, parent: &Path) -> Result<PathBuf> {
        let real = std::fs::canonicalize(parent).map_err(|e| {
            Error::SandboxPath(format!(
                "the temporary directory {} is unusable: {e}",
                parent.display()
            ))
        })?;
        let id = std::fs::metadata(&real).map(|m| (m.dev(), m.ino()))?;
        let ids = identity_chain(&real);
        let inside = self.inside_protected(&real, id, &ids)?;
        if inside || real.starts_with(&self.work) {
            return Err(refusal("the temporary directory (TMPDIR)"));
        }
        Ok(real)
    }
}
