//! Immutable navigation custody; retained clients ignore the snapshot marker.
use crate::{
    Error, Result,
    model::{Manifest, ManifestEntry, Snapshot},
    store::Store,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use uuid::Uuid;

pub(crate) const STEPS: usize = 4096;
pub(crate) const RECORD_BYTES: u64 = 8 * 1024 * 1024;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    #[serde(with = "crate::navigation_id")]
    pub before: Uuid,
    #[serde(with = "crate::navigation_id")]
    pub after: Uuid,
    pub paths: Option<Vec<String>>,
    pub work_after: Option<String>,
    pub unsaved: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Navigation {
    pub head: Uuid,
    #[serde(default)]
    pub content_pins: Vec<String>,
    pub past: Vec<Step>,
    pub future: Vec<Step>,
    /// Steps whose changed content was validated and pinned when the record
    /// they were read from was written (not serialized).
    #[serde(skip)]
    pub validated: std::collections::BTreeSet<StepKey>,
}
/// Identity of a step's content inputs.
pub(crate) type StepKey = (Uuid, Uuid, Option<String>, Option<Vec<String>>);
impl Step {
    pub fn key(&self) -> StepKey {
        (
            self.before,
            self.after,
            self.work_after.clone(),
            self.paths.clone(),
        )
    }
}
impl Navigation {
    pub fn empty(head: Uuid) -> Self {
        Self {
            head,
            content_pins: Vec::new(),
            past: Vec::new(),
            future: Vec::new(),
            validated: Default::default(),
        }
    }
    pub fn bounds(&self) -> Result<()> {
        if self.past.len() > STEPS || self.future.len() > STEPS {
            return Err(Error::HistoryLimit);
        }
        Ok(())
    }
    /// Keeps the newest `STEPS` undo and redo steps. Older steps leave the
    /// undo window; their snapshots stay in history for explicit restore.
    pub fn trim(&mut self) {
        for stack in [&mut self.past, &mut self.future] {
            let excess = stack.len().saturating_sub(STEPS);
            stack.drain(..excess);
        }
    }
}
impl Store {
    /// Writes the navigation record. `content_pins` lists only content that
    /// differs inside some step (what undo/redo writes); unchanged content is
    /// reachable from the step snapshots, which retention walks in full. Steps
    /// carried over from the record this one was built from keep that record's
    /// still-present pins instead of being re-diffed, so each undo costs only
    /// its new steps. If the list would exceed the record limit it is omitted,
    /// and if the steps alone do, the oldest steps leave the window.
    pub(crate) fn install_navigation(
        &self,
        snapshot: &mut Snapshot,
        mut nav: Navigation,
    ) -> Result<String> {
        nav.head = snapshot.id;
        nav.trim();
        let mut manifests = ManifestCache::default();
        let mut pins = std::collections::BTreeSet::new();
        for digest in &nav.content_pins {
            if self.has_path(self.object_path(digest)?)? {
                pins.insert(digest.clone());
            }
        }
        for step in nav.past.iter().chain(&nav.future) {
            if nav.validated.contains(&step.key()) {
                continue;
            }
            for entry in self.step_changes(step, &mut manifests)? {
                if self.has_path(self.object_path(&entry.blob)?)? {
                    pins.insert(entry.blob);
                } else if !self.archive_missing(&entry.blob, entry.size)? {
                    return Err(Error::Integrity("navigation recovery input missing".into()));
                }
            }
        }
        nav.content_pins = pins.into_iter().collect();
        nav.bounds()?;
        let mut bytes = serde_json::to_vec(&nav)?;
        if bytes.len() as u64 > RECORD_BYTES {
            nav.content_pins.clear();
            bytes = serde_json::to_vec(&nav)?;
        }
        while bytes.len() as u64 > RECORD_BYTES {
            if nav.past.len() > 1 {
                nav.past.remove(0);
            } else if nav.future.len() > 1 {
                nav.future.remove(0);
            } else {
                return Err(Error::HistoryLimit);
            }
            bytes = serde_json::to_vec(&nav)?;
        }
        let digest = blake3::hash(&bytes).to_hex().to_string();
        let relative = format!("recovery/navigation-state-{}.json", snapshot.id);
        crate::fsutil::install_verified(&self.root.join(&relative), &bytes, &digest)?;
        snapshot.navigation = Some(digest);
        Ok(relative)
    }
    /// Entries (from any of the step's images) at paths whose content differs
    /// between them, limited to the step's selection.
    fn step_changes(&self, step: &Step, cache: &mut ManifestCache) -> Result<Vec<ManifestEntry>> {
        let mut digests = vec![
            self.snapshot(step.before)?.manifest,
            self.snapshot(step.after)?.manifest,
        ];
        digests.extend(step.work_after.clone());
        digests.dedup();
        if digests.iter().all(|d| *d == digests[0]) {
            self.check_unchanged(&digests[0])?;
            return Ok(Vec::new());
        }
        if let Some(found) = self.tree_step_changes(step, &digests)? {
            return Ok(found);
        }
        let images = digests
            .iter()
            .map(|d| cache.get(self, d))
            .collect::<Result<Vec<_>>>()?;
        let maps: Vec<BTreeMap<&str, &ManifestEntry>> = images
            .iter()
            .map(|m| m.entries.iter().map(|e| (e.path.as_str(), e)).collect())
            .collect();
        let paths: std::collections::BTreeSet<&str> =
            maps.iter().flat_map(|m| m.keys().copied()).collect();
        let mut found = Vec::new();
        for path in paths {
            if step
                .paths
                .as_ref()
                .is_some_and(|sel| !sel.iter().any(|p| crate::path::rule_covers(p, path)))
            {
                continue;
            }
            let values: Vec<Option<&&ManifestEntry>> = maps.iter().map(|m| m.get(path)).collect();
            let same = values
                .iter()
                .all(|v| v.map(|e| &e.blob) == values[0].map(|e| &e.blob));
            if !same {
                found.extend(values.into_iter().flatten().map(|e| (*e).clone()));
            }
        }
        Ok(found)
    }
    pub(crate) fn navigation_bytes(&self, relative: &str) -> Result<Vec<u8>> {
        if let Some(files) = &self.bundle_files {
            let size = files
                .size(relative)
                .map_err(|_| Error::Integrity("required navigation record is missing".into()))?;
            if size > RECORD_BYTES {
                return Err(Error::HistoryLimit);
            }
            files.bytes(relative)
        } else {
            use std::io::Read;
            let dir = crate::setup_paths::SafeDir::open(&self.root.join("recovery"), false)?;
            let file = dir
                .open_file(
                    Path::new(relative)
                        .file_name()
                        .and_then(|p| p.to_str())
                        .ok_or(Error::Unavailable)?,
                    false,
                    false,
                )
                .map_err(|_| {
                    Error::Integrity("required navigation record is unavailable".into())
                })?;
            let mut b = Vec::new();
            file.take(RECORD_BYTES + 1).read_to_end(&mut b)?;
            if b.len() as u64 > RECORD_BYTES {
                return Err(Error::HistoryLimit);
            }
            Ok(b)
        }
    }
    pub(crate) fn navigation_record(&self, snapshot: &Snapshot) -> Result<Option<Navigation>> {
        self.navigation_payload(snapshot, false)
    }
    pub(crate) fn navigation_custody(&self, snapshot: &Snapshot) -> Result<Option<Navigation>> {
        self.navigation_payload(snapshot, true)
    }
    fn navigation_payload(&self, snapshot: &Snapshot, orphan: bool) -> Result<Option<Navigation>> {
        let published = snapshot.sequence < self.state()?.next_operation;
        if published {
            let op: crate::model::Operation =
                self.read_json(format!("operations/{:020}.json", snapshot.sequence))?;
            if op.resulting_state == Some(snapshot.id)
                && op.navigation.is_some()
                && snapshot.navigation.is_none()
            {
                return Err(Error::Integrity(
                    "required navigation marker is missing".into(),
                ));
            }
        }
        let Some(digest) = &snapshot.navigation else {
            return Ok(None);
        };
        let relative = format!("recovery/navigation-state-{}.json", snapshot.id);
        let op_path = format!("operations/{:020}.json", snapshot.sequence);
        let op = if self.has_path(&op_path)? {
            Some(self.read_json::<crate::model::Operation>(&op_path)?)
        } else {
            None
        };
        let matches = op
            .as_ref()
            .is_some_and(|op| op.resulting_state == Some(snapshot.id));
        if matches || !orphan {
            let op = op.ok_or_else(|| Error::Integrity("navigation operation missing".into()))?;
            if !matches!(op.action.as_str(), "undo" | "undo_work" | "redo")
                || op.resulting_state != Some(snapshot.id)
                || op.base_state != snapshot.parent
                || op.sequence != snapshot.sequence
                || op.actor != snapshot.actor
                || op.navigation.as_ref() != Some(digest)
            {
                return Err(Error::Integrity(
                    "invalid navigation operation provenance".into(),
                ));
            }
        }
        let bytes = self.navigation_bytes(&relative)?;
        if blake3::hash(&bytes).to_hex().as_str() != digest {
            return Err(Error::Integrity("navigation checksum mismatch".into()));
        }
        let mut nav: Navigation = serde_json::from_slice(&bytes)?;
        nav.bounds()?;
        for digest in &nav.content_pins {
            self.object_relative_path(digest)?;
        }
        if nav.head != snapshot.id {
            return Err(Error::Integrity("navigation identity mismatch".into()));
        }
        for step in nav.past.iter().chain(&nav.future) {
            for id in [step.before, step.after] {
                if self.snapshot(id)?.sequence >= snapshot.sequence {
                    return Err(Error::Integrity(
                        "navigation references future history".into(),
                    ));
                }
            }
            if let Some(paths) = &step.paths
                && crate::engine::checked_navigation_paths(paths)? != *paths
            {
                return Err(Error::Integrity("invalid navigation selection".into()));
            }
            if let Some(m) = &step.work_after {
                self.manifest(m)?;
            }
        }
        // Only a record written with the diff-only rule (0.6.3+) or the full
        // rule (earlier) can be carried; both pin every step's changed content
        // unless pins were omitted at the size limit, in which case nothing is.
        if !nav.content_pins.is_empty() {
            nav.validated = nav.past.iter().chain(&nav.future).map(Step::key).collect();
        }
        Ok(Some(nav))
    }
}

/// The few most recent manifests: adjacent steps share their images, and
/// large manifests must not all be held at once.
#[derive(Default)]
struct ManifestCache(Vec<(String, Rc<Manifest>)>);
impl ManifestCache {
    const SIZE: usize = 4;
    fn get(&mut self, store: &Store, digest: &str) -> Result<Rc<Manifest>> {
        if let Some(i) = self.0.iter().position(|(d, _)| d == digest) {
            let hit = self.0.remove(i);
            let manifest = hit.1.clone();
            self.0.push(hit);
            return Ok(manifest);
        }
        let manifest = Rc::new(store.manifest(digest)?);
        if self.0.len() == Self::SIZE {
            self.0.remove(0);
        }
        self.0.push((digest.to_owned(), manifest.clone()));
        Ok(manifest)
    }
}
