use super::selective_plan::SelectedPlan;
use super::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct SelectivePreview {
    pub plan: String,
    pub paths: Vec<String>,
    pub changes: Vec<ContentChange>,
    pub saved_changes: Vec<String>,
    pub preserved_unsaved: Vec<String>,
    pub version: String,
}

/// Nonrecovering owner inspection; retain the guard through stdout disclosure.
pub fn selective_preview(
    from: &Path,
    selector: &str,
    paths: &[String],
) -> Result<(SelectivePreview, InspectionGuard)> {
    selective_plan::paths(paths)?;
    let (store, guard) = owner_inspection::open(from)?;
    let root = guard.owner_root().to_path_buf();
    let locator_path = root.join(".ntv");
    let locator: Locator = serde_json::from_slice(&crate::fsutil::read_regular_no_follow(
        &root,
        Path::new(".ntv"),
    )?)?;
    let project = store.project()?;
    let view = store.view(locator.view_id)?;
    let c = Context {
        root,
        locator_path,
        locator,
        store,
        project,
        view,
    };
    let (plan, scan) = c.prepare_selected(selector, paths)?;
    let report = report(&c, &plan, &scan)?;
    guard.revalidate()?;
    Ok((report, guard))
}

impl Context {
    /// The same preview from an already-open owner context: the CLI's restore
    /// confirmation runs inside the command's own read guard. Read-only.
    pub fn selected_restore_preview(
        &self,
        selector: &str,
        paths: &[String],
    ) -> Result<SelectivePreview> {
        selective_plan::paths(paths)?;
        self.require_owner()?;
        let (plan, scan) = self.prepare_selected(selector, paths)?;
        report(self, &plan, &scan)
    }
}

fn report(c: &Context, plan: &SelectedPlan, scan: &ScanResult) -> Result<SelectivePreview> {
    let before = entry_map(&plan.expected);
    let after = entry_map(&plan.desired);
    let mut changes = Vec::new();
    for (path, kind) in classify_changes(&plan.expected, &plan.desired) {
        let sides = [before.get(&path), after.get(&path)];
        let sizes = sides.map(|side| side.map_or(0, |e| e.1));
        let (patch, manual_reason) = merge::text_patch(sizes, |side| match sides[side] {
            None => Ok(Vec::new()),
            Some((blob, _, _, _)) if side == 0 => {
                scan.blobs.get(blob).ok_or(Error::StaleView)?.bytes(blob)
            }
            Some((blob, _, _, _)) => c.store.blob(blob),
        })?;
        changes.push(ContentChange {
            path: path.clone(),
            kind: kind.into(),
            patch,
            manual_reason,
            before_executable: before.get(&path).and_then(|e| e.2),
            after_executable: after.get(&path).and_then(|e| e.2),
            before_mode: super::content::octal(before.get(&path).and_then(|e| e.3)),
            after_mode: super::content::octal(after.get(&path).and_then(|e| e.3)),
        });
    }
    let noop = changes.is_empty();
    Ok(SelectivePreview {
        plan: plan.token()?,
        paths: plan.paths.clone(),
        changes,
        saved_changes: if noop {
            Vec::new()
        } else {
            changed_paths(&plan.before, &plan.saved)
        },
        preserved_unsaved: if noop {
            Vec::new()
        } else {
            changed_paths(&plan.before, &plan.safety)
        },
        version: plan.version.clone(),
    })
}
