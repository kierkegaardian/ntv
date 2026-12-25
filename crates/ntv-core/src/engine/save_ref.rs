//! Human save references: `#12`, `2 saves ago`, `yesterday 15:00`, intent text.
//!
//! Every form resolves to a saved state the caller could already name by its
//! history number. Intent text matches only visible (redacted) history.
use super::*;
use crate::error::SaveCandidate;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};

#[derive(Debug, PartialEq)]
pub(super) enum SaveRef {
    /// `#N`: the number shown by `ntv history`.
    Number(u64),
    /// `N saves ago`: N steps back from the current save.
    Ago(u64),
    /// The newest save made strictly before this instant.
    Before(DateTime<Utc>),
}

const MAX_CANDIDATES: usize = 20;

fn local(date: NaiveDate, time: NaiveTime) -> Result<DateTime<Utc>> {
    Local
        .from_local_datetime(&NaiveDateTime::new(date, time))
        .single()
        .map(|t| t.with_timezone(&Utc))
        .ok_or_else(|| {
            Error::Message(
                "that local time is skipped or repeated by a clock change; use another time or #N"
                    .into(),
            )
        })
}

fn day(word: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(word, "%Y-%m-%d")
        .ok()
        .filter(|d| d.format("%Y-%m-%d").to_string() == word)
}

fn minute(word: &str) -> Option<NaiveTime> {
    let (h, m) = word.split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// Parse a structured reference. `None` means "not structured": callers try a
/// plain history number and then intent text.
pub(super) fn parse(selector: &str, now: DateTime<Local>) -> Result<Option<SaveRef>> {
    let text = selector.trim();
    if let Some(number) = text.strip_prefix('#') {
        return match number.parse::<u64>() {
            Ok(n) if number.bytes().all(|b| b.is_ascii_digit()) => Ok(Some(SaveRef::Number(n))),
            _ => Err(Error::UnknownState(selector.into())),
        };
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    let today = now.date_naive();
    let midnight = NaiveTime::MIN;
    let next_minute = |date: NaiveDate, time: NaiveTime| -> Result<DateTime<Utc>> {
        Ok(local(date, time)? + Duration::minutes(1))
    };
    let before = match words.as_slice() {
        [n, "save" | "saves", "ago"] if n.bytes().all(|b| b.is_ascii_digit()) => {
            let n = n
                .parse()
                .map_err(|_| Error::UnknownState(selector.into()))?;
            return Ok(Some(SaveRef::Ago(n)));
        }
        ["yesterday"] => local(today, midnight)?,
        ["yesterday", t] => match minute(t) {
            Some(t) => next_minute(today - Duration::days(1), t)?,
            None => return Ok(None),
        },
        ["today", t] => match minute(t) {
            Some(t) => next_minute(today, t)?,
            None => return Ok(None),
        },
        [d] => match (day(d), minute(d)) {
            (Some(d), _) => local(d + Duration::days(1), midnight)?,
            (None, Some(t)) => next_minute(today, t)?,
            _ => return Ok(None),
        },
        [d, t] => match (day(d), minute(t)) {
            (Some(d), Some(t)) => next_minute(d, t)?,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    Ok(Some(SaveRef::Before(before)))
}

fn instant(value: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| Error::Integrity("invalid history timestamp".into()))
}

impl Context {
    /// Resolve a structured reference, or `None` for plain numbers and intent.
    pub(super) fn resolve_save_ref(&self, selector: &str, current: Uuid) -> Result<Option<Uuid>> {
        let Some(reference) = parse(selector, Local::now())? else {
            return Ok(None);
        };
        Ok(Some(match reference {
            SaveRef::Number(n) => self.resolve_state(&n.to_string())?,
            SaveRef::Ago(n) if !self.is_owner() => self.visible_ago(current, n, selector)?,
            SaveRef::Ago(n) => {
                let mut id = current;
                for _ in 0..n {
                    id = self
                        .store
                        .snapshot(id)?
                        .parent
                        .ok_or_else(|| Error::UnknownState(selector.into()))?;
                }
                id
            }
            SaveRef::Before(limit) if self.is_owner() => {
                let mut cursor = Some(current);
                loop {
                    let id = cursor.ok_or_else(|| Error::UnknownState(selector.into()))?;
                    let snapshot = self.store.snapshot(id)?;
                    if instant(&snapshot.created_at)? < limit {
                        break id;
                    }
                    cursor = snapshot.parent;
                }
            }
            SaveRef::Before(limit) => {
                // Visible saves at or before this view's current save, newest
                // first; skip any this view's line of saves cannot reach.
                let sequence = self.store.snapshot(current)?.sequence;
                let history = self.history()?;
                let mut found = None;
                for (i, entry) in history.iter().enumerate().rev() {
                    if entry.sequence > sequence || instant(&entry.time)? >= limit {
                        continue;
                    }
                    match self.resolve_state(&(i + 1).to_string()) {
                        Ok(id) => {
                            found = Some(id);
                            break;
                        }
                        Err(Error::UnknownState(_)) => {}
                        Err(e) => return Err(e),
                    }
                }
                found.ok_or_else(|| Error::UnknownState(selector.into()))?
            }
        }))
    }

    /// The newest visible save at or before `current` (its history index) and
    /// whether this view's permitted files are identical in both. A save that
    /// also changed hidden paths is not visible, yet changed what is shown.
    pub(super) fn visible_anchor(
        &self,
        history: &[HistoryEntry],
        current: Uuid,
    ) -> Result<Option<(usize, bool)>> {
        // One walk of this view's line instead of resolving through history
        // again (status runs this on every call in a work view).
        let mut line = std::collections::HashMap::new();
        let mut cursor = Some(current);
        while let Some(id) = cursor {
            let snapshot = self.store.snapshot(id)?;
            line.insert(snapshot.sequence, id);
            cursor = snapshot.parent;
        }
        let sequence = self.store.snapshot(current)?.sequence;
        let Some(at) = history
            .iter()
            .rposition(|e| e.sequence <= sequence && e.action != "save_receipt")
        else {
            return Ok(None);
        };
        let same = match line.get(&history[at].sequence) {
            Some(id) => self.projected(*id)? == self.projected(current)?,
            None => false,
        };
        Ok(Some((at, same)))
    }

    fn projected(&self, id: Uuid) -> Result<Manifest> {
        Ok(project(
            &self.store.snapshot_manifest(id)?,
            &self.view_policy()?,
            &self.project.owner,
            &self.view.principal,
        ))
    }

    /// `n` saves back through this work view's visible history only, so hidden
    /// project saves are neither counted nor reachable.
    pub(super) fn visible_ago(&self, current: Uuid, n: u64, selector: &str) -> Result<Uuid> {
        let unknown = || Error::UnknownState(selector.into());
        if n == 0 {
            return Ok(current);
        }
        let history = self.history()?;
        // When the newest visible save shows exactly the current files it is
        // "now"; otherwise it is already one save back.
        let start = match self.visible_anchor(&history, current)? {
            Some((at, true)) => at,
            Some((at, false)) => at + 1,
            None => return Err(unknown()),
        };
        let mut left = n;
        for i in (0..start).rev() {
            match self.resolve_state(&(i + 1).to_string()) {
                Ok(id) if left == 1 => return Ok(id),
                Ok(_) => left -= 1,
                Err(Error::UnknownState(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Err(unknown())
    }

    /// Match intent text against visible history: exact (ignoring case) first,
    /// then substring. Several matches fail with the candidates and change nothing.
    pub(super) fn resolve_intent(&self, selector: &str) -> Result<Uuid> {
        let wanted = selector.trim().to_lowercase();
        if wanted.is_empty() {
            return Err(Error::UnknownState(selector.into()));
        }
        let owner = self.is_owner();
        // Only saves this view can refer to compete: an exact match on a
        // metadata entry must not hide a saved substring match.
        let entries: Vec<(u64, HistoryEntry)> = self
            .history()?
            .into_iter()
            .enumerate()
            .map(|(i, e)| (if owner { e.sequence } else { (i + 1) as u64 }, e))
            .filter(|(_, e)| e.saved)
            .collect();
        let exact: Vec<_> = entries
            .iter()
            .filter(|(_, e)| e.intent.trim().to_lowercase() == wanted)
            .collect();
        let pool = if exact.is_empty() {
            entries
                .iter()
                .filter(|(_, e)| e.intent.to_lowercase().contains(&wanted))
                .collect()
        } else {
            exact
        };
        let mut matches = Vec::new();
        for (number, entry) in pool.into_iter().rev() {
            if matches.len() > MAX_CANDIDATES {
                break;
            }
            // Metadata-only operations have no saved state of their own.
            match self.resolve_state(&number.to_string()) {
                Ok(id) => matches.push((id, *number, entry)),
                Err(Error::UnknownState(_)) => {}
                Err(e) => return Err(e),
            }
        }
        match matches.as_slice() {
            [] => Err(Error::UnknownState(selector.into())),
            [(id, _, _)] => Ok(*id),
            many => {
                for (_, _, e) in many.iter() {
                    instant(&e.time)?; // candidates are shown with local times
                }
                Err(Error::AmbiguousSave(
                    selector.into(),
                    many.iter()
                        .take(MAX_CANDIDATES)
                        .map(|(_, number, e)| SaveCandidate {
                            number: *number,
                            time: e.time.clone(),
                            intent: e.intent.clone(),
                        })
                        .collect(),
                ))
            }
        }
    }
}

#[cfg(test)]
#[path = "save_ref_tests.rs"]
mod tests;
