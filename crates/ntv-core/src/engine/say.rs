//! `ntv say`: one conversation for everybody who works on a project: its
//! owner, the agents, and in a synced project the rest of the team. A
//! message is a history record that changes no file.
use super::*;
use crate::model::MessageOrigin;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    /// Its place in the conversation as this computer has it, from 1.
    pub number: u64,
    pub time: String,
    pub by: String,
    /// Whose agent `by` is, when it works on somebody else's computer.
    pub with: Option<String>,
    pub text: String,
}

pub(crate) fn valid_message(text: &str) -> bool {
    text.len() <= super::review_actions::MAX_NOTE && !text.contains('\0') && !text.trim().is_empty()
}

/// Whose computer a message was said on, if that is somebody else's.
fn elsewhere<'a>(op: &'a Operation, owner: &str) -> Option<&'a str> {
    let from = op.message.as_ref().and_then(|m| m.from.as_deref());
    from.filter(|from| *from != owner)
}

impl Context {
    pub fn say(&self, text: &str) -> Result<()> {
        self.authorize_command("say")?;
        self.require_writable()?;
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Message("there is nothing to say".into()));
        }
        if !valid_message(text) {
            return Err(Error::Message(format!(
                "a message is at most {} bytes of text",
                super::review_actions::MAX_NOTE
            )));
        }
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let origin = MessageOrigin {
            id: Uuid::new_v4(),
            from: None,
        };
        self.record_message(&self.view.principal, text, Store::now(), origin)
    }

    /// One more history record; the store is locked.
    pub(super) fn record_message(
        &self,
        by: &str,
        text: &str,
        time: String,
        origin: MessageOrigin,
    ) -> Result<()> {
        let state = self.store.state()?;
        let attribution = match origin.from {
            None => self.store.operation_attribution()?,
            Some(_) => None,
        };
        let operation = Operation {
            message: Some(origin),
            combined: None,
            navigation: None,
            evidence: None,
            attribution,
            format: FORMAT_VERSION,
            sequence: state.next_operation,
            actor: by.into(),
            action: "say".into(),
            intent: text.into(),
            time,
            affected_paths: Vec::new(),
            base_state: Some(state.head),
            resulting_state: Some(state.head),
        };
        let mut resulting_state = state.clone();
        resulting_state.transaction_version += 1;
        resulting_state.next_operation += 1;
        self.store.apply_transaction(JournalPayload {
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state,
            required_files: vec![self.store.install_operation(&operation)?],
            updates: Vec::new(),
            materialization: None,
            locator_updates: Vec::new(),
            publication: None,
        })
    }

    /// The conversation, oldest first, and how many of its last messages are
    /// new here: by others, after this person's or agent's own last message
    /// or save.
    pub fn conversation(&self) -> Result<(Vec<Message>, usize)> {
        self.authorize_command("messages")?;
        let _lock = self.read_guard()?;
        let owner = &self.project.owner;
        let mut messages: Vec<Message> = Vec::new();
        let mut new = 0;
        for op in self.all_operations()? {
            let from = elsewhere(&op, owner);
            let own = op.actor == self.view.principal && from.is_none();
            if own && matches!(op.action.as_str(), "say" | "save" | "save_work") {
                new = 0;
            }
            if op.action != "say" {
                continue;
            }
            new += usize::from(!own);
            messages.push(Message {
                number: messages.len() as u64 + 1,
                with: from.filter(|from| **from != op.actor).map(str::to_owned),
                time: op.time,
                by: op.actor,
                text: op.intent,
            });
        }
        Ok((messages, new))
    }

    /// Only the new ones; none where this directory may not see them, or in
    /// a history of a format that cannot have any yet.
    pub fn new_messages(&self) -> Result<Vec<Message>> {
        match self.conversation() {
            Ok((mut messages, new)) => Ok(messages.split_off(messages.len() - new)),
            Err(Error::OperationDenied | Error::UpgradeRequired) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }
}
