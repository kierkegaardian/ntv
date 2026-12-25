//! Building format 5 folder nodes from a flat saved list (`trees`), in memory
//! and within `trees_limits`, before anything is written.
use std::collections::BTreeMap;

use crate::model::{Manifest, ManifestEntry};
use crate::trees::{NODE_FORMAT, Node, NodeEntry};
use crate::{Error, Result};

enum Child<'a> {
    File(&'a ManifestEntry),
    Folder(BTreeMap<&'a str, Child<'a>>),
}

/// Every node of `manifest` (bottom-up, root last) with its bytes and digest.
pub(crate) fn build(manifest: &Manifest) -> Result<Vec<(String, Vec<u8>)>> {
    crate::trees_limits::within_limits(manifest)?;
    let mut top: BTreeMap<&str, Child<'_>> = BTreeMap::new();
    for entry in &manifest.entries {
        let mut folder = &mut top;
        let mut parts = entry.path.split('/').peekable();
        while let Some(name) = parts.next() {
            if parts.peek().is_none() {
                if folder.insert(name, Child::File(entry)).is_some() {
                    return Err(Error::Integrity("duplicate manifest path".into()));
                }
                break;
            }
            let child = folder
                .entry(name)
                .or_insert_with(|| Child::Folder(BTreeMap::new()));
            folder = match child {
                Child::Folder(inner) => inner,
                Child::File(_) => return Err(Error::PathCollision(entry.path.clone())),
            };
        }
    }
    let mut out = Vec::new();
    encode(&top, &mut out)?;
    Ok(out)
}

fn encode(folder: &BTreeMap<&str, Child<'_>>, out: &mut Vec<(String, Vec<u8>)>) -> Result<String> {
    let mut entries = Vec::with_capacity(folder.len());
    for (name, child) in folder {
        entries.push(match child {
            Child::File(e) => NodeEntry {
                name: (*name).to_owned(),
                tree: None,
                blob: Some(e.blob.clone()),
                size: Some(e.size),
                executable: e.executable,
                mode: e.mode,
            },
            Child::Folder(inner) => NodeEntry {
                name: (*name).to_owned(),
                tree: Some(encode(inner, out)?),
                blob: None,
                size: None,
                executable: None,
                mode: None,
            },
        });
    }
    let bytes = serde_json::to_vec(&Node {
        format: NODE_FORMAT,
        entries,
    })?;
    if bytes.len() > crate::trees_limits::MAX_NODE_BYTES {
        return Err(Error::Message(
            "a folder has too many entries for one save (format 5 stores at most 32 MiB of \
             names per folder, about 250,000 entries)"
                .into(),
        ));
    }
    let digest = blake3::hash(&bytes).to_hex().to_string();
    out.push((digest.clone(), bytes));
    Ok(digest)
}
