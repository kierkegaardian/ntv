//! Format 5 tree manifests: one immutable, content-addressed node per folder
//! under `trees/`, and a small root document in `manifests/` that snapshots
//! name. Unchanged folders keep their digest, so a save stores only the nodes
//! on changed paths, and comparisons skip equal subtrees.
use std::collections::HashMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::model::{Manifest, ManifestEntry, TREE_MANIFEST_FORMAT};
pub(crate) use crate::trees_build::build;
use crate::trees_limits::{Budget, MAX_DEPTH, MAX_FILES};
use crate::{Error, Result};

pub(crate) const NODE_FORMAT: u32 = 1;
/// Parsed nodes kept per process (bytes of node files); cleared when exceeded.
pub(crate) const MEMO_BYTES: usize = 64 << 20;

/// `manifests/<digest>.json` for a format 5 snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Root {
    pub format: u32,
    pub tree: String,
    /// The flat list's own format (1 or 2) when it is not 2, so a list reads
    /// back exactly as it was saved.
    #[serde(default = "list_format", skip_serializing_if = "is_list_format")]
    pub list: u32,
}

fn list_format() -> u32 {
    crate::model::MANIFEST_FORMAT_VERSION
}

fn is_list_format(value: &u32) -> bool {
    *value == list_format()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Node {
    pub format: u32,
    pub entries: Vec<NodeEntry>,
}

/// A file (`blob`, `size`, flags) or a folder (`tree`), never both.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

/// Per-process memo of verified, parsed nodes by digest.
#[derive(Default)]
pub(crate) struct Memo {
    pub(crate) nodes: HashMap<String, Rc<Node>>,
    pub(crate) bytes: usize,
}

pub(crate) fn relative(digest: &str) -> String {
    format!("trees/{digest}.json")
}

pub(crate) fn digest_ok(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Inspects a manifest document (reviews 19-20): `Some` for a valid root,
/// `None` for anything else, which is read as a flat list, and `INTEGRITY`
/// for a small document claiming the root format with any other shape, list
/// or folder digest. A larger one fails as a flat list (format 1 or 2 only).
pub(crate) fn parse_root(bytes: &[u8]) -> Result<Option<Root>> {
    #[derive(Deserialize)]
    struct Probe {
        format: u32,
    }
    if bytes.len() > 256
        || !serde_json::from_slice::<Probe>(bytes).is_ok_and(|p| p.format == TREE_MANIFEST_FORMAT)
    {
        return Ok(None);
    }
    let malformed = || Error::Integrity("malformed saved folder list".into());
    let root: Root = serde_json::from_slice(bytes).map_err(|_| malformed())?;
    if !matches!(root.list, 1 | 2) || !digest_ok(&root.tree) {
        return Err(malformed());
    }
    Ok(Some(root))
}

/// Structure of one node. Only a root may be empty; callers check that.
pub(crate) fn check_node(node: &Node) -> Result<()> {
    let bad = |what: &str| Err(Error::Integrity(format!("invalid saved folder: {what}")));
    if node.format != NODE_FORMAT {
        return bad("format");
    }
    for pair in node.entries.windows(2) {
        if pair[0].name >= pair[1].name {
            return bad("order");
        }
    }
    // Siblings may not differ only by case: with valid components and
    // strict order this is every rule a flat file list is checked for.
    // When every name is lowercase ASCII, folding changes nothing and the
    // strict order already proves the names distinct.
    let plain = node.entries.iter().all(|e| {
        e.name
            .bytes()
            .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
    });
    let mut folded = std::collections::HashSet::new();
    for entry in &node.entries {
        if entry.name.contains('/') || crate::path::validate_component(&entry.name).is_err() {
            return bad("name");
        }
        if !plain && !folded.insert(crate::path::fold(&entry.name)) {
            return Err(Error::PathCollision(entry.name.clone()));
        }
        match (&entry.tree, &entry.blob, entry.size) {
            (Some(tree), None, None)
                if digest_ok(tree) && entry.executable.is_none() && entry.mode.is_none() => {}
            (None, Some(blob), Some(_)) if digest_ok(blob) => {
                crate::modes::validate_flags(entry.executable, entry.mode)?;
            }
            _ => return bad("entry"),
        }
    }
    Ok(())
}

/// A node at `depth`: never empty below the root (empty folders are not
/// history), never deeper than any valid path.
pub(crate) fn inner(load: Loader<'_>, digest: &str, depth: usize) -> Result<Rc<Node>> {
    if depth > MAX_DEPTH {
        return Err(Error::Integrity("saved folders nest too deeply".into()));
    }
    let node = load(digest)?;
    if depth > 0 && node.entries.is_empty() {
        return Err(Error::Integrity(
            "invalid saved folder: empty folder".into(),
        ));
    }
    Ok(node)
}

pub(crate) type Loader<'a> = &'a dyn Fn(&str) -> Result<Rc<Node>>;

/// Expands the tree `top` through `load` (which must verify each node's
/// checksum and structure, as `Store::tree_node` and `parse_node` do).
pub(crate) fn expand_with(root: &Root, load: Loader<'_>) -> Result<Manifest> {
    let mut entries = Vec::new();
    collect(
        load,
        &root.tree,
        "",
        0,
        &mut entries,
        &mut Budget::default(),
    )?;
    // `collect` emits path order; sort only if that ever did not hold.
    if !entries.is_sorted_by(|a, b| a.path < b.path) {
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    }
    let manifest = Manifest {
        format: root.list,
        entries,
    };
    // Every node passed `check_node`, which covers the flat-list rules.
    crate::path::mark_validated(&manifest);
    Ok(manifest)
}

fn collect(
    load: Loader<'_>,
    digest: &str,
    prefix: &str,
    depth: usize,
    out: &mut Vec<ManifestEntry>,
    budget: &mut Budget,
) -> Result<()> {
    let node = inner(load, digest, depth)?;
    // Full paths sort as names do, except that a folder's paths go on with
    // '/': visiting siblings by name plus '/' for folders yields path order.
    let mut order: Vec<&NodeEntry> = node.entries.iter().collect();
    if order.iter().any(|e| e.tree.is_some()) {
        order.sort_by_cached_key(|e| {
            let mut key = e.name.clone().into_bytes();
            if e.tree.is_some() {
                key.push(b'/');
            }
            key
        });
    }
    for entry in order {
        let path = if prefix.is_empty() {
            entry.name.clone()
        } else {
            format!("{prefix}/{}", entry.name)
        };
        budget.spend(&path)?;
        if entry.tree.is_none() && out.len() >= MAX_FILES {
            return Err(Error::Integrity(
                "saved file list exceeds NTV's size limit".into(),
            ));
        }
        match (&entry.tree, &entry.blob, entry.size) {
            (Some(tree), _, _) => collect(load, tree, &path, depth + 1, out, budget)?,
            (None, Some(blob), Some(size)) => out.push(ManifestEntry {
                path,
                blob: blob.clone(),
                size,
                executable: entry.executable,
                mode: entry.mode,
            }),
            _ => return Err(Error::Integrity("invalid saved folder: entry".into())),
        }
    }
    Ok(())
}

/// Verifies and parses node bytes read for `digest`.
pub(crate) fn parse_node(digest: &str, bytes: &[u8]) -> Result<Rc<Node>> {
    if bytes.len() > crate::trees_limits::MAX_NODE_BYTES {
        return Err(Error::Integrity(
            "saved folder exceeds NTV's size limit".into(),
        ));
    }
    if !digest_ok(digest) || blake3::hash(bytes).to_hex().as_str() != digest {
        return Err(Error::Integrity("saved folder checksum mismatch".into()));
    }
    let node: Node = serde_json::from_slice(bytes)
        .map_err(|_| Error::Integrity("saved folder is malformed".into()))?;
    check_node(&node)?;
    Ok(Rc::new(node))
}

/// A stored manifest's flat entries from its file bytes, reading folder
/// nodes through `read` (relative store paths) when it is a format 5 root.
/// A store of `format` 4 or older may hold neither a root nor a mode (review
/// round 17: interrupted adoption must not publish one).
pub(crate) fn manifest_from_bytes(
    bytes: &[u8],
    format: u32,
    read: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<Manifest> {
    match parse_root(bytes)? {
        Some(_) if !crate::model::records_modes(format) => {
            Err(Error::Integrity("saved folders in a format 4 store".into()))
        }
        Some(root) => expand_with(&root, &|d| parse_node(d, &read(&relative(d))?)),
        None => {
            let manifest: Manifest = serde_json::from_slice(bytes)?;
            crate::path::validate_manifest(&manifest)?;
            for entry in &manifest.entries {
                crate::modes::validate(entry)?;
            }
            crate::modes::refuse_in_format(format, &manifest)?;
            Ok(manifest)
        }
    }
}

pub(crate) fn same_file(a: &NodeEntry, b: &NodeEntry) -> bool {
    a.blob == b.blob
        && a.size == b.size
        && a.executable.unwrap_or(false) == b.executable.unwrap_or(false)
        && crate::modes::same_mode(a.mode, b.mode)
}

#[cfg(test)]
#[path = "trees_tests.rs"]
mod tests;
