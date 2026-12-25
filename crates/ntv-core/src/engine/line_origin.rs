//! `ntv read FILE --saves`: which save each line of a text file came from.
//!
//! The project's line of saves is walked back from the chosen one. A line
//! belongs to the save where it first differs from the one before. Content
//! that comes back later (an undo, a file put back by hand) keeps the saves
//! it had, and a file that was only moved is followed under its old name.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct OriginSave {
    pub number: u64,
    pub time: String,
    pub actor: String,
    pub intent: String,
}

#[derive(Debug, serde::Serialize)]
pub struct OriginLine {
    /// Number of the save it came from; `None`: older than the history that
    /// is still here (its content is in an archive).
    pub save: Option<u64>,
    pub text: String,
}

#[derive(Debug, serde::Serialize)]
pub struct LineOrigins {
    pub lines: Vec<OriginLine>,
    /// Every save named by a line, oldest first.
    pub saves: Vec<OriginSave>,
}

/// One content of the file and the oldest save, in one unbroken stretch,
/// that had it. `entry` is `None` where the file did not exist.
struct Stretch {
    save: OriginSave,
    entry: Option<ManifestEntry>,
}

/// For each line of `new`: its place in `old`, or `None` when it is new.
fn places(old: &str, new: &str) -> Vec<Option<usize>> {
    let mut options = diffy::DiffOptions::new();
    // Longer than any text looked at: one hunk with every line in it.
    options.set_context_len(1 << 20);
    let patch = options.create_patch(old, new);
    if patch.hunks().is_empty() {
        return (0..new.split_inclusive('\n').count()).map(Some).collect();
    }
    let mut found = Vec::new();
    let mut at = 0;
    for line in patch.hunks().iter().flat_map(|h| h.lines()) {
        match line {
            diffy::Line::Context(_) => {
                found.push(Some(at));
                at += 1;
            }
            diffy::Line::Delete(_) => at += 1,
            diffy::Line::Insert(_) => found.push(None),
        }
    }
    found
}

impl Context {
    /// The lines of `path` as saved in `selector` (`None`: the last save).
    pub fn line_origins(&self, path: &Path, selector: Option<&str>) -> Result<LineOrigins> {
        let path = normalize_relative(path, false)?;
        self.authorize_command("read")?;
        self.require_owner()?;
        let _lock = self.read_guard()?;
        let start = self.resolve_state(selector.unwrap_or("current"))?;
        let stretches = self.stretches(path, start)?;
        let first = stretches.first().and_then(|s| s.entry.as_ref());
        let first = first.ok_or(Error::Unavailable)?;
        let text = self.saved_text(first)?.ok_or_else(|| {
            Error::Message("only text files of up to 1 MiB can be told apart line by line".into())
        })?;
        let mut origins: Vec<Option<u64>> = vec![None; text.split_inclusive('\n').count()];
        // (line of the result, line of the stretch looked at)
        let mut open: Vec<(usize, usize)> = (0..origins.len()).map(|i| (i, i)).collect();
        let mut newer = text.clone();
        let mut at = 0;
        while !open.is_empty() {
            let blob = |i: usize| stretches[i].entry.as_ref().map(|e| &e.blob);
            // The same content earlier on: these lines are from then.
            let same = (at..stretches.len()).rev().find(|i| blob(*i) == blob(at));
            at = same.unwrap_or(at);
            let number = stretches[at].save.number;
            let older = match stretches.get(at + 1).and_then(|s| s.entry.as_ref()) {
                None => None,
                Some(entry) => match self.saved_text(entry) {
                    Err(Error::HistoryArchived) => break,
                    // It was not text then: every line here is newer.
                    other => other?,
                },
            };
            let places = match &older {
                Some(older) => places(older, &newer),
                None => vec![None; newer.split_inclusive('\n').count()],
            };
            open.retain_mut(|(line, here)| match places[*here] {
                Some(earlier) => {
                    *here = earlier;
                    true
                }
                None => {
                    origins[*line] = Some(number);
                    false
                }
            });
            newer = older.unwrap_or_default();
            at += 1;
        }
        let mut saves: Vec<OriginSave> = stretches
            .into_iter()
            .map(|s| s.save)
            .filter(|s| origins.contains(&Some(s.number)))
            .collect();
        saves.sort_by_key(|s| s.number);
        let lines = text.split_inclusive('\n').zip(origins);
        let lines = lines.map(|(text, save)| OriginLine {
            save,
            text: text.strip_suffix('\n').unwrap_or(text).to_owned(),
        });
        Ok(LineOrigins {
            lines: lines.collect(),
            saves,
        })
    }

    fn saved_text(&self, entry: &ManifestEntry) -> Result<Option<String>> {
        if entry.size > merge::TEXT_LIMIT {
            return Ok(None);
        }
        let bytes = self.store.blob(&entry.blob)?;
        Ok(match merge::text_eligible(&bytes) {
            true => String::from_utf8(bytes).ok(),
            false => None,
        })
    }

    /// The contents the file had, newest first.
    fn stretches(&self, mut path: String, start: Uuid) -> Result<Vec<Stretch>> {
        let mut found: Vec<Stretch> = Vec::new();
        let mut newer: Option<String> = None;
        let mut cursor = Some(start);
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            let mut entry = self.saved_entry(&snapshot.manifest, &path)?;
            if entry.is_none()
                && let Some(newer) = &newer
                && let Some(Stretch { entry: Some(e), .. }) = found.last()
                && let Some(moved) = self.moved_from(&snapshot.manifest, newer, e)?
            {
                path.clone_from(&moved.path);
                entry = Some(moved);
            }
            let save = OriginSave {
                number: snapshot.sequence,
                time: snapshot.created_at,
                actor: snapshot.actor,
                intent: snapshot.intent,
            };
            let blob = |e: &Option<ManifestEntry>| e.as_ref().map(|e| e.blob.clone());
            match found.last_mut() {
                Some(last) if blob(&last.entry) == blob(&entry) => last.save = save,
                _ => found.push(Stretch { save, entry }),
            }
            cursor = snapshot.parent;
            newer = Some(snapshot.manifest);
        }
        Ok(found)
    }

    fn saved_entry(&self, manifest: &str, path: &str) -> Result<Option<ManifestEntry>> {
        if let Some(root) = self.store.manifest_root(manifest)? {
            return self.store.tree_entry(&root.tree, path);
        }
        let entries = self.store.manifest(manifest)?.entries;
        Ok(entries.into_iter().find(|e| e.path == path))
    }

    /// The file that had the content of `entry` in `before` and is gone in
    /// `after`, where `entry` appears.
    fn moved_from(
        &self,
        before: &str,
        after: &str,
        entry: &ManifestEntry,
    ) -> Result<Option<ManifestEntry>> {
        if entry.size == 0 {
            return Ok(None);
        }
        for path in self.store.manifest_changes(before, after)? {
            if let Some(old) = self.saved_entry(before, &path)?
                && old.blob == entry.blob
                && self.saved_entry(after, &path)?.is_none()
            {
                return Ok(Some(old));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::places;

    #[test]
    fn each_line_is_found_in_the_older_text_or_is_new() {
        assert_eq!(
            places("a\nb\nc\n", "a\nb\nc\n"),
            [Some(0), Some(1), Some(2)]
        );
        assert_eq!(places("a\nb\nc\n", "a\nx\nc\n"), [Some(0), None, Some(2)]);
        assert_eq!(places("a\nb\nc\n", "c\n"), [Some(2)]);
        assert_eq!(places("", "a\n"), [None]);
        assert_eq!(places("a\n", ""), []);
        // The last line gains its line break.
        assert_eq!(places("a\nb", "a\nb\n"), [Some(0), None]);
        // Far apart: everything between counts too.
        let long: String = (0..5000).map(|n| format!("{n}\n")).collect();
        let changed = format!("first\n{long}last\n");
        let found = places(&long, &changed);
        assert_eq!(
            (found[0], found[1], found[5000], found[5001]),
            (None, Some(0), Some(4999), None)
        );
    }
}
