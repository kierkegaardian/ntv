# Selective owner recovery

Confirm `selective-recovery` in the selected client's interface (0.5.0+).
In-place recovery requires owner authority; do not move a denied worker request
to the owner directory without an independently authorized owner task.

1. Inspect history and choose a saved state plus literal file/subtree selections.
2. Run `ntv --json restore STATE --in-place --path PATH --preview`; repeat `--path`
   if needed. Read additions/deletions, patches/binary reasons, executable changes,
   `saved_changes`, and `preserved_unsaved`. Preview is recovery-free.
3. Retain the returned token and exact arguments. Allocate a UUID before applying:
   `ntv --json --request-id UUID restore STATE --in-place --path PATH --plan TOKEN`.
   The CLI can allocate one; it discloses it on stderr before mutation. Application
   JSON includes `changed`, `in_place`, `version`, and `request_id`.
4. Verify recovered files and `status`. Only selected changes become saved;
   unrelated edits stay unsaved. A no-op creates no recovery state.
5. On a client with `logical-undo-redo`, `redo` reapplies the selected change,
   subject to scoped unsaved obstructions. To reverse an actual selective recovery, use `ntv undo` while it remains the
   latest saved state. New selected edits are preserved first. Unrelated edits
   remain unsaved; a later ordinary save restores ordinary undo semantics.

Retry an interrupted operation with the same UUID, selector, selections, plan and
expectation. The saved preparation keeps `current`/`previous` fixed across safety
capture. Stale plans require deliberate new preview; new bytes during a pending
operation require preservation and reconciliation. Never remove pending records
or silently mint a new request to bypass a refusal. Keep editors/build writers
paused during materialization. Preview with a pending journal returns exit 5 and
does not complete it.

Unsafe paths, symlinks, excluded-path overlap and namespace collisions are refused.
Archived selected content requires deliberate archive recovery; no permission is
implied by discovering a command. Existing `restore --to DEST` is unchanged.
Retained 0.4.2 supports data verification/backup but has whole-state undo behavior;
use 0.5.0 for selective undo after rollback or native restoration.

[Full contract](../../../docs/selective-recovery.md). Core implementation:
`selective_preview`, `Context::{discover_selected,restore_selected,undo,redo}`,
`selective_plan`, `selective_apply`, and `selective_records`.
