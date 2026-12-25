//! `ntv say`: the project's one conversation, and the new messages that
//! `ntv status` and `ntv save` show.
use crate::dispatch::Scope;
use crate::output::{Output, escaped, shown_line};
use ntv_core::{Context, Error, Message, TeamNews};
use serde_json::{Value, json};
use std::path::Path;

/// Messages shown by `ntv say` alone, and as new ones elsewhere.
const SHOWN: usize = 20;
const NEW: usize = 5;

fn lines(m: &Message, indent: &str) -> ntv_core::Result<Vec<String>> {
    let time = crate::status_view::local_time(&m.time)?;
    let mut text = m.text.lines().map(shown_line);
    let first = text.next().unwrap_or_default();
    let by = match &m.with {
        Some(person) => format!("{}, with {}", escaped(&m.by), escaped(person)),
        None => escaped(&m.by),
    };
    let mut lines = vec![format!("{indent}{by} ({time}): {first}")];
    lines.extend(text.map(|line| format!("{indent}  {line}")));
    Ok(lines)
}

pub fn run(c: &Context, text: Option<&str>) -> ntv_core::Result<Output> {
    if let Some(text) = text {
        c.say(text)?;
        return Ok(Output::done(json!({"said":text.trim()}), "Said."));
    }
    let (messages, new) = c.conversation()?;
    if messages.is_empty() {
        return Ok(Output::done(
            json!({"messages":[],"new":0}),
            "Nobody has said anything yet. To begin: ntv say \"...\"",
        ));
    }
    let mut out = Vec::new();
    let earlier = messages.len().saturating_sub(SHOWN);
    if earlier > 0 {
        out.push(format!("({earlier} earlier: ntv --json say)"));
    }
    for m in &messages[earlier..] {
        out.extend(lines(m, "")?);
    }
    Ok(Output::done(
        json!({"messages":messages,"new":new}),
        out.join("\n"),
    ))
}

/// In a project that several computers have: brings in what was said there
/// and passes on what was said here. `None`: there is nobody to reach.
pub fn exchange(cwd: &Path, scope: &Scope) -> Option<ntv_core::Result<TeamNews>> {
    let context = match scope.pin {
        Some(view) => Context::discover_pinned_for(cwd, view, true, scope.link.as_deref(), "say"),
        None => Context::discover_mutation_for(cwd, "say"),
    };
    match context.and_then(|c| c.talk()) {
        // Whoever may only read the conversation reads what is here.
        Err(Error::OperationDenied) => None,
        other => other.transpose(),
    }
}

/// The end of `ntv say`: whether it reached the others.
pub fn told(
    mut text: Vec<String>,
    said: bool,
    went: Option<ntv_core::Result<TeamNews>>,
    data: &mut Value,
) -> Vec<String> {
    let line = match (&went, said) {
        (None, true) => "Everybody who works on this project sees it in ntv status.".into(),
        (Some(Ok(_)), true) => {
            "It went to the others: they see it with ntv say, and when they next save.".into()
        }
        (Some(Err(e)), true) => format!(
            "The others do not have it yet; it goes along when you next save or say something: {}",
            escaped(&e.to_string())
        ),
        (Some(Err(e)), false) => format!(
            "This is what is known here; the others were not reached: {}",
            escaped(&e.to_string())
        ),
        (_, false) => String::new(),
    };
    if !line.is_empty() {
        text.push(line);
    }
    // null: only on this computer.
    data["reached"] = json!(went.as_ref().map(|went| went.is_ok()));
    text
}

/// Messages by others since this person's or agent's last message or save.
pub fn new(c: &Context) -> ntv_core::Result<Option<(String, Value)>> {
    let messages = c.new_messages()?;
    if messages.is_empty() {
        return Ok(None);
    }
    let mut out = vec![format!("New messages: {}", messages.len())];
    let earlier = messages.len().saturating_sub(NEW);
    if earlier > 0 {
        out.push(format!("  ({earlier} earlier: ntv say)"));
    }
    for m in &messages[earlier..] {
        out.extend(lines(m, "  ")?);
    }
    out.push("  Answer: ntv say \"...\"".into());
    Ok(Some((out.join("\n"), json!(messages))))
}
