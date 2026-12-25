//! MCP tool arguments to one NTV command. Arguments are checked against the
//! tool's kinds (the rules its input schema states) and become typed command
//! values directly: no argument list is parsed, so nothing in a value can act
//! as an option. `permitted` is the final allowlist every call passes.
use crate::args::{Choice, Command, Confirm};
use crate::history_args::HistoryOptions;
use crate::mcp_schemas::{Kind, MAX_NAME, MAX_OFFSET, MAX_TEXT};
use crate::mcp_tools::Tool;
use serde_json::{Map, Value};
use std::path::PathBuf;

type Checked<T> = Result<T, String>;

fn control(c: char) -> bool {
    c <= '\u{1f}' || c == '\u{7f}'
}

/// The rules of a string kind (see the patterns in mcp_schemas.rs).
pub fn check_string(kind: Kind, value: &str) -> Checked<()> {
    let length = value.chars().count();
    let max = match kind {
        Kind::Name | Kind::SaveRef | Kind::Version => MAX_NAME,
        Kind::Day => 10,
        Kind::RequestId => 36,
        _ => MAX_TEXT,
    };
    if length == 0 || length > max {
        return Err(format!("must be 1 to {max} characters"));
    }
    if value.contains('\0') {
        return Err("must not contain NUL".into());
    }
    let leading_dash = value.starts_with('-');
    match kind {
        Kind::Intent | Kind::Text => Ok(()),
        Kind::Name if leading_dash || value.contains('/') || value.chars().any(control) => {
            Err("must be a work name: no leading '-', no '/', no control characters".into())
        }
        Kind::SaveRef | Kind::Version if leading_dash || value.chars().any(control) => {
            Err("must not start with '-' or contain control characters".into())
        }
        Kind::RequestId if uuid::Uuid::try_parse(value).is_err() || value.len() != 36 => {
            Err("must be a UUID".into())
        }
        Kind::Path
            if leading_dash
                || value.chars().any(control)
                || !ntv_core::is_canonical_relative(value) =>
        {
            Err(
            "must be a path inside the project as NTV writes it: relative, no empty, '.' or '..' part, no backslash, no reserved name such as .ntv or .git, Unicode NFC, no leading '-', no control characters".into())
        }
        Kind::Day
            if !(value.len() == 10
                && value.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                })) =>
        {
            Err("must be a day, YYYY-MM-DD".into())
        }
        Kind::Choice if value != "project" && value != "work" => {
            Err("must be \"project\" or \"work\"".into())
        }
        Kind::Check if value != "passed" && value != "failed" => {
            Err("must be \"passed\" or \"failed\"".into())
        }
        _ => Ok(()),
    }
}

fn check(kind: Kind, value: &Value) -> Checked<()> {
    match kind {
        Kind::Paths => crate::mcp_review::check_paths(value),
        Kind::Bool if value.is_boolean() => Ok(()),
        Kind::Bool => Err("must be true or false".into()),
        Kind::Limit => match whole(value) {
            Some(n) if (1..=1000).contains(&n) => Ok(()),
            _ => Err("must be a whole number from 1 to 1000".into()),
        },
        Kind::Offset => match whole(value) {
            Some(n) if n <= MAX_OFFSET => Ok(()),
            _ => Err(format!("must be a whole number from 0 to {MAX_OFFSET}")),
        },
        _ => match value.as_str() {
            Some(s) => check_string(kind, s),
            None => Err("must be a string".into()),
        },
    }
}

/// Check every argument: known names only, the right kinds, the required
/// ones present, and the combinations the command line also refuses.
pub fn validate(tool: &Tool, arguments: Option<&Value>) -> Checked<Map<String, Value>> {
    let args = match arguments {
        None => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err("arguments must be an object".into()),
    };
    for (name, value) in &args {
        let field = tool
            .fields
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| format!("unknown argument `{name}` for {}", tool.name))?;
        check(field.kind, value).map_err(|e| format!("`{name}` {e}"))?;
    }
    if let Some(missing) = tool
        .fields
        .iter()
        .find(|f| f.required && !args.contains_key(f.name))
    {
        return Err(format!("`{}` is required", missing.name));
    }
    let has = |n: &str| args.contains_key(n);
    let yes = |n: &str| args.get(n).and_then(Value::as_bool) == Some(true);
    let refused = match tool.name {
        "diff" if has("from") != has("to") => Some("`from` and `to` go together"),
        "diff" if has("path") && !has("from") => Some("`path` needs `from` and `to`"),
        "diff" if has("work") && (has("from") || yes("unsaved")) => {
            Some("`work` cannot be combined with `from` or `unsaved`")
        }
        "diff" if yes("unsaved") && has("from") => Some("`unsaved` cannot be combined with `from`"),
        "work_resolve" if has("choose") == has("delete") => {
            Some("give exactly one of `choose` or `delete`")
        }
        "work_resolve" if has("delete") && !yes("delete") => Some("`delete` must be true"),
        "save" if has("check") && !has("attach") => Some("`check` needs `attach`"),
        "undo" | "redo" if (has("request_id") || has("expected_version")) && !yes("apply") => {
            Some("`request_id` and `expected_version` need `apply: true`")
        }
        _ => None,
    };
    match refused {
        Some(message) => Err(message.into()),
        None => Ok(args),
    }
}

pub fn text(args: &Map<String, Value>, name: &str) -> Option<String> {
    args.get(name).and_then(Value::as_str).map(str::to_owned)
}

pub fn flag(args: &Map<String, Value>, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool) == Some(true)
}

/// A JSON Schema integer (`1`, `1.0` and `1e0` alike) that is not negative.
fn whole(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    let f = value.as_f64()?;
    // Exact below 2^53; larger values are beyond every accepted bound.
    (f.is_finite() && f.fract() == 0.0 && (0.0..9_007_199_254_740_992.0).contains(&f))
        .then_some(f as u64)
}

fn count(args: &Map<String, Value>, name: &str, default: usize) -> Checked<usize> {
    match args.get(name).and_then(whole) {
        None => Ok(default),
        Some(n) => usize::try_from(n).map_err(|_| format!("`{name}` is too large")),
    }
}

/// The retry and precondition flags a call may carry (mutations only).
pub fn flags(args: &Map<String, Value>) -> Checked<(Option<uuid::Uuid>, Option<String>)> {
    let request = match text(args, "request_id") {
        Some(id) => Some(uuid::Uuid::try_parse(&id).map_err(|_| "`request_id` must be a UUID")?),
        None => None,
    };
    Ok((request, text(args, "expected_version")))
}

pub fn name(args: &Map<String, Value>) -> Checked<String> {
    text(args, "name").ok_or_else(|| "`name` is required".into())
}

/// The command for a validated call. Under a broker, `bound` is the one
/// work the connection serves: any other work name is refused.
pub fn command(tool: &Tool, args: &Map<String, Value>, bound: Option<&str>) -> Checked<Command> {
    if let Some(bound) = bound {
        for key in ["name", "work"] {
            if text(args, key).is_some_and(|n| n != bound) {
                return Err(format!(
                    "this MCP connection serves only the work `{bound}`"
                ));
            }
        }
    }
    let navigation = || Confirm {
        yes: flag(args, "apply"),
        preview: !flag(args, "apply"),
    };
    let command = match tool.name {
        "status" => Command::Status,
        "save" | "review" | "review_show" => crate::mcp_review::command(tool.name, args)?,
        "diff" => Command::Diff {
            summary: flag(args, "summary"),
            unsaved: flag(args, "unsaved"),
            work: text(args, "work"),
            from: text(args, "from"),
            to: text(args, "to"),
            path: text(args, "path").map(PathBuf::from),
        },
        "history" => Command::History {
            options: HistoryOptions::new(
                text(args, "text"),
                text(args, "path"),
                text(args, "since"),
                text(args, "until"),
                count(args, "limit", 50)?,
                count(args, "offset", 0)?,
            ),
        },
        "undo" => Command::Undo {
            confirm: navigation(),
        },
        "redo" => Command::Redo {
            confirm: navigation(),
        },
        "messages" => Command::Say { text: None },
        "say" => Command::Say {
            text: Some(text(args, "text").ok_or("`text` is required")?),
        },
        "work_list" => Command::Works,
        "work_show" => Command::Inspect { name: name(args)? },
        "work_refresh" => Command::Refresh { name: name(args)? },
        "work_conflicts" => Command::Conflicts { name: name(args)? },
        "work_resolve" => Command::Resolve {
            work_name: name(args)?,
            path: PathBuf::from(text(args, "path").ok_or("`path` is required")?),
            choose: match text(args, "choose").as_deref() {
                Some("project") => Some(Choice::Project),
                Some("work") => Some(Choice::Work),
                _ => None,
            },
            from_file: None,
            delete: flag(args, "delete"),
        },
        other => return Err(format!("unknown tool `{other}`")),
    };
    Ok(command)
}

/// The only commands an MCP call may run; anything else (every owner,
/// administration, export, backup or sharing command) is refused here even
/// if a mapping above were wrong.
pub fn permitted(command: &Command) -> bool {
    matches!(
        command,
        Command::Status
            | Command::Save { .. }
            | Command::Diff { .. }
            | Command::History { .. }
            | Command::Undo { .. }
            | Command::Redo { .. }
            | Command::Works
            | Command::Inspect { .. }
            | Command::Refresh { .. }
            | Command::Conflicts { .. }
            | Command::Resolve {
                from_file: None,
                ..
            }
            | Command::Review { sub: None, .. }
            | Command::Say { .. }
    )
}
