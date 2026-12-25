use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use base64::Engine;
use chrono::Utc;
use fs2::FileExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::error::{Error, Result};
use crate::fsutil::{atomic_write, ensure_dir, install_verified, sync_dir};
use crate::model::{
    FORMAT_VERSION, Manifest, MutableUpdate, Operation, Policy, Project, Session, Snapshot, State,
    ViewRecord,
};

pub struct Store {
    pub(crate) internal_navigation_request: std::cell::Cell<bool>,
    pub(crate) navigation: std::cell::RefCell<Option<crate::navigation::Navigation>>,
    /// Set for the history inside a backup file: reads come from there only.
    pub(crate) bundle_files: Option<crate::backup_files::BackupFiles>,
    pub(crate) defer_archive_deletion: std::cell::Cell<bool>,
    /// Owner resume only: leave blocking paths as found (see `materialization::apply`).
    pub(crate) keep_edits: std::cell::Cell<bool>,
    pub(crate) kept_edits: std::cell::RefCell<Vec<PathBuf>>,
    /// Best-effort diagnostics: acquiring the lock fails `Busy` instead of waiting.
    pub(crate) nonblocking_lock: std::cell::Cell<bool>,
    pub(crate) archive_grant: std::cell::RefCell<Option<Uuid>>,
    pub(crate) attribution_override:
        std::cell::RefCell<Option<crate::authorization::OperationAttribution>>,
    /// Planning only (accept preview): merges compute, never store.
    pub(crate) plan_only: std::cell::Cell<bool>,
    /// Set for a combine whose result was tried: only exactly that goes in.
    pub(crate) fit: std::cell::Cell<Option<crate::engine::Fit>>,
    /// The journal being applied was planned by this command from its own
    /// scan under the lock (undo/redo): survey only its changed paths.
    pub(crate) planned_materialization: std::cell::Cell<bool>,
    /// Evidence for the save in progress, recorded on its operation.
    pub(crate) pending_evidence: std::cell::RefCell<Option<crate::evidence::Pending>>,
    held_lock: std::cell::RefCell<Weak<File>>,
    pub(crate) terminal_result: std::cell::RefCell<Option<crate::requests::RequestReceipt>>,
    pub(crate) authorization: std::cell::RefCell<Option<(Uuid, String)>>,
    pub root: PathBuf,
    pub(crate) request: crate::requests::RequestSlot,
    pub(crate) expected: std::cell::RefCell<Option<(Uuid, String)>>,
    pub(crate) request_data: std::cell::RefCell<Option<serde_json::Value>>,
    /// Manifests already verified by this process, by digest. Manifests are
    /// immutable and content-addressed; one command reads the same few many
    /// times. Bounded to `MANIFEST_MEMO` entries.
    pub(crate) manifests: std::cell::RefCell<Vec<(String, Manifest)>>,
    /// Format 5 folder nodes verified by this process.
    pub(crate) trees: std::cell::RefCell<crate::trees::Memo>,
    pub(crate) shards: crate::object_stat::Shards,
    /// While `verify_data` runs: contents it has read in full, as they were.
    pub(crate) verified: std::cell::RefCell<Option<crate::stream_store::Verified>>,
}

pub struct StoreLock {
    _file: Rc<File>,
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        crate::hash_cache::protect(&root);
        Self {
            internal_navigation_request: std::cell::Cell::new(false),
            navigation: std::cell::RefCell::new(None),
            bundle_files: None,
            defer_archive_deletion: std::cell::Cell::new(false),
            keep_edits: std::cell::Cell::new(false),
            kept_edits: std::cell::RefCell::new(Vec::new()),
            nonblocking_lock: std::cell::Cell::new(false),
            archive_grant: std::cell::RefCell::new(None),
            attribution_override: std::cell::RefCell::new(None),
            plan_only: std::cell::Cell::new(false),
            fit: std::cell::Cell::new(None),
            planned_materialization: std::cell::Cell::new(false),
            pending_evidence: std::cell::RefCell::new(None),
            held_lock: std::cell::RefCell::new(Weak::new()),
            terminal_result: std::cell::RefCell::new(None),
            authorization: std::cell::RefCell::new(None),
            root,
            request: std::cell::RefCell::new(None),
            expected: std::cell::RefCell::new(None),
            request_data: std::cell::RefCell::new(None),
            manifests: std::cell::RefCell::new(Vec::new()),
            trees: Default::default(),
            shards: Default::default(),
            verified: Default::default(),
        }
    }

    pub fn create_layout(&self) -> Result<()> {
        ensure_dir(&self.root, 0o700)?;
        crate::fsutil::set_mode(&self.root, 0o700)?;
        for name in [
            "objects",
            "manifests",
            "snapshots",
            "operations",
            "policies",
            "sessions",
            "executions",
            "handoffs",
            "views",
            "conflicts",
            "retention",
            "retention/grants",
            "recovery",
        ] {
            ensure_dir(&self.root.join(name), 0o700)?;
        }
        let lock = self.root.join("lock");
        if !lock.exists() {
            atomic_write(&lock, b"NTV lock\n", 0o600)?;
        }
        Ok(())
    }

    pub fn verify_permissions(&self) -> Result<()> {
        #[cfg(unix)]
        {
            let mode = fs::metadata(&self.root)?.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                return Err(Error::Integrity(
                    "protected store permissions are too broad".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn lock(&self) -> Result<StoreLock> {
        let lock = self.lock_for_replay()?;
        if self.internal_navigation_request.get() {
            let complete = {
                let spec = self.request.borrow();
                match spec.as_ref() {
                    Some(s) => self.replay(s)?.is_some(),
                    None => false,
                }
            };
            if complete {
                self.request.borrow_mut().take();
                self.terminal_result.borrow_mut().take();
                self.internal_navigation_request.set(false);
            }
        }
        self.request_check()?;
        Ok(lock)
    }

    pub(crate) fn lock_for_replay(&self) -> Result<StoreLock> {
        let existing = self.held_lock.borrow().upgrade();
        let file = match existing {
            Some(file) => file,
            None => {
                let file = Rc::new(
                    OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(self.root.join("lock"))?,
                );
                if self.nonblocking_lock.get() {
                    file.try_lock_exclusive().map_err(|_| Error::Busy)?;
                } else {
                    file.lock_exclusive()?;
                }
                *self.held_lock.borrow_mut() = Rc::downgrade(&file);
                file
            }
        };
        if let Some((id, command)) = self.authorization.borrow().as_ref() {
            self.check_view_access(*id, Some(command))?;
        }
        Ok(StoreLock { _file: file })
    }

    pub fn write_json<T: Serialize>(&self, relative: impl AsRef<Path>, value: &T) -> Result<()> {
        let format = self.store_format()?;
        if !crate::model::records_modes(format) {
            crate::modes::refuse_json_in_format(format, &serde_json::to_value(value)?)?;
        }
        let bytes = serde_json::to_vec_pretty(value)?;
        atomic_write(&self.root.join(relative), &bytes, 0o600)
    }

    pub fn read_json<T: DeserializeOwned>(&self, relative: impl AsRef<Path>) -> Result<T> {
        Ok(serde_json::from_slice(&self.read_bytes(relative)?)?)
    }

    pub fn project(&self) -> Result<Project> {
        let project: Project = self.read_json("project.json")?;
        if !crate::model::readable_format(project.format) {
            return Err(Error::Integrity("unsupported project format".into()));
        }
        Ok(project)
    }

    pub fn state(&self) -> Result<State> {
        let state: State = self.read_json("state.json")?;
        if state.format != FORMAT_VERSION {
            return Err(Error::Integrity("unsupported state format".into()));
        }
        Ok(state)
    }

    pub fn policy(&self) -> Result<Policy> {
        self.read_json("policies/current.json")
    }

    pub fn view(&self, id: Uuid) -> Result<ViewRecord> {
        self.read_json(format!("views/{id}.json"))
    }

    pub fn session(&self, name: &str) -> Result<Session> {
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::InvalidWork);
        }
        let path = self.root.join("sessions").join(format!("{name}.json"));
        if !self.has_path(&path)? {
            return Err(Error::UnknownWork(name.to_owned()));
        }
        Ok(serde_json::from_slice(&self.read_bytes(path)?)?)
    }

    pub fn snapshot(&self, id: Uuid) -> Result<Snapshot> {
        self.read_json(format!("snapshots/{id}.json"))
    }

    pub fn snapshot_manifest(&self, id: Uuid) -> Result<Manifest> {
        let snapshot = self.snapshot(id)?;
        self.manifest(&snapshot.manifest)
    }

    pub fn blob(&self, digest: &str) -> Result<Vec<u8>> {
        let path = self.object_path(digest)?;
        let bytes = self.read_bytes(path)?;
        if blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity("content checksum mismatch".into()));
        }
        Ok(bytes)
    }

    pub fn install_blob(&self, digest: &str, bytes: &[u8]) -> Result<String> {
        let relative = self.object_relative_path(digest)?;
        install_verified(&self.root.join(&relative), bytes, digest)?;
        Ok(relative)
    }

    pub fn install_snapshot(&self, snapshot: &Snapshot) -> Result<String> {
        let relative = format!("snapshots/{}.json", snapshot.id);
        let path = self.root.join(&relative);
        if path.exists() {
            return Err(Error::Integrity("snapshot identity already exists".into()));
        }
        atomic_write(&path, &serde_json::to_vec_pretty(snapshot)?, 0o600)?;
        Ok(relative)
    }

    pub fn install_operation(&self, operation: &Operation) -> Result<String> {
        let relative = format!("operations/{:020}.json", operation.sequence);
        self.set_aside_operation(operation.sequence)?;
        atomic_write(
            &self.root.join(&relative),
            &serde_json::to_vec_pretty(operation)?,
            0o600,
        )?;
        Ok(relative)
    }

    /// Keeps an unpublished record left at `sequence` by an interrupted
    /// command under `recovery/`, freeing the number for the next one.
    pub(crate) fn set_aside_operation(&self, sequence: u64) -> Result<()> {
        let path = self.root.join(format!("operations/{sequence:020}.json"));
        if path.exists() {
            let recovery = self.root.join("recovery");
            ensure_dir(&recovery, 0o700)?;
            let preserved = recovery.join(format!(
                "orphaned-operation-{sequence:020}-{}.json",
                uuid::Uuid::new_v4()
            ));
            fs::rename(&path, preserved)?;
            sync_dir(&self.root.join("operations"))?;
            sync_dir(&recovery)?;
        }
        Ok(())
    }

    pub fn mutable_update<T: Serialize>(relative_path: String, value: &T) -> Result<MutableUpdate> {
        Ok(MutableUpdate {
            relative_path,
            bytes_base64: base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec_pretty(value)?),
        })
    }

    pub fn object_relative_path(&self, digest: &str) -> Result<String> {
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Integrity("invalid object digest".into()));
        }
        Ok(format!("objects/{}/{}", &digest[..2], &digest[2..]))
    }

    pub fn object_path(&self, digest: &str) -> Result<PathBuf> {
        Ok(self.root.join(self.object_relative_path(digest)?))
    }

    pub fn now() -> String {
        Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
