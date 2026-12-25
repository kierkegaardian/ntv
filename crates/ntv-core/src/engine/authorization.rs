use super::*;

impl Context {
    pub fn authorize_command(&self, command: &str) -> Result<()> {
        // Install the guard before taking the lock: every subsequent mutation lock
        // rechecks current authorization, including callers of the Rust interface.
        *self.store.authorization.borrow_mut() = Some((self.view.id, command.into()));
        self.store.check_view_access(self.view.id, Some(command))?;
        if matches!(
            command,
            "status"
                | "diff"
                | "history"
                | "verify"
                | "read"
                | "list"
                | "search"
                | "inspect"
                | "works"
                | "sessions"
                | "conflicts"
                | "review"
                | "messages"
                | "archives"
                | "usage"
        ) {
            self.store.require_settled()?;
        }
        Ok(())
    }

    pub fn read_guard(&self) -> Result<crate::store::StoreLock> {
        self.store.lock()
    }

    pub(super) fn view_policy(&self) -> Result<Policy> {
        self.store.view_policy(&self.view)
    }
}
