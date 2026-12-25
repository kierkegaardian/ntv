//! `ntv save --attach FILE`: evidence read at save time and recorded on the
//! save's operation. A file inside this directory is tied to its project
//! path and governed by that path's read permission; one outside it (owner
//! only) is visible to the owner only. Work directories may attach only
//! their own files, read without following links.
use super::*;
use crate::evidence::{
    MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_ATTACHMENTS_BYTES, Pending, label,
};
use crate::model::{Attachment, CheckResult, Evidence};
use crate::setup_paths::lexical;

/// What a save records besides its files.
#[derive(Debug, Default, Clone)]
pub struct SaveEvidence {
    /// Save only these files or folders; empty: every change.
    pub paths: Vec<String>,
    /// Files to attach: absolute, or relative to this directory's root.
    pub files: Vec<PathBuf>,
    pub check: Option<CheckResult>,
    pub client: Option<String>,
    pub program: Option<String>,
}

fn too_large() -> Error {
    Error::Message(format!(
        "attachments are limited to {MAX_ATTACHMENTS} files, {} MiB each and {} MiB per save",
        MAX_ATTACHMENT_BYTES >> 20,
        MAX_ATTACHMENTS_BYTES >> 20
    ))
}

/// What is attached is in the history, and goes where that goes.
fn private(name: &str, hint: &str) -> Error {
    Error::Message(format!(
        "{name} is private, so it cannot be attached: everybody who has the project would get it. Nothing was saved.{hint}"
    ))
}

impl Context {
    /// Save with evidence. Without evidence this is exactly `save`.
    /// Returns the save and the names of the attached files.
    pub fn save_with(
        &mut self,
        intent: &str,
        evidence: SaveEvidence,
    ) -> Result<(SaveResult, Vec<String>)> {
        self.authorize_command("save")?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        if evidence.check.is_some() && evidence.files.is_empty() {
            return Err(Error::Message(
                "a check result needs its evidence: add --attach FILE".into(),
            ));
        }
        let pending = self.read_evidence(&evidence)?;
        let names: Vec<String> = pending
            .evidence
            .attachments
            .iter()
            .map(|a| a.name.clone())
            .collect();
        *self.store.pending_evidence.borrow_mut() = Some(pending);
        if !names.is_empty() {
            // Part of the recorded result, so a replay shows it too.
            *self.store.request_data.borrow_mut() = Some(serde_json::json!({"attachments":names}));
        }
        let result = self.save_locked(intent, &evidence.paths);
        // Never carried into a later operation, whatever happened.
        self.store.pending_evidence.borrow_mut().take();
        Ok((result?, names))
    }

    fn read_evidence(&self, evidence: &SaveEvidence) -> Result<Pending> {
        if evidence.files.len() > MAX_ATTACHMENTS {
            return Err(too_large());
        }
        let mut attachments = Vec::new();
        let mut blobs = Vec::new();
        let mut total = 0_u64;
        for file in &evidence.files {
            let limit = MAX_ATTACHMENT_BYTES.min(MAX_ATTACHMENTS_BYTES - total);
            let (name, path, bytes) = self.read_attachment(file, limit)?;
            total += bytes.len() as u64;
            if attachments.iter().any(|a: &Attachment| a.name == name) {
                return Err(Error::Message(format!(
                    "`{name}` is attached twice; attach each file once"
                )));
            }
            let blob = blake3::hash(&bytes).to_hex().to_string();
            attachments.push(Attachment {
                name,
                path,
                blob: blob.clone(),
                size: bytes.len() as u64,
            });
            blobs.push((blob, bytes));
        }
        Ok(Pending {
            evidence: Evidence {
                attachments,
                check: evidence.check,
                client: evidence.client.as_deref().and_then(label),
                program: evidence.program.as_deref().and_then(label),
                review: None,
            },
            blobs,
        })
    }

    /// (name, tied project path, bytes) of one file to attach, at most
    /// `limit` bytes. No link is followed in any part of the path.
    fn read_attachment(
        &self,
        file: &Path,
        limit: u64,
    ) -> Result<(String, Option<String>, Vec<u8>)> {
        let absolute = lexical(&self.root, file);
        // The directory as the caller names it, or its real location.
        let real_root = fs::canonicalize(&self.root)?;
        let inside = absolute
            .strip_prefix(&self.root)
            .or_else(|_| absolute.strip_prefix(&real_root))
            .ok();
        if let Some(inside) = inside {
            let path = normalize_relative(inside, false)?;
            if !crate::evidence::valid_name(&path, true) {
                return Err(Error::UnsafePath(path));
            }
            if !self.is_owner() {
                let policy = self.view_policy()?;
                let principal = &self.view.principal;
                if !allowed(&policy, &self.project.owner, principal, &path, Access::Read)
                    || !allowed(
                        &policy,
                        &self.project.owner,
                        principal,
                        &path,
                        Access::Write,
                    )
                {
                    return Err(Error::Unavailable);
                }
            }
            let bytes = bounded(&self.root, Path::new(&path), limit)?;
            if self.is_private(&absolute, Some(&path), &bytes)? {
                return Err(private(
                    &path,
                    " If it belongs in the project, its owner says so once: ntv private PATH --remove",
                ));
            }
            return Ok((path.clone(), Some(path), bytes));
        }
        // Outside this directory: the owner's own files only. Work views
        // (and tool calls made for them) never read outside their directory.
        if !self.is_owner() {
            return Err(Error::Message(
                "attach files from inside this work directory".into(),
            ));
        }
        // Never history itself. With no link followed, the lexical path is
        // the file's real location.
        if absolute.starts_with(&self.store.root)
            || absolute.starts_with(fs::canonicalize(&self.store.root)?)
        {
            return Err(Error::StoreInsideView);
        }
        let name = absolute
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::UnsafePath(file.display().to_string()))?
            .to_owned();
        if !crate::evidence::valid_name(&name, false) {
            return Err(Error::UnsafePath(file.display().to_string()));
        }
        let relative = absolute
            .strip_prefix("/")
            .map_err(|_| Error::UnsafePath(file.display().to_string()))?;
        let bytes = bounded(Path::new("/"), relative, limit)?;
        if self.is_private(&absolute, None, &bytes)? {
            return Err(private(&name, ""));
        }
        Ok((name, None, bytes))
    }

    /// Whether this view may see an attachment: its project path's read
    /// permission, or the owner alone when it has none.
    pub(super) fn attachment_visible(&self, policy: &Policy, a: &Attachment) -> bool {
        match &a.path {
            _ if self.is_owner() => true,
            Some(path) => allowed(
                policy,
                &self.project.owner,
                &self.view.principal,
                path,
                Access::Read,
            ),
            None => false,
        }
    }
}

/// The regular file `relative` below `root`, opened without following links
/// in any part, read only if it has at most `limit` bytes and unchanged
/// while read.
fn bounded(root: &Path, relative: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = crate::streaming::open(root, relative)?;
    let before = file.metadata()?;
    if before.len() > limit {
        return Err(too_large());
    }
    // Test hook (debug builds): the name disappears after opening.
    #[cfg(debug_assertions)]
    if std::env::var_os("NTV_TEST_ATTACH_UNLINK").is_some() {
        fs::remove_file(root.join(relative))?;
    }
    // Test hook (debug builds): another file takes the name after opening.
    #[cfg(debug_assertions)]
    if std::env::var_os("NTV_TEST_ATTACH_SWAP").is_some() {
        let path = root.join(relative);
        fs::rename(&path, path.with_extension("swapped"))?;
        fs::write(&path, b"replacement")?;
    }
    // Test hook (debug builds): the file grows after it was measured.
    #[cfg(debug_assertions)]
    if std::env::var_os("NTV_TEST_ATTACH_GROW").is_some() {
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(root.join(relative))?
            .write_all(&[b'+'; 4096])?;
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&file).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(too_large());
    }
    // Unchanged, and still the file at that name.
    let named = match fs::symlink_metadata(root.join(relative)) {
        Ok(m) => m,
        // The name no longer resolves: changed while read.
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Err(Error::StaleView);
        }
        Err(e) => return Err(e.into()),
    };
    if crate::streaming::stamp(&before) != crate::streaming::stamp(&file.metadata()?)
        || crate::streaming::stamp(&before) != crate::streaming::stamp(&named)
    {
        return Err(Error::StaleView);
    }
    Ok(bytes)
}
