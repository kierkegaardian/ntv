//! 0.6.8 MCP protocol (NTV-008): handshake and stateless revisions,
//! listing, JSON-RPC errors and refused calls, with a recording executor.
use crate::mcp::{Executor, serve};
use crate::mcp_args::{command, permitted};
use crate::mcp_tools::{TOOLS, Tool};
use serde_json::{Map, Value, json};
use std::cell::RefCell;

struct Recorder(RefCell<Vec<String>>);
impl Executor for Recorder {
    fn admit(&self) -> bool {
        true
    }
    fn call(&self, tool: &'static Tool, args: &Map<String, Value>, _: Option<&str>) -> String {
        let command = command(tool, args, None).expect("validated arguments map");
        assert!(permitted(&command) && command.name() == tool.command);
        self.0.borrow_mut().push(tool.name.into());
        json!({"schema_version":1,"command":tool.command,"outcome":"completed","data":{},"error":null})
            .to_string()
    }
}

fn session(lines: &[Value]) -> (Vec<Value>, Vec<String>) {
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let recorder = Recorder(RefCell::new(Vec::new()));
    let mut out = Vec::new();
    serve(input.as_bytes(), &mut out, &recorder).unwrap();
    let replies = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    (replies, recorder.0.into_inner())
}

fn init(version: &str) -> Value {
    json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"test","version":"1"}}})
}

fn call(id: i64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
}

#[test]
fn protocol_handshake_listing_and_errors() {
    let modern = |id: i64, method: &str, version: &str| {
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"_meta":{
            "io.modelcontextprotocol/protocolVersion":version,
            "io.modelcontextprotocol/clientCapabilities":{}}}})
    };
    let (replies, calls) = session(&[
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        init("2025-06-18"),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
        call(4, "status", json!({})),
        call(5, "archive", json!({})),
        call(6, "admin", json!({"command": "upgrade"})),
        call(7, "save", json!({"intent": "x", "extra": 1})),
        call(8, "status", json!("not an object")),
        json!({"jsonrpc":"2.0","id":9,"method":"resources/list"}),
        json!([{"jsonrpc":"2.0","id":10,"method":"ping"}]),
        modern(11, "server/discover", "2026-07-28"),
        modern(12, "tools/list", "1999-01-01"),
        json!({"jsonrpc":"2.0","id":13,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}),
        modern(14, "ping", "2026-07-28"),
        json!({"jsonrpc":"1.0","id":15,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
    ]);
    let by_id = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap();
    assert_eq!(by_id(1)["error"]["code"], -32602); // before initialize, no _meta
    assert_eq!(by_id(0)["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(by_id(0)["result"]["serverInfo"]["name"], "ntv");
    assert_eq!(by_id(2)["result"], json!({}));
    assert_eq!(
        by_id(3)["result"]["tools"].as_array().unwrap().len(),
        TOOLS.len()
    );
    assert_eq!(by_id(4)["result"]["isError"], false);
    assert_eq!(by_id(4)["result"]["structuredContent"]["command"], "status");
    assert_eq!(by_id(5)["error"]["code"], -32602);
    assert_eq!(by_id(6)["error"]["code"], -32602);
    assert_eq!(by_id(7)["result"]["isError"], true);
    assert_eq!(
        by_id(7)["result"]["structuredContent"]["error"]["code"],
        "INVALID_ARGUMENTS"
    );
    assert_eq!(by_id(8)["error"]["code"], -32602);
    assert_eq!(by_id(9)["error"]["code"], -32601);
    assert_eq!(by_id(11)["error"]["code"], -32600); // era pinned to 2025
    assert_eq!(by_id(12)["error"]["code"], -32022);
    assert_eq!(by_id(12)["error"]["data"]["requested"], "1999-01-01");
    assert_eq!(
        by_id(12)["error"]["data"]["supported"],
        json!(["2026-07-28"])
    );
    assert_eq!(by_id(13)["error"]["code"], -32602);
    assert_eq!(by_id(14)["error"]["code"], -32600);
    assert_eq!(by_id(15)["error"]["code"], -32600);
    let nulls: Vec<_> = replies.iter().filter(|r| r["id"].is_null()).collect();
    assert_eq!(nulls.len(), 2); // the batch and the null id
    assert!(nulls.iter().all(|r| r["error"]["code"] == -32600));
    assert_eq!(calls, ["status"]); // nothing refused ever ran
    assert_eq!(replies.len(), 17); // the notification got no reply
}

#[test]
fn unsupported_handshake_versions_get_the_newest_and_bad_lines_parse_errors() {
    let (replies, _) = session(&[init("2024-11-05")]);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    let mut out = Vec::new();
    let long = format!(
        "{}\n{}\nnot json\n",
        "x".repeat(5 << 20),
        init("2025-06-18")
    );
    serve(
        long.as_bytes(),
        &mut out,
        &Recorder(RefCell::new(Vec::new())),
    )
    .unwrap();
    let replies: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["error"]["code"], -32700);
    assert_eq!(replies[1]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[2]["error"]["code"], -32700);
}

#[test]
fn handshake_is_strict_and_ids_follow_json_rpc() {
    let modern_init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"},
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{}}}});
    let (replies, _) = session(&[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":7,"capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t"}}}),
        modern_init,
        init("2025-11-25"),
        init("2025-11-25"),
        json!({"jsonrpc":"2.0","id":u64::MAX,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":5}),
        json!({"jsonrpc":"2.0"}),
        json!({"jsonrpc":"2.0","id":6,"result":{}}),
        json!({"jsonrpc":"2.0","id":7,"result":{},"error":{}}),
        json!({"jsonrpc":"2.0","id":1.5,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":8,"error":"bad"}),
        json!({"jsonrpc":"2.0","id":9,"result":null}),
        json!({"jsonrpc":"2.0","id":10,"error":{"code":-1,"message":"client error"}}),
    ]);
    let codes: Vec<_> = replies.iter().map(|r| r["error"]["code"].clone()).collect();
    assert_eq!(
        codes[..4],
        [json!(-32602), json!(-32602), json!(-32602), json!(-32602)]
    );
    assert_eq!(replies[4]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(codes[5], json!(-32600)); // already initialized
    assert_eq!(replies[6]["id"], json!(u64::MAX));
    assert_eq!(replies[6]["result"], json!({}));
    assert_eq!(replies[7]["id"], 5);
    assert!(codes[7..].iter().all(|c| *c == json!(-32600)) && codes.len() == 13);
    assert_eq!(replies.len(), 13); // well-formed replies (ids 6, 10) get no answer
}

#[test]
fn tool_calls_are_rate_limited() {
    use crate::mcp_wire::{BURST, PER_SECOND, RateLimit};
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut limit = RateLimit::new(start);
    assert!((0..BURST as usize).all(|_| limit.admit(start)));
    assert!(!limit.admit(start));
    let later = start + Duration::from_secs_f64(2.0 / PER_SECOND);
    assert!(limit.admit(later) && limit.admit(later) && !limit.admit(later));
    let rested = later + Duration::from_secs(60);
    assert!((0..BURST as usize).all(|_| limit.admit(rested)));
    assert!(!limit.admit(rested));
}

#[test]
fn a_modern_connection_stays_modern_and_its_metadata_is_checked() {
    let meta = |extra: Value| {
        let mut m = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{}});
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        m
    };
    let req = |id: i64, method: &str, params: Value| json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    let (replies, calls) = session(&[
        req(1, "server/discover", json!({"_meta": meta(json!({}))})),
        req(2, "ping", json!({"_meta": meta(json!({}))})),
        init("2025-11-25"),
        req(
            3,
            "tools/call",
            json!({"name":"status","arguments":null,"_meta": meta(json!({}))}),
        ),
        req(
            4,
            "tools/call",
            json!({"name":"status","_meta": meta(json!({"io.modelcontextprotocol/clientInfo": 7}))}),
        ),
        req(
            5,
            "tools/call",
            json!({"name":"status","_meta": meta(json!({"io.modelcontextprotocol/logLevel": "loud"}))}),
        ),
        req(
            6,
            "tools/call",
            json!({"name":"status","_meta": {
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{"roots": false}}}),
        ),
        req(
            8,
            "tools/call",
            json!({"name":"status","_meta": {"progressToken": {},
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{"extensions": false}}}),
        ),
        req(
            9,
            "tools/call",
            json!({"name":"status","_meta": {
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{"sampling": {"tools": true}}}}),
        ),
        req(
            10,
            "tools/call",
            json!({"name":"status","_meta": {
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{"extensions": {"example.com/x": 1}}}}),
        ),
        req(
            7,
            "tools/call",
            json!({"name":"status","_meta": meta(json!({"progressToken": 3,
            "io.modelcontextprotocol/clientInfo": {"name":"c","version":"1"},
            "io.modelcontextprotocol/logLevel": "info", "example.com/extension": 1}))}),
        ),
    ]);
    let by_id = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap();
    assert_eq!(
        by_id(1)["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    assert_eq!(by_id(1)["result"]["resultType"], "complete");
    assert_eq!(by_id(2)["error"]["code"], -32601); // no ping in 2026-07-28
    assert_eq!(by_id(0)["error"]["code"], -32600); // initialize after a modern request
    for id in (3..=6).chain(8..=10) {
        assert_eq!(by_id(id)["error"]["code"], -32602, "{id}");
    }
    assert_eq!(by_id(7)["result"]["resultType"], "complete");
    assert_eq!(calls, ["status"]);
}
