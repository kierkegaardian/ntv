//! What `ntv work run` needs from the project: the work directory to open
//! for writing and every NTV location the sandboxed command must not reach.
use super::*;
use crate::sandbox::Protected;

pub struct RunTarget {
    pub name: String,
    pub directory: PathBuf,
    /// Exact `.ntv` bytes before the run; compared again before saving.
    pub locator: Vec<u8>,
    /// The work's own view, which `--mcp` pins its tool calls to.
    pub view: Uuid,
    /// Its store (the link `--mcp` expects is derived from it).
    pub store: PathBuf,
    pub protected: Protected,
}

use work_run_records::{Exempt, Own, data_locations, data_roots, registered_stores, store_roots};

impl Context {
    /// Resolve active work for a sandboxed run. Fails unless the work could
    /// save now: active, current access, nothing to refresh or decide, and
    /// its directory is a real directory whose link names this work.
    pub fn run_target(&self, name: &str) -> Result<RunTarget> {
        // Only current formats: legacy ones cannot prove current access, and
        // a save afterwards would need an upgrade first.
        self.require_writable()?;
        // Everything in it is kept from the command, so it must be the right one.
        self.require_its_data_directory()?;
        let info = self.inspect(name)?;
        if info.pending_handoff.is_some() || info.status != SessionStatus::Active {
            return Err(Error::Message(format!(
                "this work cannot run a command now; {}",
                info.next_action
            )));
        }
        if self.project.format >= 3 && info.session_id.is_none() {
            return Err(Error::SessionRevoked);
        }
        if info.refresh_required {
            return Err(Error::RefreshRequired);
        }
        let session = self.visible_session(name)?;
        // The owner, or the work's own agent in its own directory; never
        // another work of the same agent.
        if !self.is_owner() && self.view.id != session.view_id {
            return Err(Error::Unavailable);
        }
        let directory = info.directory;
        // The recorded directory itself, never a link to somewhere else.
        if !fs::symlink_metadata(&directory)?.file_type().is_dir()
            || fs::canonicalize(&directory)? != directory
        {
            return Err(Error::InvalidLocator);
        }
        let locator_path = directory.join(".ntv");
        if !fs::symlink_metadata(&locator_path)?.file_type().is_file() {
            return Err(Error::InvalidLocator);
        }
        let locator = fs::read(&locator_path)?;
        let parsed: Locator =
            serde_json::from_slice(&locator).map_err(|_| Error::InvalidLocator)?;
        if parsed.project_id != self.project.id || parsed.view_id != session.view_id {
            return Err(Error::InvalidLocator);
        }
        let mut protected = Protected::default();
        for data in data_locations()? {
            protected.data(&data);
        }
        // A worker launching its own work may stand inside it; any other
        // caller directory is protected.
        let own_caller = self.view.id == session.view_id;
        let caller = if own_caller {
            Exempt::Inside
        } else {
            Exempt::No
        };
        let mut roots = vec![(self.store.root.clone(), Exempt::No)];
        roots.push((self.root.clone(), caller));
        roots.push((std::env::current_dir()?, caller));
        let own = Own {
            store: &self.store.root,
            view: session.view_id,
            name,
        };
        for data in data_locations()? {
            data_roots(&data, &mut roots)?;
        }
        let mut stores = vec![self.store.root.clone()];
        stores.extend(registered_stores()?);
        for store in &stores {
            roots.push((store.clone(), Exempt::No));
            store_roots(store, &own, &mut roots)?;
        }
        // Records exempt only the work's exact directory; only the work's own
        // agent standing inside it exempts anything below. Anything else at
        // or below the work directory stays protected and refuses the run.
        for (root, exempt) in roots {
            let left_out = match exempt {
                Exempt::No => false,
                Exempt::Exact => root == directory,
                Exempt::Inside => fs::canonicalize(&root).is_ok_and(|r| r.starts_with(&directory)),
            };
            if !left_out {
                protected.fixed(&root);
            }
        }
        Ok(RunTarget {
            name: info.name,
            directory,
            locator,
            view: session.view_id,
            store: self.store.root.clone(),
            protected,
        })
    }
}
