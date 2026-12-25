//! Undo/redo previews: what would change, bound to the exact plan.
use super::undo::{NavigationInputs, NavigationStep};
use super::*;

/// What undo or redo would change, computed without writing anything.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct NavigationPreview {
    pub changes: Vec<Change>,
    /// Unsaved edits that undo first keeps in history (redo brings them back).
    pub keeps_unsaved: Vec<String>,
    /// Undone changes that redo could bring back (needs only Undo authority):
    /// a hint that a repeated undo is not the first one.
    pub redo_available: usize,
    /// Redo puts back edits that undo took away before they were saved: they
    /// return as unsaved changes (not in JSON; 0.8.2).
    #[serde(skip)]
    pub restores_unsaved: bool,
    /// Digest of the exact current and resulting file lists (content digests
    /// and modes), so an accepted preview applies only these bytes.
    #[serde(skip)]
    plan: String,
}

impl Context {
    /// Read-only: the files undo (or redo) would change right now.
    pub fn navigation_preview(&self, redo: bool) -> Result<NavigationPreview> {
        self.authorize_command(if redo { "redo" } else { "undo" })?;
        let _guard = self.read_guard()?;
        self.store.require_settled()?;
        self.require_writable()?;
        let inputs = self.navigation_inputs()?;
        let planned = self.navigation_step(&inputs, redo)?;
        preview(&inputs, &planned, redo)
    }

    /// Whether the next redo brings back unsaved edits (they come back as
    /// unsaved changes, not as a save). Reads navigation records only.
    pub fn redo_restores_unsaved(&self) -> Result<bool> {
        self.authorize_command("redo")?;
        let _guard = self.read_guard()?;
        let head = self.navigation_head()?;
        Ok(self
            .navigation_history(head)?
            .future
            .last()
            .is_some_and(brings_back_edits))
    }
}

pub(super) fn preview(
    inputs: &NavigationInputs,
    planned: &NavigationStep,
    redo: bool,
) -> Result<NavigationPreview> {
    let mut plan = blake3::Hasher::new();
    plan.update(&serde_json::to_vec(&inputs.scan.manifest)?);
    plan.update(b"\n");
    plan.update(&serde_json::to_vec(&planned.desired)?);
    Ok(NavigationPreview {
        plan: plan.finalize().to_hex().to_string(),
        redo_available: inputs.nav.future.len(),
        restores_unsaved: redo && brings_back_edits(&planned.step),
        changes: classify_changes(&inputs.scan.manifest, &planned.desired)
            .into_iter()
            .map(|(path, kind)| Change { path, kind })
            .collect(),
        keeps_unsaved: if !redo && planned.scoped_dirty {
            inputs.dirty.clone()
        } else {
            Vec::new()
        },
    })
}

/// Undo kept unsaved edits with this step (the edits alone, or edits on top
/// of a selective change): redoing it puts them back as unsaved changes.
fn brings_back_edits(step: &crate::navigation::Step) -> bool {
    step.unsaved || step.work_after.is_some()
}
