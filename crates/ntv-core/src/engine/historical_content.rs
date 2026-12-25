use super::*;

impl Context {
    fn historical_path(&self, path: Option<&Path>) -> Result<Option<String>> {
        let normalized = path.map(|p| normalize_relative(p, false)).transpose()?;
        if let Some(path) = &normalized
            && !allowed(
                &self.view_policy()?,
                &self.project.owner,
                &self.view.principal,
                path,
                Access::Read,
            )
        {
            return Err(Error::Unavailable);
        }
        Ok(normalized)
    }

    fn historical_manifest(&self, selector: &str, path: Option<&str>) -> Result<Manifest> {
        let snapshot = self.resolve_state(selector)?;
        let paths: Vec<String> = path.into_iter().map(str::to_owned).collect();
        self.check_restore_boundary(snapshot, &paths)?;
        let mut manifest = project(
            &self.store.snapshot_manifest(snapshot)?,
            &self.view_policy()?,
            &self.project.owner,
            &self.view.principal,
        );
        if let Some(path) = path {
            manifest.entries.retain(|e| {
                e.path == path
                    || e.path
                        .strip_prefix(path)
                        .is_some_and(|s| s.starts_with('/'))
            });
        }
        self.store.check_history_boundary(
            self.store.snapshot(snapshot)?.sequence,
            &manifest
                .entries
                .iter()
                .map(|e| e.path.clone())
                .collect::<Vec<_>>(),
        )?;
        Ok(manifest)
    }

    pub fn read_at(&self, path: &Path, selector: &str) -> Result<Vec<u8>> {
        normalize_relative(path, false)?;
        self.authorize_command("read")?;
        let _lock = self.read_guard()?;
        self.authorize_command("history")?;
        let path = self
            .historical_path(Some(path))?
            .ok_or(Error::Unavailable)?;
        let manifest = self.historical_manifest(selector, Some(&path))?;
        let entry = manifest
            .entries
            .iter()
            .find(|e| e.path == path)
            .ok_or(Error::Unavailable)?;
        self.store.blob(&entry.blob)
    }

    pub fn diff_at(&self, from: &str, to: &str, path: Option<&Path>) -> Result<Vec<ContentChange>> {
        path.map(|p| normalize_relative(p, false)).transpose()?;
        self.authorize_command("diff")?;
        let _lock = self.read_guard()?;
        self.authorize_command("history")?;
        let path = self.historical_path(path)?;
        let before = self.historical_manifest(from, path.as_deref())?;
        let after = self.historical_manifest(to, path.as_deref())?;
        let bm = entry_map(&before);
        let am = entry_map(&after);
        let mut changes = Vec::new();
        for (path, kind) in classify_changes(&before, &after) {
            let sides = [bm.get(&path), am.get(&path)];
            let sizes = sides.map(|side| side.map_or(0, |e| e.1));
            let (patch, manual_reason) = merge::text_patch(sizes, |side| {
                sides[side].map_or(Ok(Vec::new()), |e| self.store.blob(&e.0))
            })?;
            changes.push(ContentChange {
                path: path.clone(),
                kind: kind.into(),
                patch,
                manual_reason,
                before_executable: bm.get(&path).and_then(|e| e.2),
                after_executable: am.get(&path).and_then(|e| e.2),
                before_mode: super::content::octal(bm.get(&path).and_then(|e| e.3)),
                after_mode: super::content::octal(am.get(&path).and_then(|e| e.3)),
            });
        }
        Ok(changes)
    }
}
