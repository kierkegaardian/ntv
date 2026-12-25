//! `ntv mcp`: NTV's tools for AI agents over the Model Context Protocol,
//! stdio transport (newline-delimited JSON-RPC 2.0). Serves MCP 2026-07-28
//! (stateless: each request carries its protocol version in `_meta`; no
//! handshake) and, for clients that open with `initialize`, the 2025-11-25
//! and 2025-06-18 handshake revisions. Tools are the closed table in
//! mcp_tools.rs; each runs the ordinary command with `ntv --json`'s authority.
use crate::mcp_tools::{Tool, tool_list};
use crate::mcp_wire::{Failure, VERSION_KEY, error_reply, failure, modern, read_line};
use serde_json::{Map, Value, json};
use std::io::{self, BufRead, Write};

pub const MODERN: &[&str] = &["2026-07-28"];
pub const LEGACY: &[&str] = &["2025-11-25", "2025-06-18"];
const INSTRUCTIONS: &str = "NTV versions this directory. Each tool runs the ordinary NTV command with exactly the authority `ntv --json` has here and returns its schema_version 1 JSON result (structuredContent; isError when it failed). Save often with a short intent; undo and redo only preview unless apply is true; nothing is ever lost. No owner administration is available.";

/// Runs a checked tool call; the broker adds its work binding.
pub trait Executor {
    /// The result line, as `ntv --json` prints it.
    /// `client`: the client's stated name and version (a label for saves).
    fn call(&self, tool: &'static Tool, args: &Map<String, Value>, client: Option<&str>) -> String;
    /// Admit one more tool call now (the rate limit), or refuse it.
    fn admit(&self) -> bool;
}

/// The plain server: this directory, ordinary discovery.
struct Plain(
    crate::dispatch::Scope,
    std::cell::RefCell<crate::mcp_wire::RateLimit>,
);
impl Executor for Plain {
    fn admit(&self) -> bool {
        self.1.borrow_mut().admit(std::time::Instant::now())
    }
    fn call(&self, tool: &'static Tool, args: &Map<String, Value>, client: Option<&str>) -> String {
        match crate::mcp_args::command(tool, args, None)
            .map(|c| crate::mcp_review::labelled(c, client))
            .and_then(|c| Ok((c, crate::mcp_args::flags(args)?)))
        {
            Ok((command, flags)) => crate::mcp_call::run(tool, command, flags, &self.0),
            Err(message) => crate::mcp_call::invalid(tool, &message).to_string(),
        }
    }
}

pub fn main(connect: bool) -> u8 {
    if connect {
        return crate::mcp_relay::run();
    }
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(e) => {
            crate::output::tell(&format!("ntv mcp: cannot read the current directory: {e}"));
            return 1;
        }
    };
    let scope = crate::dispatch::Scope {
        cwd: Some(cwd),
        pin: None,
        link: None,
    };
    let limit = crate::mcp_wire::RateLimit::new(std::time::Instant::now());
    let plain = Plain(scope, std::cell::RefCell::new(limit));
    match serve(io::stdin().lock(), io::stdout().lock(), &plain) {
        Ok(()) => 0,
        Err(e) => {
            crate::output::tell(&format!("ntv mcp: {e}"));
            1
        }
    }
}

fn server_info() -> Value {
    json!({"name":"ntv","title":"NTV","version":env!("CARGO_PKG_VERSION")})
}

#[derive(Default)]
struct Session {
    /// The legacy revision agreed by `initialize`, if a client used it.
    legacy: Option<String>,
    /// A valid 2026-07-28 request came first: the connection stays modern.
    modern: bool,
    /// The client's name and version from `initialize`.
    client: Option<String>,
}

/// Serve until end of input. Only valid JSON-RPC messages are written.
pub fn serve(
    mut reader: impl BufRead,
    mut writer: impl Write,
    exec: &dyn Executor,
) -> io::Result<()> {
    let mut session = Session::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        let too_long = match read_line(&mut reader, &mut line)? {
            None => return Ok(()),
            Some(too_long) => too_long,
        };
        let reply = if too_long {
            Some(error_reply(
                Value::Null,
                failure(-32700, "message too long"),
            ))
        } else if line.iter().all(u8::is_ascii_whitespace) {
            None
        } else {
            match serde_json::from_slice::<Value>(&line) {
                Ok(message) => handle(message, &mut session, exec),
                Err(_) => Some(error_reply(Value::Null, failure(-32700, "parse error"))),
            }
        };
        if let Some(reply) = reply {
            writeln!(writer, "{reply}")?;
            writer.flush()?;
        }
    }
}

fn handle(message: Value, session: &mut Session, exec: &dyn Executor) -> Option<Value> {
    let Value::Object(message) = message else {
        let what = "a single JSON-RPC object is expected (batches are not supported)";
        return Some(error_reply(Value::Null, failure(-32600, what)));
    };
    let id = message.get("id").cloned();
    let valid_id = matches!(&id, Some(Value::String(_)))
        || id.as_ref().is_some_and(|v| v.is_i64() || v.is_u64());
    let method = message.get("method").and_then(Value::as_str);
    // A reply from the client (this server sends no requests): ignored.
    let error_body = message.get("error").is_some_and(|e| {
        e.get("code").is_some_and(|c| c.is_i64()) && e.get("message").is_some_and(Value::is_string)
    });
    let reply = method.is_none()
        && !message.contains_key("method")
        && valid_id
        && match (message.get("result"), message.get("error")) {
            (Some(result), None) => result.is_object(),
            (None, Some(_)) => error_body,
            _ => false,
        };
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || (id.is_some() && !valid_id)
        || (method.is_none() && !reply)
    {
        let id = if valid_id {
            id.unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        return Some(error_reply(id, failure(-32600, "invalid JSON-RPC request")));
    }
    // Notifications (initialized, cancelled) and replies need no answer.
    let (Some(method), Some(id)) = (method, id) else {
        return None;
    };
    let params = match message.get("params") {
        None => Map::new(),
        Some(Value::Object(p)) => p.clone(),
        Some(_) => return Some(error_reply(id, failure(-32602, "params must be an object"))),
    };
    Some(match respond(method, &params, session, exec) {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err(f) => error_reply(id, f),
    })
}

fn respond(
    method: &str,
    params: &Map<String, Value>,
    session: &mut Session,
    exec: &dyn Executor,
) -> Result<Value, Failure> {
    let era = modern(params).transpose()?;
    if method == "initialize" {
        let agreed = initialize(params, era.is_some(), session)?;
        session.legacy = Some(agreed.into());
        session.client = crate::mcp_wire::client_label(params.get("clientInfo"));
        return Ok(
            json!({"protocolVersion":agreed,"capabilities":{"tools":{"listChanged":false}},
            "serverInfo":server_info(),"instructions":INSTRUCTIONS}),
        );
    }
    // A valid exchange (an initialize, above, or this) first pins the connection's era.
    if era.is_some() {
        if session.legacy.is_some() {
            let why = "this connection uses the 2025 handshake; send no 2026-07-28 metadata";
            return Err(failure(-32600, why));
        }
        session.modern = true;
    }
    let mut result = match (method, era.is_some()) {
        ("server/discover", true) => json!({"supportedVersions":MODERN,
            "capabilities":{"tools":{}},"instructions":INSTRUCTIONS,
            "ttlMs":300000,"cacheScope":"private"}),
        ("ping", false) if session.legacy.is_some() => return Ok(json!({})),
        ("tools/list" | "tools/call", false) if session.legacy.is_none() => {
            return Err(failure(
                -32602,
                format!("send initialize first, or include {VERSION_KEY} in _meta"),
            ));
        }
        ("tools/list", modern) => {
            let mut list = json!({"tools":tool_list()});
            if modern {
                list["ttlMs"] = json!(300000);
                list["cacheScope"] = json!("private");
            }
            list
        }
        ("tools/call", _) => {
            let client = match era {
                Some(()) => crate::mcp_wire::request_client(params),
                None => session.client.clone(),
            };
            call(params, exec, client.as_deref())?
        }
        ("server/discover", false) => {
            return Err(failure(-32602, format!("_meta must include {VERSION_KEY}")));
        }
        _ => return Err(failure(-32601, format!("method not found: {method}"))),
    };
    if era.is_some() {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo":server_info()});
    }
    Ok(result)
}

/// The 2025 handshake: once per process, never with 2026-07-28 metadata,
/// with the fields that revision requires. Returns the agreed revision: the
/// client's if supported, otherwise the newest this server has.
fn initialize(
    params: &Map<String, Value>,
    modern: bool,
    session: &Session,
) -> Result<&'static str, Failure> {
    if modern {
        return Err(failure(
            -32602,
            "initialize belongs to the 2025 revisions; 2026-07-28 requests need no handshake",
        ));
    }
    if session.legacy.is_some() || session.modern {
        let why = if session.modern {
            "this connection uses 2026-07-28 requests; initialize is not part of it"
        } else {
            "already initialized"
        };
        return Err(failure(-32600, why));
    }
    let info = params.get("clientInfo");
    let named = |key: &str| info.and_then(|i| i.get(key)).is_some_and(Value::is_string);
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    if asked.is_none()
        || !params.get("capabilities").is_some_and(Value::is_object)
        || !(named("name") && named("version"))
    {
        return Err(failure(
            -32602,
            "initialize needs protocolVersion, capabilities and clientInfo (name, version)",
        ));
    }
    Ok(LEGACY
        .iter()
        .copied()
        .find(|v| Some(*v) == asked)
        .unwrap_or(LEGACY[0]))
}

fn call(
    params: &Map<String, Value>,
    exec: &dyn Executor,
    client: Option<&str>,
) -> Result<Value, Failure> {
    // Every tools/call counts toward the rate limit, even a malformed one;
    // a refused call runs nothing (a known tool gets a tool result).
    let admitted = exec.admit();
    let tool = params.get("name").and_then(Value::as_str).map(|name| {
        crate::mcp_tools::find(name).ok_or_else(|| failure(-32602, format!("Unknown tool: {name}")))
    });
    let tool = match (admitted, tool) {
        (true, Some(tool)) => tool?,
        (false, Some(Ok(tool))) => {
            let refused = crate::mcp_call::rate_limited(tool);
            return Ok(crate::mcp_call::tool_result(refused));
        }
        (false, _) => return Err(failure(-32000, "rate limited: too many tool calls")),
        (true, None) => return Err(failure(-32602, "tools/call needs a tool name")),
    };
    let arguments = params.get("arguments");
    if arguments.is_some_and(|a| !a.is_object()) {
        return Err(failure(-32602, "arguments must be an object"));
    }
    let receipt = match crate::mcp_args::validate(tool, arguments) {
        Ok(args) => exec.call(tool, &args, client),
        Err(message) => crate::mcp_call::invalid(tool, &message).to_string(),
    };
    Ok(crate::mcp_call::tool_result(receipt))
}
