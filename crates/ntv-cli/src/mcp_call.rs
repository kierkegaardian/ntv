//! Run one MCP tool call as the NTV command it names, in this process, with
//! the same steps and authority as `ntv --json COMMAND` in the same
//! directory (`dispatch::run`), and return its unchanged JSON result.
use crate::args::{Cli, Command};
use crate::dispatch::Scope;
use crate::mcp_tools::Tool;
use serde_json::{Value, json};

/// A result in the `--json` shape for a call refused before it ran.
pub fn refused(tool: &Tool, code: &str, message: &str, next_action: &str) -> Value {
    json!({"schema_version":1,"command":tool.command,"outcome":"failed","data":null,
        "error":{"code":code,"message":message,"retryable":false,"next_action":next_action}})
}

pub fn invalid(tool: &Tool, message: &str) -> Value {
    refused(
        tool,
        "INVALID_ARGUMENTS",
        message,
        "correct the tool arguments (see its input schema)",
    )
}

/// The result for a call refused by the rate limit (nothing ran).
pub fn rate_limited(tool: &Tool) -> String {
    json!({"schema_version":1,"command":tool.command,"outcome":"failed","data":null,
        "error":{"code":"RATE_LIMITED","message":"too many tool calls: at most 100 at once, then 50 a second",
            "retryable":true,"next_action":"wait a moment, then call again"}})
    .to_string()
}

/// Run `command` for `tool` where `scope` says; never panics outward.
/// Returns the result line exactly as `ntv --json` prints it.
pub fn run(
    tool: &Tool,
    command: Command,
    flags: (Option<uuid::Uuid>, Option<String>),
    scope: &Scope,
) -> String {
    if !crate::mcp_args::permitted(&command) || command.name() != tool.command {
        return refused(
            tool,
            "UNAVAILABLE",
            "this command is not available over MCP",
            "use a tool from tools/list",
        )
        .to_string();
    }
    let mut cli = Cli {
        json: true,
        expected_version: flags.1,
        request_id: flags.0,
        verbose: false,
        no_sync: false,
        command,
    };
    let (outcome, lines) = crate::output::capture(|| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            #[cfg(debug_assertions)]
            if std::env::var("NTV_TEST_MCP_PANIC").is_ok_and(|t| t == tool.name) {
                panic!("test panic in {}", tool.name);
            }
            crate::dispatch::run(&mut cli, scope)
        }))
    });
    // Each call starts as a new command would: nothing remembered in memory.
    ntv_core::forget_digest_cache();
    match (outcome, lines.as_slice()) {
        (Ok(_), [line]) if serde_json::from_str::<Value>(line).is_ok_and(|v| v.is_object()) => {
            line.clone()
        }
        _ => refused(
            tool,
            "FAILED",
            "the command did not produce one result",
            "check ntv status in this directory, then try again",
        )
        .to_string(),
    }
}

/// The MCP `tools/call` result for an NTV result line: the line itself as
/// text (for clients without structured content) and parsed as structured
/// content, with `isError` exactly when the command failed.
pub fn tool_result(line: String) -> Value {
    let receipt: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    let failed = receipt["outcome"] != "completed"
        && receipt["outcome"] != "conflicts"
        && receipt["outcome"] != "incomplete";
    json!({"content":[{"type":"text","text":line}],
        "structuredContent":receipt,"isError":failed})
}
