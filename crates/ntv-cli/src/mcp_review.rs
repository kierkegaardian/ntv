//! Output schemas of the read-only review tools (`review`, `review_show`).
//! Also the save and review tool arguments (`attach`, `check`, the client label).
use crate::args::Command;
use crate::mcp_args::{check_string, flag, name, text};
use crate::mcp_schemas::{Kind, content_change, nullable, obj, strings};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

fn note() -> Value {
    let text = json!({"type":"string"});
    obj(
        &["decision", "note", "time", "by"],
        json!({"decision":text,"note":text,"time":text,"by":text}),
    )
}

/// 0.6.9 fields other tools' results gain (optional, so 0.6.8 results
/// still match): save and history `attachments`, status `review` and
/// `work_waiting[]` review fields, work show `review`.
pub fn extend(tool: &str, data: &mut Value) {
    let names = strings();
    let text = json!({"type":"string"});
    let at = |data: &mut Value, path: &[&str], key: &str, schema: Value| {
        let mut node = data;
        for p in path {
            node = &mut node[p];
        }
        node["properties"][key] = schema;
    };
    match tool {
        "save" => {
            at(data, &[], "attachments", names);
            at(data, &[], "check", json!({"type":"object"}));
            at(data, &[], "messages", crate::mcp_schemas::messages());
        }
        "history" => at(
            data,
            &["properties", "history", "items"],
            "attachments",
            names,
        ),
        "status" => {
            at(
                data,
                &[],
                "review",
                json!({"anyOf":[{"type":"null"}, note()]}),
            );
            at(data, &[], "check", json!({"type":"object"}));
            at(data, &[], "messages", crate::mcp_schemas::messages());
            let waiting = &["properties", "work_waiting", "items"];
            at(data, waiting, "review_state", text.clone());
            at(data, waiting, "review_next_action", text);
        }
        // null in a work directory before format 3 (no review there).
        "work_show" => at(
            data,
            &[],
            "review",
            json!({"anyOf":[{"type":"null"}, item()]}),
        ),
        _ => {}
    }
}

fn item() -> Value {
    let text = json!({"type":"string"});
    let author = obj(
        &["name", "kind", "verified"],
        json!({"name":text,"kind":{"enum":["human","agent"]},"verified":{"const":false},
            "model":nullable("string"),"provider":nullable("string"),"executor":nullable("string"),
            "client":nullable("string"),"program":nullable("string")}),
    );
    let file = obj(
        &["ref", "save", "entry", "name", "size", "check", "time"],
        json!({"ref":{"type":"integer"},"save":nullable("integer"),"entry":nullable("integer"),"name":text,"size":{"type":"integer"},
            "check":nullable("string"),"time":text}),
    );
    let note = note();
    let change = obj(&["path", "kind"], json!({"path":text,"kind":text}));
    obj(
        &[
            "name",
            "intent",
            "state",
            "author",
            "files",
            "saves",
            "last_save",
            "last_save_number",
            "test",
            "conflicts",
            "attachments",
            "notes",
            "sent_back",
            "next_action",
        ],
        json!({"name":text,"intent":text,"state":text,"author":author,
            "files":{"type":"array","items":change},"saves":{"type":"integer"},
            "last_save":nullable("string"),"last_save_number":nullable("integer"),
            "test":obj(&["status","save"], json!({"status":{"enum":["passed","failed","unknown","not_recorded"]},
                "save":nullable("integer")})),
            "conflicts":strings(),"attachments":{"type":"array","items":file},
            "notes":{"type":"array","items":note},"sent_back":{"type":"boolean"},"next_action":text}),
    )
}

/// The `data` of a completed `review` or `review_show` result.
pub fn data(tool: &str) -> Value {
    let version = json!({"type":"string"});
    match tool {
        "review" => obj(
            &["review", "version"],
            json!({"review":{"type":"array","items":item()},"version":version}),
        ),
        _ => obj(
            &["work", "changes", "version"],
            json!({"work":item(),"changes":{"type":"array","items":content_change()},
                "version":version}),
        ),
    }
}

/// Longest `attach` path in characters: at most 4096 bytes in UTF-8, the
/// longest attachment name NTV records.
pub const MAX_ATTACH_PATH: usize = 1024;

/// `attach`: 1 to 16 distinct project paths.
pub fn check_paths(value: &Value) -> Result<(), String> {
    let items = value.as_array().ok_or("must be an array of paths")?;
    if items.is_empty() || items.len() > ntv_core::MAX_ATTACHMENTS {
        return Err(format!(
            "must list 1 to {} paths",
            ntv_core::MAX_ATTACHMENTS
        ));
    }
    for (i, item) in items.iter().enumerate() {
        let path = item.as_str().ok_or("must be an array of paths")?;
        check_string(Kind::Path, path).map_err(|e| format!("item {i} {e}"))?;
        if path.chars().count() > MAX_ATTACH_PATH {
            return Err(format!(
                "item {i} must be at most {MAX_ATTACH_PATH} characters"
            ));
        }
        if path.chars().any(char::is_control) {
            return Err(format!("item {i} must not contain control characters"));
        }
        if items[..i].contains(item) {
            return Err("must not list a path twice".into());
        }
    }
    Ok(())
}

/// The command of a validated `save`, `review` or `review_show` call.
pub fn command(tool: &str, args: &Map<String, Value>) -> Result<Command, String> {
    Ok(match tool {
        "save" => Command::Save {
            description: Some(text(args, "intent").ok_or("`intent` is required")?),
            evidence: crate::review_args::SaveEvidence {
                no_check: false,
                paths: Vec::new(),
                attach: args
                    .get("attach")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(PathBuf::from)
                            .collect()
                    })
                    .unwrap_or_default(),
                check: match text(args, "check").as_deref() {
                    Some("passed") => Some(crate::review_args::Check::Passed),
                    Some("failed") => Some(crate::review_args::Check::Failed),
                    _ => None,
                },
                client: None,
                project_paths: true,
            },
        },
        "review" => Command::Review {
            sub: None,
            name: None,
            all: flag(args, "all"),
        },
        "review_show" => Command::Review {
            sub: None,
            name: Some(name(args)?),
            all: false,
        },
        _ => return Err(format!("unknown tool `{tool}`")),
    })
}

/// A save made through a tool call records the client's stated name.
pub fn labelled(command: Command, client: Option<&str>) -> Command {
    match command {
        Command::Save {
            description,
            mut evidence,
        } => {
            evidence.client = client.map(str::to_owned);
            Command::Save {
                description,
                evidence,
            }
        }
        other => other,
    }
}
