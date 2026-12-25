use super::adopt_git_process::{object_id, run};
use crate::{Error, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Item {
    pub mode: String,
    pub object: String,
    pub stage: u8,
}

pub(super) fn records(bytes: &[u8]) -> Result<Vec<&str>> {
    if !bytes.is_empty() && !bytes.ends_with(&[0]) {
        return Err(Error::Integrity("unterminated Git inventory".into()));
    }
    bytes
        .split(|b| *b == 0)
        .filter(|v| !v.is_empty())
        .map(|v| std::str::from_utf8(v).map_err(|_| Error::UnsafePath("non-UTF8 Git path".into())))
        .collect()
}

pub(super) fn path(value: &str) -> Result<()> {
    if crate::path::normalize_relative(Path::new(value), false)
        .map_err(|_| Error::UnsafePath("unsupported Git path".into()))?
        != value
    {
        return Err(Error::UnsafePath("noncanonical Git path".into()));
    }
    Ok(())
}

pub(super) fn items(bytes: &[u8], index: bool) -> Result<BTreeMap<String, Vec<Item>>> {
    let mut result = BTreeMap::<String, Vec<Item>>::new();
    for record in records(bytes)? {
        let (fields, name) = record
            .split_once('\t')
            .ok_or_else(|| Error::Integrity("malformed Git inventory".into()))?;
        path(name)?;
        let fields: Vec<_> = fields.split(' ').collect();
        if fields.len() != 3 || !["100644", "100755", "120000", "160000"].contains(&fields[0]) {
            return Err(Error::Integrity("unsupported Git inventory entry".into()));
        }
        let (object, stage) = if index {
            (
                fields[1],
                fields[2]
                    .parse::<u8>()
                    .map_err(|_| Error::Integrity("invalid Git index stage".into()))?,
            )
        } else {
            if !["blob", "commit"].contains(&fields[1]) {
                return Err(Error::Integrity("unsupported Git entry type".into()));
            }
            (fields[2], 0)
        };
        object_id(object)?;
        if stage > 3 {
            return Err(Error::Integrity("invalid Git index stage".into()));
        }
        let entries = result.entry(name.into()).or_default();
        if entries.iter().any(|e| e.stage == stage) {
            return Err(Error::Integrity("duplicate Git index stage".into()));
        }
        entries.push(Item {
            mode: fields[0].into(),
            object: object.into(),
            stage,
        });
        if result.len() > 100_000 {
            return Err(Error::Message("Git inventory path limit exceeded".into()));
        }
    }
    crate::path::validate_portable_collisions(result.keys().map(String::as_str))
        .map_err(|_| Error::UnsafePath("colliding Git paths".into()))?;
    Ok(result)
}

pub(super) fn saved(root: &Path) -> Result<(bool, BTreeMap<String, Vec<Item>>)> {
    let references = run(root, &["show-ref", "--head"], vec![], &[0, 1])?;
    let references = std::str::from_utf8(&references)
        .map_err(|_| Error::Integrity("invalid Git references".into()))?;
    let mut found = false;
    for line in references.lines() {
        let (id, name) = line
            .split_once(' ')
            .ok_or_else(|| Error::Integrity("invalid Git references".into()))?;
        object_id(id)?;
        found |= name == "HEAD";
    }
    if found {
        return Ok((
            true,
            items(
                &run(
                    root,
                    &["ls-tree", "-r", "--full-tree", "-z", "HEAD"],
                    vec![],
                    &[0],
                )?,
                false,
            )?,
        ));
    }
    let head = std::fs::read_to_string(root.join("metadata/HEAD"))?;
    let branch = head
        .strip_prefix("ref: refs/heads/")
        .ok_or_else(|| Error::Integrity("missing or invalid saved Git state".into()))?;
    let branch = branch.strip_suffix('\n').unwrap_or(branch);
    let name = format!("refs/heads/{branch}");
    run(root, &["check-ref-format", &name], vec![], &[0])?;
    // show-ref checked every existing reference; a valid absent branch is unborn.
    if references.lines().any(|l| l.ends_with(&format!(" {name}"))) {
        return Err(Error::Integrity(
            "saved Git state could not be resolved".into(),
        ));
    }
    Ok((false, BTreeMap::new()))
}

pub(super) fn intent_to_add(root: &Path) -> Result<BTreeSet<String>> {
    let names = |flag| -> Result<BTreeSet<String>> {
        let data = run(
            root,
            &[
                "diff",
                "--cached",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                flag,
            ],
            vec![],
            &[0],
        )?;
        records(&data)?
            .into_iter()
            .map(|n| {
                path(n)?;
                Ok(n.to_owned())
            })
            .collect()
    };
    let visible = names("--ita-visible-in-index")?;
    let hidden = names("--ita-invisible-in-index")?;
    Ok(visible.difference(&hidden).cloned().collect())
}

pub(super) fn sizes(root: &Path, ids: &BTreeSet<String>) -> Result<BTreeMap<String, u64>> {
    let input = ids.iter().map(|s| format!("{s}\n")).collect::<String>();
    let output = run(
        root,
        &["cat-file", "--batch-check"],
        input.into_bytes(),
        &[0],
    )?;
    let output = std::str::from_utf8(&output)
        .map_err(|_| Error::Integrity("invalid Git object header".into()))?;
    let mut result = BTreeMap::new();
    let mut total = 0u64;
    for line in output.lines() {
        let fields: Vec<_> = line.split(' ').collect();
        if fields.len() != 3 || fields[1] != "blob" || !ids.contains(fields[0]) {
            return Err(Error::Integrity(
                "saved Git blob is missing or unsupported".into(),
            ));
        }
        let size = fields[2]
            .parse::<u64>()
            .map_err(|_| Error::Integrity("invalid Git blob size".into()))?;
        total = total
            .checked_add(size)
            .ok_or_else(|| Error::Integrity("Git blob sizes overflow".into()))?;
        if size > super::adopt_preview::PREVIEW_FILE_LIMIT
            || total > super::adopt_preview::PREVIEW_TOTAL_LIMIT
        {
            return Err(Error::Message("Git saved-content limit exceeded".into()));
        }
        if result.insert(fields[0].into(), size).is_some() {
            return Err(Error::Integrity("duplicate Git object header".into()));
        }
    }
    if result.len() != ids.len() {
        return Err(Error::Integrity("incomplete Git object headers".into()));
    }
    Ok(result)
}
