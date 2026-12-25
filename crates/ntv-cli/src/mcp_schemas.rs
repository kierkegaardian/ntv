//! JSON Schemas (2020-12) of the MCP tools: inputs built from the tool
//! table (the same kinds `mcp_args` checks), outputs describing the
//! unchanged `schema_version` 1 result each tool returns.
use crate::mcp_tools::Tool;
use serde_json::{Map, Value, json};

/// Longest accepted string argument (bytes).
pub const MAX_TEXT: usize = 4096;
/// Longest accepted name or save reference (bytes).
pub const MAX_NAME: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A save description: free text (a blank one fails as `save` does).
    Intent,
    /// Free search text.
    Text,
    /// A work name: no leading `-`, no `/`, no control characters.
    Name,
    /// A project-relative path: not absolute, no `..` part, no leading `-`.
    Path,
    /// A save reference (#N, "2 saves ago", a time or words).
    SaveRef,
    /// YYYY-MM-DD.
    Day,
    Bool,
    /// 1 through 1000.
    Limit,
    /// 0 or more.
    Offset,
    /// "project" or "work".
    Choice,
    /// A request ID (UUID), as `--request-id`.
    RequestId,
    /// A version from a result's `data.version`, as `--expected-version`.
    Version,
    /// 1 to 16 distinct project-relative paths (files to attach).
    Paths,
    /// "passed" or "failed".
    Check,
}

/// Largest accepted history offset.
pub const MAX_OFFSET: u64 = 1_000_000_000;

/// ECMA-262/Python-compatible patterns; `mcp_args` checks the same rules.
pub const NAME_PATTERN: &str = "^[^-/\\u0000-\\u001f\\u007f][^/\\u0000-\\u001f\\u007f]*$";
/// Relative, non-empty parts, no `.` or `..` part, no backslash, no leading
/// `-`. The command also refuses reserved names (`.ntv`, `.git`, ... in any
/// case) and names not in Unicode NFC (`ntv_core::is_canonical_relative`).
pub const PATH_PATTERN: &str = "^(?!-)(?!.*\\\\)(?!(?:.*/)?\\.{1,2}(?:/|$))[^/\\u0000-\\u001f\\u007f]+(?:/[^/\\u0000-\\u001f\\u007f]+)*$";
pub const REF_PATTERN: &str = "^[^-\\u0000-\\u001f\\u007f][^\\u0000-\\u001f\\u007f]*$";
pub const TEXT_PATTERN: &str = "^[^\\u0000]+$";
pub const DAY_PATTERN: &str = "^[0-9]{4}-[0-9]{2}-[0-9]{2}$";
pub const UUID_PATTERN: &str =
    "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$";

pub fn kind_schema(kind: Kind, description: &str) -> Value {
    let text = |pattern: &str, max: usize| json!({"type":"string","minLength":1,"maxLength":max,"pattern":pattern,"description":description});
    match kind {
        Kind::Intent | Kind::Text => text(TEXT_PATTERN, MAX_TEXT),
        Kind::Name => text(NAME_PATTERN, MAX_NAME),
        Kind::Path => text(PATH_PATTERN, MAX_TEXT),
        Kind::SaveRef => text(REF_PATTERN, MAX_NAME),
        Kind::Day => text(DAY_PATTERN, 10),
        Kind::Bool => json!({"type":"boolean","description":description}),
        Kind::Limit => {
            json!({"type":"integer","minimum":1,"maximum":1000,"description":description})
        }
        Kind::Offset => {
            json!({"type":"integer","minimum":0,"maximum":MAX_OFFSET,"description":description})
        }
        Kind::RequestId => text(UUID_PATTERN, 36),
        Kind::Version => text(REF_PATTERN, MAX_NAME),
        Kind::Choice => {
            json!({"type":"string","enum":["project","work"],"description":description})
        }
        Kind::Check => {
            json!({"type":"string","enum":["passed","failed"],"description":description})
        }
        Kind::Paths => json!({"type":"array","minItems":1,"maxItems":ntv_core::MAX_ATTACHMENTS,
            "uniqueItems":true,"items":text(&PATH_PATTERN.replace("\\u007f", "\\u007f-\\u009f"),
                crate::mcp_review::MAX_ATTACH_PATH),
            "description":description}),
    }
}

pub fn input_schema(tool: &Tool) -> Value {
    let mut properties = Map::new();
    for f in tool.fields {
        properties.insert(f.name.into(), kind_schema(f.kind, f.description));
    }
    let required: Vec<_> = tool
        .fields
        .iter()
        .filter(|f| f.required)
        .map(|f| f.name)
        .collect();
    let mut schema = json!({"type":"object","properties":properties,"additionalProperties":false});
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    // Combinations the command line refuses, refused here too.
    match tool.name {
        "diff" => {
            schema["dependentRequired"] = json!({"from":["to"],"to":["from"],"path":["from"]});
            schema["not"] = json!({"anyOf":[
                {"required":["work","from"]},
                {"required":["unsaved","from"],"properties":{"unsaved":{"const":true}}},
                {"required":["unsaved","work"],"properties":{"unsaved":{"const":true}}}]});
        }
        "undo" | "redo" => {
            let applied = json!({"required":["apply"],"properties":{"apply":{"const":true}}});
            schema["dependentSchemas"] = json!({"request_id":applied,"expected_version":applied});
        }
        "save" => {
            schema["dependentRequired"] = json!({"check":["attach"]});
        }
        "work_resolve" => {
            schema["oneOf"] = json!([
                {"required":["choose"],"not":{"required":["delete"]}},
                {"required":["delete"],"properties":{"delete":{"const":true}},"not":{"required":["choose"]}}]);
        }
        _ => {}
    }
    schema
}

pub fn obj(required: &[&str], properties: Value) -> Value {
    json!({"type":"object","required":required,"properties":properties})
}

pub fn strings() -> Value {
    json!({"type":"array","items":{"type":"string"}})
}

pub fn nullable(kind: &str) -> Value {
    json!({"type":[kind,"null"]})
}

fn change() -> Value {
    obj(
        &["path", "kind"],
        json!({"path":{"type":"string"},"kind":{"type":"string"}}),
    )
}

pub fn content_change() -> Value {
    obj(
        &[
            "path",
            "kind",
            "patch",
            "manual_reason",
            "before_executable",
            "after_executable",
        ],
        json!({"path":{"type":"string"},"kind":{"type":"string"},"patch":nullable("string"),
            "manual_reason":nullable("string"),"before_executable":nullable("boolean"),
            "after_executable":nullable("boolean"),"before_mode":{"type":"string"},
            "after_mode":{"type":"string"}}),
    )
}

fn work() -> Value {
    obj(
        &[
            "name",
            "intent",
            "directory",
            "status",
            "refresh_required",
            "session_id",
            "pending_handoff",
            "next_action",
        ],
        json!({"name":{"type":"string"},"intent":{"type":"string"},"directory":{"type":"string"},
            "status":{"type":"string"},"refresh_required":{"type":"boolean"},
            "session_id":nullable("string"),"pending_handoff":nullable("string"),
            "next_action":{"type":"string"}}),
    )
}

fn conflict() -> Value {
    let side = json!({"type":"array","items":obj(&["path","bytes_base64","executable"],
        json!({"path":{"type":"string"},"bytes_base64":{"type":"string"},"executable":nullable("boolean"),
        "mode":{"type":"string"}}))});
    obj(
        &["path", "reason", "resolved", "base", "project", "work"],
        json!({"path":{"type":"string"},"reason":{"type":"string"},"resolved":{"type":"boolean"},
            "base":side,"project":side,"work":side}),
    )
}

/// The project's conversation (0.11.0).
pub fn messages() -> Value {
    let text = json!({"type":"string"});
    json!({"type":"array","items":obj(&["number","time","by","text"],
        json!({"number":{"type":"integer"},"time":text,"by":text,"text":text}))})
}

/// The `data` of a completed (or conflicts/incomplete) result.
fn data(tool: &str) -> Value {
    let version = json!({"type":"string"});
    match tool {
        "status" => obj(
            &[
                "changes",
                "diagnostics",
                "diagnostics_truncated",
                "excluded",
                "incomplete",
                "last_save",
                "version",
                "work_waiting",
            ],
            json!({"changes":{"type":"array","items":change()},"diagnostics":{"type":"array"},
                "diagnostics_truncated":{"type":"boolean"},"excluded":{"type":"array"},
                "incomplete":{"type":"boolean"},"version":version,
                "last_save":{"anyOf":[{"type":"null"},obj(&["number","intent","time"],
                    json!({"number":{"type":"integer"},"intent":{"type":"string"},"time":{"type":"string"}}))]},
                "work_waiting":{"type":"array","items":obj(&["name","intent","status","next_action"],
                    json!({"name":{"type":"string"},"intent":{"type":"string"},"status":{"type":"string"},
                        "next_action":{"type":"string"}}))}}),
        ),
        "save" => obj(
            &["changed", "unchanged", "version"],
            json!({"changed":{"type":"integer"},"unchanged":{"type":"boolean"},"version":version}),
        ),
        "diff" => obj(
            &["changes", "version"],
            json!({"changes":{"type":"array","items":content_change()},"version":version}),
        ),
        "history" => obj(
            &["history", "next_offset", "version"],
            json!({"next_offset":nullable("integer"),"version":version,
                "history":{"type":"array","items":obj(&["state","saved","time","actor","action","intent","paths","archived_paths"],
                    json!({"state":{"type":"integer"},"saved":{"type":"boolean"},"time":{"type":"string"},
                        "actor":{"type":"string"},"action":{"type":"string"},"intent":{"type":"string"},
                        "paths":strings(),"archived_paths":strings()}))}}),
        ),
        "undo" | "redo" => json!({"anyOf":[
            obj(&["changes","keeps_unsaved","redo_available"], json!({"changes":{"type":"array","items":change()},
                "keeps_unsaved":strings(),"redo_available":{"type":"integer"}})),
            obj(&["changed","version"], json!({"changed":{"type":"integer"},"version":version}))]}),
        "work_list" => obj(
            &["works", "version"],
            json!({"works":{"type":"array","items":work()},"version":version}),
        ),
        "work_show" => obj(
            &["work", "changes", "conflicts", "version"],
            json!({"work":work(),"changes":{"type":"array","items":content_change()},
                "conflicts":{"type":"array"},"version":version}),
        ),
        "work_refresh" => json!({"anyOf":[
            obj(&["changed","version"], json!({"changed":{"type":"integer"},"version":version})),
            obj(&["conflicts","version"], json!({"conflicts":strings(),"version":version}))]}),
        "work_conflicts" => obj(
            &["conflicts", "version"],
            json!({"conflicts":{"type":"array","items":conflict()},"version":version}),
        ),
        "messages" => obj(
            &["messages", "new", "version"],
            json!({"messages":messages(),"new":{"type":"integer"},"version":version}),
        ),
        "say" => obj(
            &["said", "version"],
            json!({"said":{"type":"string"},"version":version}),
        ),
        "review" | "review_show" => crate::mcp_review::data(tool),
        _ => obj(&["version"], json!({"version":version})),
    }
}

/// The unchanged `ntv --json` result object; `data` is described for
/// success, and is an object or null (request ID, candidates) on failure.
pub fn output_schema(tool: &Tool) -> Value {
    let mut data = data(tool.name);
    crate::mcp_review::extend(tool.name, &mut data);
    let error = obj(
        &["code", "message", "retryable", "next_action"],
        json!({"code":{"type":"string"},"message":{"type":"string"},
            "retryable":{"type":"boolean"},"next_action":{"type":"string"}}),
    );
    json!({"type":"object",
        "required":["schema_version","command","outcome","data","error"],
        "properties":{"schema_version":{"const":1},"command":{"const":tool.command},
            "outcome":{"enum":["completed","conflicts","incomplete","failed"]}},
        "if":{"properties":{"outcome":{"const":"failed"}}},
        "then":{"properties":{"data":{"type":["object","null"]},"error":error}},
        "else":{"properties":{"data":data,"error":{"type":"null"}}}})
}
