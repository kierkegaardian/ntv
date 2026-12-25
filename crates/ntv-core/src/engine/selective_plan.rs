use super::*;
use crate::path::rule_covers;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct SelectedPlan {
    pub project: Uuid,
    pub instance: Option<Uuid>,
    pub view: Uuid,
    pub version: String,
    pub target_sequence: u64,
    pub target_identity: String,
    pub base: Uuid,
    pub paths: Vec<String>,
    pub ignores: Vec<String>,
    pub before: Manifest,
    pub safety: Manifest,
    pub saved: Manifest,
    pub expected: Manifest,
    pub desired: Manifest,
}

pub(super) fn paths(paths: &[String]) -> Result<Vec<String>> {
    if paths.is_empty() {
        return Err(Error::Message("select at least one literal --path".into()));
    }
    let mut result = paths
        .iter()
        .map(|p| normalize_relative(Path::new(p), false))
        .collect::<Result<Vec<_>>>()?;
    result.sort();
    result.dedup();
    Ok(result
        .iter()
        .filter(|p| {
            !result
                .iter()
                .any(|other| other != *p && rule_covers(other, p))
        })
        .cloned()
        .collect())
}

pub(super) fn selected(path: &str, paths: &[String]) -> bool {
    paths.iter().any(|p| rule_covers(p, path))
}

fn replace(base: &Manifest, source: &Manifest, paths: &[String]) -> Result<Manifest> {
    let mut entries: Vec<_> = base
        .entries
        .iter()
        .filter(|e| !selected(&e.path, paths))
        .cloned()
        .chain(
            source
                .entries
                .iter()
                .filter(|e| selected(&e.path, paths))
                .cloned(),
        )
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let result = Manifest {
        format: FORMAT_VERSION,
        entries,
    };
    crate::path::validate_manifest(&result)?;
    Ok(result)
}

impl SelectedPlan {
    pub fn token(&self) -> Result<String> {
        Ok(blake3::hash(&serde_json::to_vec(self)?)
            .to_hex()
            .to_string())
    }

    pub fn changed(&self) -> Vec<String> {
        changed_paths(&self.safety, &self.saved)
    }
}

impl Context {
    pub(super) fn prepare_selected(
        &self,
        selector: &str,
        paths: &[String],
    ) -> Result<(SelectedPlan, ScanResult)> {
        let paths = self::paths(paths)?;
        self.require_owner()?;
        self.store.check_view_access(self.view.id, None)?;
        self.require_writable()?;
        if self.store.has_path("transaction.json")? {
            return Err(Error::RecoveryPending);
        }
        let state = self.store.state()?;
        if self.view.version != state.head_version
            || self.view.version != self.store.view(self.view.id)?.version
            || self.locator.view_version != self.view.version
        {
            return Err(Error::StaleView);
        }
        let ignores = self.leaves_out()?;
        let policy = self.view_policy()?;
        for p in &paths {
            if policy
                .private
                .iter()
                .any(|i| rule_covers(i, p) || rule_covers(p, i))
            {
                return Err(Error::Message(format!(
                    "{p} is private: what is here is not replaced by a saved version. Nothing was changed; to see that one, restore the save into a new folder with --to"
                )));
            }
            if ignores.iter().any(|i| {
                rule_covers(&i.to_lowercase(), &p.to_lowercase())
                    || rule_covers(&p.to_lowercase(), &i.to_lowercase())
            }) {
                return Err(Error::IgnoredCollision);
            }
        }
        let target = self.resolve_state(selector)?;
        self.check_restore_boundary(target, &paths)?;
        let mut source = self.store.snapshot_manifest(target)?;
        source.entries.retain(|e| selected(&e.path, &paths));
        self.store
            .check_history_boundary(self.store.snapshot(target)?.sequence, &paths)?;
        for e in &source.entries {
            if self.store.verified_blob_size(&e.blob)? != e.size {
                return Err(Error::Integrity("saved content size mismatch".into()));
            }
        }
        let before = self.store.snapshot_manifest(state.head)?;
        let scan = self.scan_view_readonly()?;
        for p in &paths {
            if !before
                .entries
                .iter()
                .chain(&source.entries)
                .chain(&scan.manifest.entries)
                .any(|e| rule_covers(p, &e.path))
            {
                return Err(Error::Unavailable);
            }
        }
        let plan = SelectedPlan {
            project: self.project.id,
            instance: self.project.instance_id,
            view: self.view.id,
            version: self.version_token()?,
            target_sequence: self.store.snapshot(target)?.sequence,
            target_identity: format!("state-{target}"),
            base: state.head,
            safety: replace(&before, &scan.manifest, &paths)?,
            saved: replace(&before, &source, &paths)?,
            desired: replace(&scan.manifest, &source, &paths)?,
            expected: scan.manifest.clone(),
            before,
            paths,
            ignores,
        };
        crate::path::validate_live_manifest(&plan.desired)?;
        Ok((plan, scan))
    }
}
