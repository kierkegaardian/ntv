//! `Store` access to format 5 folder nodes (see `trees`): verified reads
//! with a per-process memo, change-proportional installs, comparisons and
//! single-path lookups that read only the folders involved.
use std::cmp::Ordering;
use std::rc::Rc;

use crate::model::{Manifest, ManifestEntry, TREE_MANIFEST_FORMAT};
use crate::store::Store;
use crate::trees::{
    MEMO_BYTES, Node, NodeEntry, Root, build, digest_ok, expand_with, inner, parse_node, relative,
    same_file,
};
use crate::{Error, Result};

impl Store {
    /// A verified node, from the memo or `trees/`.
    pub(crate) fn tree_node(&self, digest: &str) -> Result<Rc<Node>> {
        if !digest_ok(digest) {
            return Err(Error::Integrity("invalid saved folder identity".into()));
        }
        if let Some(node) = self.trees.borrow().nodes.get(digest) {
            return Ok(node.clone());
        }
        let bytes = self.node_bytes(&self.root.join(relative(digest)))?;
        let node = parse_node(digest, &bytes)?;
        let mut memo = self.trees.borrow_mut();
        if memo.bytes + bytes.len() > MEMO_BYTES {
            memo.nodes.clear();
            memo.bytes = 0;
        }
        memo.bytes += bytes.len();
        memo.nodes.insert(digest.to_owned(), node.clone());
        Ok(node)
    }

    fn inner_node(&self, digest: &str, depth: usize) -> Result<Rc<Node>> {
        inner(&|d| self.tree_node(d), digest, depth)
    }

    /// Every node a root document reaches, by relative path (verified).
    /// The flat manifest a root document names, in path order.
    pub(crate) fn expand_tree(&self, root: &Root) -> Result<Manifest> {
        expand_with(root, &|digest| self.tree_node(digest))
    }

    /// Installs every node of `manifest` the process has not already seen
    /// verified, then its root document. Returns the root's digest and path.
    pub(crate) fn install_tree(&self, manifest: &Manifest) -> Result<(String, String)> {
        let nodes = build(manifest)?;
        let top = nodes
            .last()
            .map(|(digest, _)| digest.clone())
            .ok_or_else(|| Error::Integrity("empty tree build".into()))?;
        crate::fsutil::ensure_dir(&self.root.join("trees"), 0o700)?;
        // Every node is written or, when it exists, re-read and checked
        // (review round 1: never trust an earlier read for the new save).
        let mut done = std::collections::HashSet::new();
        for (digest, bytes) in &nodes {
            if !done.insert(digest.as_str()) {
                continue;
            }
            let path = self.root.join(relative(digest));
            match std::fs::symlink_metadata(&path) {
                // Existing: re-read bounded, fenced and no-follow (review round 8).
                Ok(_) => {
                    if blake3::hash(&self.node_bytes(&path)?).to_hex().as_str() != digest {
                        return Err(Error::Integrity("saved folder checksum mismatch".into()));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    crate::fsutil::install_verified(&path, bytes, digest)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        let root = serde_json::to_vec(&Root {
            format: TREE_MANIFEST_FORMAT,
            tree: top,
            list: manifest.format,
        })?;
        let digest = blake3::hash(&root).to_hex().to_string();
        let path = format!("manifests/{digest}.json");
        crate::fsutil::install_verified(&self.root.join(&path), &root, &digest)?;
        Ok((digest, path))
    }

    /// The saved file at `path` in the tree `top`, reading only its folders.
    pub(crate) fn tree_entry(&self, top: &str, path: &str) -> Result<Option<ManifestEntry>> {
        let mut digest = top.to_owned();
        let parts: Vec<&str> = path.split('/').collect();
        for (depth, name) in parts.iter().enumerate() {
            let node = self.inner_node(&digest, depth)?;
            let Ok(i) = node.entries.binary_search_by(|e| e.name.as_str().cmp(name)) else {
                return Ok(None);
            };
            let entry = &node.entries[i];
            match (&entry.tree, depth + 1 == parts.len()) {
                (Some(tree), false) => digest = tree.clone(),
                (None, true) => {
                    let found = ManifestEntry {
                        path: path.to_owned(),
                        blob: entry.blob.clone().ok_or_else(|| {
                            Error::Integrity("invalid saved folder: entry".into())
                        })?,
                        size: entry.size.ok_or_else(|| {
                            Error::Integrity("invalid saved folder: entry".into())
                        })?,
                        executable: entry.executable,
                        mode: entry.mode,
                    };
                    crate::modes::validate(&found)?;
                    return Ok(Some(found));
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Paths that differ between two root trees, skipping equal subtrees.
    pub(crate) fn tree_changes(&self, before: &str, after: &str) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let mut budget = crate::trees_limits::Budget::for_pair();
        self.walk_changes(Some(before), Some(after), "", 0, &mut out, &mut budget)?;
        out.sort_unstable();
        Ok(out)
    }

    fn walk_changes(
        &self,
        before: Option<&str>,
        after: Option<&str>,
        prefix: &str,
        depth: usize,
        out: &mut Vec<String>,
        budget: &mut crate::trees_limits::Budget,
    ) -> Result<()> {
        if before == after {
            return Ok(());
        }
        let load = |d: Option<&str>| -> Result<Option<Rc<Node>>> {
            d.map(|d| self.inner_node(d, depth)).transpose()
        };
        let (left, right) = (load(before)?, load(after)?);
        let none: &[NodeEntry] = &[];
        let left = left.as_ref().map_or(none, |n| n.entries.as_slice());
        let right = right.as_ref().map_or(none, |n| n.entries.as_slice());
        let (mut i, mut j) = (0, 0);
        while i < left.len() || j < right.len() {
            let order = match (left.get(i), right.get(j)) {
                (Some(a), Some(b)) => a.name.cmp(&b.name),
                (Some(_), None) => Ordering::Less,
                _ => Ordering::Greater,
            };
            let (a, b) = match order {
                Ordering::Less => (left.get(i), None),
                Ordering::Greater => (None, right.get(j)),
                Ordering::Equal => (left.get(i), right.get(j)),
            };
            if order != Ordering::Greater {
                i += 1;
            }
            if order != Ordering::Less {
                j += 1;
            }
            let name = a.or(b).map(|e| e.name.as_str()).unwrap_or_default();
            let path = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            budget.spend(&path)?;
            let (ta, tb) = (
                a.and_then(|e| e.tree.as_deref()),
                b.and_then(|e| e.tree.as_deref()),
            );
            if ta.is_some() || tb.is_some() {
                self.walk_changes(ta, tb, &path, depth + 1, out, budget)?;
            }
            let (fa, fb) = (
                a.filter(|e| e.tree.is_none()),
                b.filter(|e| e.tree.is_none()),
            );
            match (fa, fb) {
                (Some(x), Some(y)) if same_file(x, y) => {}
                (None, None) => {}
                _ => out.push(path),
            }
        }
        Ok(())
    }

    /// `step_changes` for format 5 images: only folders that differ are
    /// read. `None` when any image is an older flat file list.
    pub(crate) fn tree_step_changes(
        &self,
        step: &crate::navigation::Step,
        digests: &[String],
    ) -> Result<Option<Vec<ManifestEntry>>> {
        let mut roots = Vec::new();
        for digest in digests {
            match self.manifest_root(digest)? {
                Some(root) => roots.push(root.tree),
                None => return Ok(None),
            }
        }
        let mut paths = std::collections::BTreeSet::new();
        for other in &roots[1..] {
            paths.extend(self.tree_changes(&roots[0], other)?);
        }
        let mut found = Vec::new();
        for path in paths {
            if step
                .paths
                .as_ref()
                .is_some_and(|sel| !sel.iter().any(|p| crate::path::rule_covers(p, &path)))
            {
                continue;
            }
            let values = roots
                .iter()
                .map(|r| self.tree_entry(r, &path))
                .collect::<Result<Vec<_>>>()?;
            if !values
                .iter()
                .all(|v| v.as_ref().map(|e| &e.blob) == values[0].as_ref().map(|e| &e.blob))
            {
                found.extend(values.into_iter().flatten());
            }
        }
        Ok(Some(found))
    }
}
