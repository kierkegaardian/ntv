use super::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ContentChange {
    pub path: String,
    pub kind: String,
    pub patch: Option<String>,
    pub manual_reason: Option<String>,
    pub before_executable: Option<bool>,
    pub after_executable: Option<bool>,
    /// Recorded modes as octal text (format 5 saves; absent before).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_mode: Option<String>,
}

/// `0o644` as `"0644"`.
pub(super) fn octal(mode: Option<u32>) -> Option<String> {
    mode.map(|m| format!("{m:04o}"))
}

#[derive(Debug, Serialize)]
pub struct ConflictFile {
    pub path: String,
    pub bytes_base64: String,
    pub executable: Option<bool>,
    /// Recorded mode as octal text (format 5 saves; absent before).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConflictView {
    pub path: String,
    pub reason: String,
    pub resolved: bool,
    pub base: Vec<ConflictFile>,
    pub project: Vec<ConflictFile>,
    pub work: Vec<ConflictFile>,
}

impl Context {
    pub fn content_diff(&self, unsaved: bool, work: Option<&str>) -> Result<Vec<ContentChange>> {
        self.authorize_command("diff")?;
        if unsaved && work.is_some() {
            return Err(Error::Message(
                "choose unsaved changes or a named work comparison".into(),
            ));
        }
        let (before, after) = if unsaved {
            (
                self.current_projected_manifest()?,
                self.scan_view_readonly()?.manifest,
            )
        } else if let Some(name) = work {
            let s = self.visible_session(name)?;
            (
                self.store.snapshot_manifest(s.base_snapshot)?,
                self.store.snapshot_manifest(s.current_snapshot)?,
            )
        } else if self.view.kind == ViewKind::Work {
            let s = self.visible_session(
                self.view
                    .work_name
                    .as_deref()
                    .ok_or(Error::InvalidLocator)?,
            )?;
            (
                self.store.snapshot_manifest(s.base_snapshot)?,
                self.store.snapshot_manifest(s.current_snapshot)?,
            )
        } else {
            let current = self.store.snapshot(self.store.state()?.head)?;
            let before = match current.parent {
                Some(id) => {
                    self.check_restore_boundary(id, &[])?;
                    self.store.snapshot_manifest(id)?
                }
                None => Manifest {
                    format: FORMAT_VERSION,
                    entries: Vec::new(),
                },
            };
            (before, self.store.manifest(&current.manifest)?)
        };
        let policy = self.view_policy()?;
        let before = project(&before, &policy, &self.project.owner, &self.view.principal);
        let after = project(&after, &policy, &self.project.owner, &self.view.principal);
        let bm = entry_map(&before);
        let am = entry_map(&after);
        let local = if unsaved {
            Some(self.scan_view_readonly()?)
        } else {
            None
        };
        let mut result = Vec::new();
        for (path, kind) in classify_changes(&before, &after) {
            let sides = [bm.get(&path), am.get(&path)];
            let sizes = sides.map(|side| side.map_or(0, |e| e.1));
            let (patch, reason) = merge::text_patch(sizes, |side| match (sides[side], &local) {
                (None, _) => Ok(Vec::new()),
                (Some((blob, _, _, _)), Some(local)) if side == 1 => {
                    local.blobs.get(blob).ok_or(Error::StaleView)?.bytes(blob)
                }
                (Some((blob, _, _, _)), _) => self.store.blob(blob),
            })?;
            result.push(ContentChange {
                path: path.clone(),
                kind: kind.into(),
                patch,
                manual_reason: reason,
                before_executable: bm.get(&path).and_then(|e| e.2),
                after_executable: am.get(&path).and_then(|e| e.2),
                before_mode: octal(bm.get(&path).and_then(|e| e.3)),
                after_mode: octal(am.get(&path).and_then(|e| e.3)),
            });
        }
        Ok(result)
    }

    pub fn conflicts(&self, name: &str) -> Result<Vec<ConflictView>> {
        self.authorize_command("conflicts")?;
        let session = self.visible_session(name)?;
        if session.status != SessionStatus::Conflicted {
            return Ok(Vec::new());
        }
        let set: ConflictSet = self.store.read_json(format!("conflicts/{name}.json"))?;
        let policy = self.view_policy()?;
        let visible = |path: &str| {
            allowed(
                &policy,
                &self.project.owner,
                &self.view.principal,
                path,
                Access::Read,
            )
        };
        let files = |entries: Vec<ManifestEntry>| -> Result<Vec<ConflictFile>> {
            entries
                .into_iter()
                .filter(|e| visible(&e.path))
                .map(|e| {
                    Ok(ConflictFile {
                        path: e.path,
                        bytes_base64: base64::engine::general_purpose::STANDARD
                            .encode(self.store.blob(&e.blob)?),
                        executable: e.executable,
                        mode: octal(e.mode),
                    })
                })
                .collect()
        };
        set.conflicts
            .into_iter()
            .filter(|c| visible(&c.path))
            .map(|c| {
                Ok(ConflictView {
                    path: c.path,
                    reason: c.reason,
                    resolved: c.resolution.is_some(),
                    base: files(c.base_entries)?,
                    project: files(c.project_entries)?,
                    work: files(c.work_entries)?,
                })
            })
            .collect()
    }

    pub fn resolve_file(&self, name: &str, path: &Path, source: &Path) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        // Validate the conflict target before reading caller-selected bytes.
        let normalized = normalize_relative(path, false)?;
        let conflicts = self.conflicts(name)?;
        if !conflicts
            .iter()
            .any(|c| c.path == normalized && c.reason != "namespace")
        {
            return Err(Error::Unavailable);
        }
        let absolute = if source.is_absolute() {
            source.to_path_buf()
        } else {
            env::current_dir()?.join(source)
        };
        let parent = absolute.parent().ok_or(Error::Unavailable)?;
        let bytes = crate::fsutil::read_regular_no_follow(
            parent,
            Path::new(absolute.file_name().ok_or(Error::Unavailable)?),
        )?;
        let executable = crate::fsutil::is_executable(&absolute)?;
        let blob = blake3::hash(&bytes).to_hex().to_string();
        self.store.install_blob(&blob, &bytes)?;
        self.resolve(
            name,
            path,
            ConflictResolution::Content {
                blob,
                size: bytes.len() as u64,
                executable,
            },
        )
    }
}
