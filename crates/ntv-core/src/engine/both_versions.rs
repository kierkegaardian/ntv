//! Two people changed the same part of a text file. Nobody has to choose one
//! of them: the file gets both versions, marked with whose each is, and
//! somebody who understands them makes one out of it. Until then the save
//! that has it does not go to anybody else, however it came back: by an undo
//! or a restore, under another name, or with other line endings.
use super::merge::{TEXT_LIMIT, text_eligible};
use super::*;

/// Longer than anything in the texts themselves, while they are merged.
const LONG: usize = 61;
/// What people know from other tools.
const SHORT: usize = 7;

/// Whose version it is, and what it was for: one line of plain text.
pub(super) fn label(by: &str, intent: &str) -> String {
    let words: String = intent
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(60)
        .collect();
    format!("{by}: {}", words.trim())
}

/// Both texts, each place where they do not fit marked with whose it is.
fn marked([base, ours, theirs]: [&[u8]; 3], our_label: &str, their_label: &str) -> Option<Vec<u8>> {
    let run = |marker: u8| vec![marker; LONG];
    let has = |text: &[u8], part: &[u8]| text.windows(part.len()).any(|w| w == part);
    let first = format!("{} {our_label}", "<".repeat(SHORT));
    if [ours, theirs]
        .iter()
        .any(|t| has(t, first.as_bytes()) || b"<=>".iter().any(|m| has(t, &run(*m))))
    {
        return None;
    }
    let mut options = diffy::MergeOptions::new();
    options.set_conflict_style(diffy::ConflictStyle::Merge);
    options.set_conflict_marker_length(LONG);
    let Err(merged) = options.merge_bytes(base, ours, theirs) else {
        return None;
    };
    let mut text = Vec::with_capacity(merged.len());
    for line in merged.split_inclusive(|b| *b == b'\n') {
        let line_of = |label: &str, marker: &str| format!("{}{label}\n", marker.repeat(SHORT));
        match line {
            l if l.starts_with(&run(b'<')) => text.extend(format!("{first}\n").into_bytes()),
            l if l.starts_with(&run(b'=')) => text.extend(line_of("", "=").into_bytes()),
            l if l.starts_with(&run(b'>')) => {
                text.extend(line_of(&format!(" {their_label}"), ">").into_bytes());
            }
            l => text.extend(l),
        }
    }
    Some(text)
}

/// Whether `text` has the beginning or the end of a mark: any at all, or
/// one that names a save `labels` knows. The labels tell NTV's own marks
/// from a text that is about such marks.
fn has_marks(text: &str, labels: Option<&BTreeSet<String>>) -> bool {
    let mut lines = text.lines().filter_map(|line| {
        let ends = ["<", ">"].map(|m| format!("{} ", m.repeat(SHORT)));
        let at = ends.iter().filter_map(|m| line.find(m.as_str())).min()?;
        Some(line[at + SHORT..].trim())
    });
    match labels {
        None => lines.next().is_some(),
        Some(labels) => lines.any(|label| labels.contains(label)),
    }
}

impl Context {
    /// The file with both versions of `c`, put into the store; `None` when
    /// it is not a text that both sides have, and somebody has to choose.
    pub(super) fn both_versions(
        &self,
        c: &Conflict,
        our_label: &str,
        their_label: &str,
    ) -> Result<Option<ManifestEntry>> {
        let ([ours], [theirs]) = (c.project_entries.as_slice(), c.work_entries.as_slice()) else {
            return Ok(None);
        };
        let base = match c.base_entries.as_slice() {
            [] => None,
            [base] if c.reason == "content" => Some(base),
            _ => return Ok(None),
        };
        // Permissions are nothing to put side by side in a text.
        let same = merge::same_permissions;
        let kept = match base {
            _ if same(ours, theirs) => ours,
            Some(base) if same(ours, base) => theirs,
            Some(base) if same(theirs, base) => ours,
            _ => return Ok(None),
        };
        let all = [base, Some(ours), Some(theirs)];
        if ours.path != theirs.path || all.iter().flatten().any(|e| e.size > TEXT_LIMIT) {
            return Ok(None);
        }
        let read =
            |e: Option<&ManifestEntry>| e.map_or(Ok(Vec::new()), |e| self.store.blob(&e.blob));
        let texts = [read(base)?, read(Some(ours))?, read(Some(theirs))?];
        if !texts.iter().all(|t| text_eligible(t)) {
            return Ok(None);
        }
        let [b, o, t] = &texts;
        let Some(text) = marked([b, o, t], our_label, their_label) else {
            return Ok(None);
        };
        let digest = blake3::hash(&text).to_hex().to_string();
        self.store.install_blob(&digest, &text)?;
        Ok(Some(ManifestEntry {
            path: ours.path.clone(),
            blob: digest,
            size: text.len() as u64,
            executable: kept.executable,
            mode: kept.mode,
        }))
    }

    /// Files of the project as last saved that still have both versions and
    /// that the others, who have `line` up to `from`, do not have so.
    pub(super) fn still_marked(&self, line: &[Snapshot], from: usize) -> Result<Vec<String>> {
        let files = |save: Option<&Snapshot>| {
            save.map_or(Ok(Vec::new()), |s| {
                Ok::<_, Error>(self.store.manifest(&s.manifest)?.entries)
            })
        };
        let there = files(from.checked_sub(1).and_then(|last| line.get(last)))?;
        let there: BTreeSet<_> = there.into_iter().map(|e| e.blob).collect();
        let mut left = Vec::new();
        for entry in files(line.last())? {
            // Two texts, with room for other line endings.
            if entry.size > 4 * TEXT_LIMIT || there.contains(&entry.blob) {
                continue;
            }
            let text = String::from_utf8_lossy(&self.store.blob(&entry.blob)?).into_owned();
            if has_marks(&text, None) {
                left.push((entry.path, text));
            }
        }
        if left.is_empty() {
            return Ok(Vec::new());
        }
        let mut labels = BTreeSet::new();
        for number in 1..self.store.state()?.next_operation {
            let op: Operation = serde_json::from_slice(&fs::read(self.operation_file(number))?)?;
            labels.insert(label(&op.actor, &op.intent).trim().to_owned());
        }
        left.retain(|(_, text)| has_marks(text, Some(&labels)));
        Ok(left.into_iter().map(|(path, _)| path).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(base: &str, ours: &str, theirs: &str) -> Option<String> {
        let texts = [base, ours, theirs].map(str::as_bytes);
        let text = marked(texts, "ann: faster", "ben: safer")?;
        Some(String::from_utf8(text).unwrap())
    }

    #[test]
    fn each_side_is_named_and_the_rest_of_the_file_is_merged() {
        assert_eq!(
            both(
                "a\nb\nc\nd\ne\nf\ng\n",
                "a\nb2\nc\nd\ne\nf\ng\n",
                "a\nb3\nc\nd\ne\nf\ng2\n"
            )
            .unwrap(),
            "a\n<<<<<<< ann: faster\nb2\n=======\nb3\n>>>>>>> ben: safer\nc\nd\ne\nf\ng2\n"
        );
        // Added on both sides; no new line at the end.
        assert_eq!(
            both("", "one", "two").unwrap(),
            "<<<<<<< ann: faster\none\n=======\ntwo\n>>>>>>> ben: safer\n"
        );
    }

    #[test]
    fn a_text_that_has_marks_already_is_left_to_a_person() {
        assert_eq!(both("", "<<<<<<< ann: faster\n", "two"), None);
        assert_eq!(both("", &"=".repeat(LONG), "two"), None);
        // Headings and other tools' marks are no trouble.
        let titled = "Title\n=======\n<<<<<<< HEAD\n";
        assert!(both("", titled, "two").unwrap().contains(titled));
    }

    #[test]
    fn a_mark_is_known_by_whose_it_is() {
        let labels = BTreeSet::from(["ann: faster".to_owned(), "ben: safer".to_owned()]);
        let text = both("", "one\n", "two\n").unwrap();
        let known = |text: &str| has_marks(text, Some(&labels));
        for left in [
            text.clone(),
            text.replace('\n', "\r\n"),
            text.replace('\n', "  \n    "),
            // One end of it is enough.
            text.split_once('\n').unwrap().1.to_owned(),
            text.split_once("=======").unwrap().0.to_owned(),
        ] {
            assert!(known(&left), "{left}");
        }
        assert!(!known("one\n=======\ntwo\n"));
        // A text about such marks, or one from another tool.
        let other = "<<<<<<< HEAD\none\n=======\ntwo\n>>>>>>> main\n";
        assert!(has_marks(other, None) && !known(other));
    }

    #[test]
    fn a_label_is_one_line_of_plain_text() {
        assert_eq!(label("ann", " two\nlines\u{1b}[2J "), "ann: two lines [2J");
        assert_eq!(label("ann", &"x".repeat(100)).len(), 65);
    }
}
