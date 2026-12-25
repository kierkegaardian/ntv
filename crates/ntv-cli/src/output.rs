use ntv_core::{Error, RequestReceipt};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{self, Write};

thread_local! {
    /// While set (an MCP tool call on this thread), JSON results are kept
    /// here instead of written to standard output, which carries the
    /// protocol.
    static CAPTURED: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Run `f` with this thread's JSON results captured; returns them in order.
pub fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    CAPTURED.with(|c| *c.borrow_mut() = Some(Vec::new()));
    let value = f();
    let lines = CAPTURED.with(|c| c.borrow_mut().take()).unwrap_or_default();
    (value, lines)
}

fn capturing() -> bool {
    CAPTURED.with(|c| c.borrow().is_some())
}

/// One JSON result line: captured, or written to standard output.
pub(crate) fn emit(line: String) -> io::Result<()> {
    let line = match CAPTURED.with(|c| match c.borrow_mut().as_mut() {
        Some(kept) => {
            kept.push(line);
            None
        }
        None => Some(line),
    }) {
        Some(line) => line,
        None => return Ok(()),
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{line}").and_then(|()| out.flush())
}

/// Text for people on standard output, whole or an error; never a panic.
pub fn say(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// A reader that has seen enough (`ntv history | head`) is no failure: the
/// command did its work, and its exit status says so.
pub fn unless_closed(written: io::Result<()>) -> io::Result<()> {
    match written {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// A note on standard error: best effort, so a closed or full one changes
/// neither what the command does nor its exit status.
pub fn tell(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// Text a person must have seen before they answer.
pub fn prompt(text: &str) -> io::Result<()> {
    let mut err = io::stderr().lock();
    err.write_all(text.as_bytes())?;
    err.flush()
}

pub struct Output {
    pub data: Value,
    pub text: Vec<String>,
    pub outcome: &'static str,
    pub raw: Option<Vec<u8>>,
}
impl Output {
    pub fn done(data: Value, text: impl Into<String>) -> Self {
        Self {
            data,
            text: vec![text.into()],
            outcome: "completed",
            raw: None,
        }
    }
    pub fn receipt(&self, command: &str) -> RequestReceipt {
        RequestReceipt {
            schema_version: 1,
            command: command.into(),
            outcome: self.outcome.into(),
            data: self.data.clone(),
            error: None,
        }
    }
}

/// Text safe to print: control and invisible characters are shown as
/// escapes; quotes are left as typed (`don't`, not `don\'t`).
pub fn escaped(value: &str) -> String {
    shown(value, "'\"")
}

/// A line of file content in a diff: as `escaped`, but tabs and backslashes
/// also stay as they are in the file.
pub fn shown_line(value: &str) -> String {
    shown(value, "'\"\\\t")
}

fn shown(value: &str, plain: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if plain.contains(c) {
            out.push(c);
        } else {
            out.extend(c.escape_debug());
        }
    }
    out
}

pub fn print(
    receipt: &RequestReceipt,
    text: &[String],
    raw: Option<&[u8]>,
    json_mode: bool,
) -> ntv_core::Result<u8> {
    // A captured call never writes text to standard output.
    let written = if json_mode || capturing() {
        emit(serde_json::to_string(receipt)?)
    } else if let Some(bytes) = raw {
        unless_closed(say(bytes))
    } else {
        let lines: String = text.iter().flat_map(|line| [line, "\n"]).collect();
        unless_closed(say(lines.as_bytes()))
    };
    // By now the command has done its work.
    written.map_err(|e| Error::NotShown(Box::new(e.into())))?;
    Ok(if receipt.outcome == "conflicts" {
        3
    } else if receipt.outcome == "incomplete" {
        1
    } else {
        0
    })
}

/// Best-effort line on standard error: a failure to report never panics, so
/// the exit status still carries the outcome.
macro_rules! err_line {
    ($($arg:tt)*) => {{
        let _ = writeln!(io::stderr(), $($arg)*);
    }};
}

pub fn failure(
    command: &str,
    error: &Error,
    json_mode: bool,
    request_id: Option<uuid::Uuid>,
    blocked: &ntv_core::RecoveryBlockers,
) -> u8 {
    // Candidate times are shown in local time; a malformed one is an
    // integrity failure, never printed as if valid.
    if let Error::AmbiguousSave(_, candidates) = error
        && candidates
            .iter()
            .any(|c| ntv_core::local_minute(&c.time).is_none())
    {
        let invalid = Error::Integrity("invalid history timestamp".into());
        return failure(command, &invalid, json_mode, request_id, blocked);
    }
    let (code, exit, retry, next) = crate::error_codes::classify(error);
    let message = if matches!(error, Error::Integrity(_)) {
        "stored data failed its integrity check".into()
    } else if matches!(error, Error::PathCollision(_)) {
        "a portable filename collision was found in the proposed changes".into()
    } else {
        error.to_string()
    };
    if json_mode {
        let mut data = request_id.map(|id| json!({"request_id":id}));
        if let Some(Value::Object(more)) = details(error) {
            let data = data.get_or_insert_with(|| json!({}));
            more.into_iter().for_each(|(key, value)| data[key] = value);
        }
        // After `work run`: a private temporary directory that remains.
        if let Error::RanNotSaved(_, Some(left))
        | Error::RanSaveIncomplete(_, Some(left))
        | Error::SandboxCleanup(_, Some(left)) = error
        {
            data.get_or_insert_with(|| json!({}))["temporary_left"] = json!(left.to_string_lossy());
        }
        if !blocked.paths.is_empty() {
            let d = data.get_or_insert_with(|| json!({}));
            d["blocked_paths"] = json!(blocked.paths);
            d["keep_edits_available"] = json!(blocked.keep_edits_available);
        }
        let reply = json!({"schema_version":1,"command":command,"outcome":"failed","data":data,"error":{"code":code,"message":message,"retryable":retry,"next_action":next}});
        if emit(reply.to_string()).is_err() {
            if crate::run_errors::ran(error) {
                err_line!(
                    "ntv: the command ran; its result could not be written: {}",
                    escaped(&message)
                );
            } else if matches!(error, Error::NotShown(_)) {
                err_line!("ntv: {}", escaped(&message));
                not_shown(request_id);
                err_line!("What to do: {next}");
            }
        }
    } else {
        err_line!("ntv: {}", escaped(&message));
        if let Error::AmbiguousSave(_, candidates) = error {
            for c in candidates {
                err_line!(
                    "  #{} | {} | {}",
                    c.number,
                    ntv_core::local_minute(&c.time).expect("candidate times checked above"),
                    escaped(&c.intent)
                );
            }
            err_line!("This command changed nothing.");
        }
        if let Error::SyncBoth(_, here, there, files) = error {
            match crate::sync_actions::both(here, there, files) {
                Ok(lines) => lines.iter().for_each(|line| err_line!("{line}")),
                Err(e) => err_line!("  (the saves cannot be listed: {e})"),
            }
        }
        if let Error::SyncPartly(done, _) = error {
            match crate::sync_actions::done(done) {
                Ok(lines) => lines.iter().for_each(|line| err_line!("{line}")),
                Err(e) => err_line!("  (the saves cannot be listed: {e})"),
            }
        }
        if !blocked.paths.is_empty() {
            err_line!("These files changed or are in the way, so NTV left them untouched:");
            for path in &blocked.paths {
                err_line!("  {}", escaped(&path.display().to_string()));
            }
            if blocked.keep_edits_available {
                err_line!(
                    "To finish and keep them as they are (they become unsaved changes): ntv admin resume --keep-edits"
                );
            }
            err_line!(
                "Or restore their previous contents (or move what is in the way aside) and run: ntv admin resume"
            );
        }
        if matches!(error, Error::NotShown(_)) {
            not_shown(request_id);
        }
        err_line!("What to do: {next}");
    }
    exit
}

/// What an error is about, beyond its message.
pub fn details(error: &Error) -> Option<Value> {
    Some(match error {
        Error::AmbiguousSave(_, candidates) => json!({"candidates":candidates}),
        Error::SyncBoth(place, here, there, files) => {
            json!({"both":{"place":place,"here":here,"there":there,"files":files}})
        }
        Error::SyncReturns(place, numbers) => {
            json!({"left_out":{"place":place,"numbers":numbers}})
        }
        Error::SyncPartly(done, _) => json!({"done":done}),
        Error::SyncUnsaved(paths) => json!({"paths":paths}),
        _ => return None,
    })
}

/// With its request ID, a repeated command shows the recorded result, if
/// there is one, instead of making the change again.
fn not_shown(request_id: Option<uuid::Uuid>) {
    if let Some(id) = request_id {
        err_line!(
            "Request ID: {id} (the same command with --request-id {id} shows the result, if it was recorded)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{escaped, shown_line};

    #[test]
    fn printed_text_keeps_quotes_and_never_prints_control_characters() {
        assert_eq!(escaped("don't \"quote\""), "don't \"quote\"");
        assert_eq!(escaped("a\\b\tc\n"), "a\\\\b\\tc\\n");
        assert_eq!(escaped("\u{1b}[31m\u{202e}"), "\\u{1b}[31m\\u{202e}");
        assert_eq!(shown_line("\tprintln!(\"a\\n\");"), "\tprintln!(\"a\\n\");");
        assert_eq!(shown_line("\u{1b}[2J\r\u{7}"), "\\u{1b}[2J\\r\\u{7}");
    }
}
