use crate::handoff::HandoffRecord;
use crate::store::Store;
use crate::{Error, Result};

impl Store {
    pub(crate) fn handoff_continuation(&self) -> Result<bool> {
        let Some(spec) = self.request.borrow().clone() else {
            return Ok(false);
        };
        if !matches!(spec.command.as_str(), "session_issue" | "session_replace") {
            return Ok(false);
        }
        let path = format!("handoffs/{}/{}.json", spec.view, spec.id);
        if !self.root.join(&path).try_exists()? {
            return Ok(false);
        }
        let h: HandoffRecord = self.read_json(path)?;
        if h.fingerprint != spec.fingerprint
            || h.owner_view != spec.view
            || Some(h.instance_id) != self.project()?.instance_id
        {
            return Err(Error::RequestMismatch);
        }
        // The original expectation was accepted before creating this durable
        // owner request. Continuation rechecks/recomputes all current task and
        // project inputs from its retained capture rather than accepting stale data.
        Ok(!h.completed)
    }
}
