//! Read-only facts for the `status` dashboard.
use super::*;

/// The save this directory currently matches, as `ntv history` numbers it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LastSave {
    pub number: u64,
    pub time: String,
    pub intent: String,
}

/// Local "YYYY-MM-DD HH:MM" for a recorded RFC 3339 time.
pub fn local_minute(value: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(value).ok().map(|t| {
        t.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

impl Context {
    pub fn last_save(&self) -> Result<Option<LastSave>> {
        self.authorize_command("status")?;
        let _guard = self.read_guard()?;
        if self.is_owner() {
            let snapshot = self.store.snapshot(self.store.state()?.head)?;
            return Ok(Some(LastSave {
                number: snapshot.sequence,
                time: snapshot.created_at,
                intent: snapshot.intent,
            }));
        }
        let name = self
            .view
            .work_name
            .as_deref()
            .ok_or(Error::InvalidLocator)?;
        let current = self.store.session(name)?.current_snapshot;
        // Work views number and redact history; a task scope without history
        // access simply has no last-save line.
        let history = match self.history() {
            Ok(history) => history,
            Err(Error::OperationDenied) => return Ok(None),
            Err(e) => return Err(e),
        };
        // Only a visible save showing exactly these permitted files.
        let Some((at, true)) = self.visible_anchor(&history, current)? else {
            return Ok(None);
        };
        let e = &history[at];
        Ok(Some(LastSave {
            number: (at + 1) as u64,
            time: e.time.clone(),
            intent: e.intent.clone(),
        }))
    }
}
