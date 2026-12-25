use super::*;
use chrono::NaiveDate;

#[derive(Debug, Default)]
pub struct HistoryQuery {
    pub text: Option<String>,
    pub path: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
    pub limit: Option<usize>,
    pub offset: usize,
}

#[derive(Debug)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub next_offset: Option<usize>,
}

fn date(value: Option<&str>) -> Result<Option<NaiveDate>> {
    value
        .map(|v| {
            let parsed = NaiveDate::parse_from_str(v, "%Y-%m-%d")
                .map_err(|_| Error::Message("use dates in YYYY-MM-DD format".into()))?;
            if parsed.to_string() != v {
                return Err(Error::Message("use dates in YYYY-MM-DD format".into()));
            }
            Ok(parsed)
        })
        .transpose()
}

/// The day a history entry falls on: the local day for a person, matching
/// the local times `ntv history` shows (0.8.2); UTC for scripts (`--json`).
fn entry_day(time: &str, local: bool) -> Result<NaiveDate> {
    let at = chrono::DateTime::parse_from_rfc3339(time)
        .map_err(|_| Error::Integrity("invalid history timestamp".into()))?;
    Ok(if local {
        at.with_timezone(&chrono::Local).date_naive()
    } else {
        at.with_timezone(&chrono::Utc).date_naive()
    })
}

impl Context {
    pub fn history_query(&self, query: &HistoryQuery) -> Result<HistoryPage> {
        self.history_query_display(query, false, true)
    }

    /// Human history: newest first, case-insensitive text, optionally operation rows.
    pub fn history_query_display(
        &self,
        query: &HistoryQuery,
        human: bool,
        details: bool,
    ) -> Result<HistoryPage> {
        let path = query
            .path
            .as_ref()
            .map(|p| normalize_relative(Path::new(p), false))
            .transpose()?;
        let since = date(query.since.as_deref())?;
        let until = date(query.until.as_deref())?;
        let limit = query.limit.unwrap_or(50);
        if !(1..=1000).contains(&limit) || since.zip(until).is_some_and(|(a, b)| a > b) {
            return Err(Error::Message(
                "use a limit of 1–1000 and an ordered date range".into(),
            ));
        }
        self.authorize_command("history")?;
        let _lock = self.read_guard()?;
        if let Some(path) = &path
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
        // Stable view selectors are assigned before filtering or pagination.
        // Never match unredacted intent or include denied operation counts.
        let mut entries = self.history()?;
        if !self.is_owner() {
            for (i, entry) in entries.iter_mut().enumerate() {
                entry.sequence = (i + 1) as u64;
            }
        }
        let mut selected = Vec::new();
        if human {
            entries.reverse();
        }
        for entry in entries {
            if human && !details && !entry.saved {
                continue;
            }
            let day = entry_day(&entry.time, human)?;
            if query.text.as_ref().is_some_and(|t| {
                if human {
                    !entry.intent.to_lowercase().contains(&t.to_lowercase())
                } else {
                    !entry.intent.contains(t)
                }
            }) || since.is_some_and(|d| day < d)
                || until.is_some_and(|d| day > d)
                || path.as_ref().is_some_and(|p| {
                    !entry
                        .paths
                        .iter()
                        .any(|v| v == p || v.strip_prefix(p).is_some_and(|s| s.starts_with('/')))
                })
            {
                continue;
            }
            selected.push(entry);
        }
        let has_more = selected.len().saturating_sub(query.offset) > limit;
        Ok(HistoryPage {
            entries: selected
                .into_iter()
                .skip(query.offset)
                .take(limit)
                .collect(),
            next_offset: if has_more {
                query.offset.checked_add(limit)
            } else {
                None
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::entry_day;

    #[test]
    fn scripts_use_the_utc_day_and_people_the_local_day() {
        let time = "2026-11-17T23:30:00+00:00";
        assert_eq!(entry_day(time, false).unwrap().to_string(), "2026-11-17");
        let local = chrono::DateTime::parse_from_rfc3339(time)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(entry_day(time, true).unwrap().to_string(), local);
        assert!(entry_day("not a time", true).is_err());
    }
}
