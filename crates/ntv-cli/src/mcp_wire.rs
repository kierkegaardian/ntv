//! MCP stdio framing (newline-delimited messages with a size limit),
//! JSON-RPC error replies, 2026-07-28 request metadata and the rate limit.
use serde_json::{Map, Value, json};
use std::io::{self, BufRead};
use std::time::Instant;

/// Longest accepted message line; longer ones are refused and skipped.
pub const MAX_LINE: usize = 4 << 20;

pub struct Failure(pub i64, pub String, pub Option<Value>);

pub fn failure(code: i64, message: impl Into<String>) -> Failure {
    Failure(code, message.into(), None)
}

/// One line into `line` (without the newline): `None` at end of input,
/// `Some(true)` if it exceeded MAX_LINE (the rest of it is skipped).
pub fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    let mut too_long = false;
    loop {
        let buffer = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if buffer.is_empty() {
            return Ok((!line.is_empty() || too_long).then_some(too_long));
        }
        let (chunk, found) = match buffer.iter().position(|b| *b == b'\n') {
            Some(i) => (&buffer[..i], Some(i + 1)),
            None => (buffer, None),
        };
        if line.len() + chunk.len() > MAX_LINE {
            too_long = true;
            line.clear();
        } else if !too_long {
            line.extend_from_slice(chunk);
        }
        let used = found.unwrap_or(buffer.len());
        reader.consume(used);
        if found.is_some() {
            return Ok(Some(too_long));
        }
    }
}

pub fn error_reply(id: Value, Failure(code, message, data): Failure) -> Value {
    let mut error = json!({"code":code,"message":message});
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({"jsonrpc":"2.0","id":id,"error":error})
}

/// Tool calls admitted at once, then per second (MCP: servers rate-limit
/// tool invocations). Refused calls never reach a command.
pub const BURST: f64 = 100.0;
pub const PER_SECOND: f64 = 50.0;

/// A token bucket over `BURST`/`PER_SECOND`.
pub struct RateLimit {
    tokens: f64,
    last: Instant,
}

impl RateLimit {
    pub fn new(now: Instant) -> Self {
        Self {
            tokens: BURST,
            last: now,
        }
    }

    /// Admit one call at `now`, or refuse it.
    pub fn admit(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * PER_SECOND).min(BURST);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

pub const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT_INFO_KEY: &str = "io.modelcontextprotocol/clientInfo";
const LOG_LEVEL_KEY: &str = "io.modelcontextprotocol/logLevel";
const LOG_LEVELS: &[&str] = &[
    "debug",
    "info",
    "notice",
    "warning",
    "error",
    "critical",
    "alert",
    "emergency",
];
/// Client capability members that, when present, are objects, with their
/// own members that, when present, are objects too (2026-07-28).
const CAPABILITY_OBJECTS: &[(&str, &[&str])] = &[
    ("roots", &[]),
    ("sampling", &["context", "tools"]),
    ("elicitation", &["form", "url"]),
    ("experimental", &[]),
    ("extensions", &[]),
];

/// `Some(Ok)` for a valid 2026-07-28 request, `None` without its metadata.
/// Recognized members must have their 2026-07-28 shapes; extension keys
/// are allowed.
pub fn modern(params: &Map<String, Value>) -> Option<Result<(), Failure>> {
    let meta = params.get("_meta").and_then(Value::as_object)?;
    let version = meta.get(VERSION_KEY)?;
    let invalid = |what: &str| Some(Err(failure(-32602, format!("_meta: {what}"))));
    let Some(v) = version.as_str() else {
        return invalid("protocolVersion must be a string");
    };
    if !crate::mcp::MODERN.contains(&v) {
        let data = json!({"supported":crate::mcp::MODERN,"requested":v});
        return Some(Err(Failure(
            -32022,
            "Unsupported protocol version".into(),
            Some(data),
        )));
    }
    let Some(capabilities) = meta.get(CAPABILITIES_KEY).and_then(Value::as_object) else {
        return invalid("clientCapabilities must be an object");
    };
    let malformed = |c: &Value, members: &[&str]| {
        !c.is_object()
            || members
                .iter()
                .any(|m| c.get(*m).is_some_and(|v| !v.is_object()))
    };
    if CAPABILITY_OBJECTS
        .iter()
        .any(|(k, members)| capabilities.get(*k).is_some_and(|c| malformed(c, members)))
        || capabilities
            .get("extensions")
            .and_then(Value::as_object)
            .is_some_and(|e| e.values().any(|v| !v.is_object()))
    {
        return invalid("a client capability must be an object");
    }
    if meta
        .get("progressToken")
        .is_some_and(|t| !(t.is_string() || t.is_number()))
    {
        return invalid("progressToken must be a string or a number");
    }
    if let Some(info) = meta.get(CLIENT_INFO_KEY) {
        let named = |k: &str| info.get(k).is_some_and(Value::is_string);
        if !(info.is_object() && named("name") && named("version")) {
            return invalid("clientInfo needs string name and version");
        }
    }
    if meta
        .get(LOG_LEVEL_KEY)
        .is_some_and(|l| !l.as_str().is_some_and(|l| LOG_LEVELS.contains(&l)))
    {
        return invalid("logLevel is not a logging level");
    }
    Some(Ok(()))
}

/// "name version" from a clientInfo object, as a label.
pub fn client_label(info: Option<&Value>) -> Option<String> {
    let info = info?;
    let name = info.get("name")?.as_str()?;
    let version = info.get("version").and_then(Value::as_str).unwrap_or("");
    Some(format!("{name} {version}").trim().to_owned()).filter(|l| !l.is_empty())
}

/// The clientInfo label a 2026-07-28 request carries, if any.
pub fn request_client(params: &Map<String, Value>) -> Option<String> {
    client_label(params.get("_meta")?.get(CLIENT_INFO_KEY))
}
