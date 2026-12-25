//! 0.6.8 MCP server (NTV-008): tool schemas, argument refusals and the
//! command allowlist, without a project. Protocol: mcp_protocol_tests.rs;
//! process-level checks: scripts/test_mcp.py.
use crate::args::{Command, Confirm};
use crate::mcp_args::{command, permitted, validate};
use crate::mcp_tools::tool_list;
use crate::mcp_tools::{TOOLS, find};
use serde_json::{Map, json};
use std::path::PathBuf;

#[test]
fn every_tool_has_object_schemas_and_a_valid_name() {
    let listed = tool_list();
    assert_eq!(listed.len(), TOOLS.len());
    for (tool, entry) in TOOLS.iter().zip(&listed) {
        assert!(
            tool.name.len() <= 128
                && tool
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        );
        let input = &entry["inputSchema"];
        assert_eq!(input["type"], "object");
        assert_eq!(input["additionalProperties"], false);
        let properties = input["properties"].as_object().unwrap();
        assert_eq!(properties.len(), tool.fields.len());
        for required in input["required"].as_array().into_iter().flatten() {
            assert!(properties.contains_key(required.as_str().unwrap()));
        }
        let output = &entry["outputSchema"];
        assert_eq!(output["type"], "object");
        assert_eq!(output["properties"]["command"]["const"], tool.command);
        assert_eq!(entry["annotations"]["readOnlyHint"], tool.read_only);
    }
    let names: Vec<_> = TOOLS.iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        [
            "status",
            "save",
            "diff",
            "history",
            "undo",
            "redo",
            "work_list",
            "work_show",
            "work_refresh",
            "work_conflicts",
            "work_resolve",
            "review",
            "review_show",
            "messages",
            "say"
        ]
    );
}

#[test]
fn arguments_outside_the_schema_are_refused() {
    let tool = |n| find(n).unwrap();
    let refused = [
        ("status", json!({"json": true})),
        ("save", json!({})),
        ("save", json!({"intent": ""})),
        ("save", json!({"intent": "ok", "request_id": "x"})),
        ("save", json!({"intent": "a\u{0}b"})),
        ("save", json!({"intent": 7})),
        (
            "diff",
            json!({"path": "../outside", "from": "#1", "to": "#2"}),
        ),
        (
            "diff",
            json!({"path": "a/../../b", "from": "#1", "to": "#2"}),
        ),
        (
            "diff",
            json!({"path": "/etc/passwd", "from": "#1", "to": "#2"}),
        ),
        (
            "diff",
            json!({"path": "--from-file=/etc/passwd", "from": "#1", "to": "#2"}),
        ),
        ("diff", json!({"from": "--yes", "to": "#2"})),
        ("diff", json!({"from": "#1"})),
        ("diff", json!({"path": "a"})),
        ("diff", json!({"work": "t", "unsaved": true})),
        ("diff", json!({"work": "--all"})),
        ("diff", json!({"summary": "yes"})),
        ("history", json!({"limit": 0})),
        ("history", json!({"limit": 1001})),
        ("history", json!({"limit": 2.5})),
        ("history", json!({"limit": 1e9})),
        ("history", json!({"offset": -0.5})),
        ("history", json!({"offset": -1})),
        ("history", json!({"offset": 1_000_000_001u64})),
        ("history", json!({"path": "./edit"})),
        ("history", json!({"path": "a//b"})),
        ("history", json!({"path": "a/"})),
        ("history", json!({"path": "src/.NTV/x"})),
        ("history", json!({"path": ".git"})),
        ("history", json!({"path": "a\\b"})),
        ("history", json!({"path": "e\u{301}"})),
        (
            "undo",
            json!({"request_id": "5f0c1c43-7d0e-4a8e-9b2f-0d6f4d1a9c11"}),
        ),
        ("undo", json!({"apply": false, "expected_version": "v-1"})),
        ("save", json!({"intent": "x", "request_id": "not-a-uuid"})),
        ("save", json!({"intent": "x", "expected_version": "--yes"})),
        ("history", json!({"since": "yesterday"})),
        ("undo", json!({"apply": "true"})),
        ("undo", json!({"yes": true})),
        ("work_show", json!({})),
        ("work_show", json!({"name": "../other"})),
        ("work_show", json!({"name": "-x"})),
        ("work_show", json!({"name": "a\nb"})),
        ("work_resolve", json!({"name": "t", "path": "f"})),
        (
            "work_resolve",
            json!({"name": "t", "path": "f", "choose": "work", "delete": true}),
        ),
        (
            "work_resolve",
            json!({"name": "t", "path": "f", "delete": false}),
        ),
        (
            "work_resolve",
            json!({"name": "t", "path": "f", "choose": "both"}),
        ),
        (
            "work_resolve",
            json!({"name": "t", "path": "f", "choose": "work", "from_file": "/etc/passwd"}),
        ),
    ];
    for (name, args) in refused {
        assert!(validate(tool(name), Some(&args)).is_err(), "{name} {args}");
    }
    assert!(validate(tool("status"), Some(&json!([1]))).is_err());
    let accepted = [
        ("status", json!({})),
        ("save", json!({"intent": "--yes is only words here"})),
        (
            "diff",
            json!({"from": "#1", "to": "2 saves ago", "path": "dir/file..txt"}),
        ),
        ("diff", json!({"work": "t", "unsaved": false})),
        (
            "history",
            json!({"limit": 1000, "offset": 0, "since": "2026-10-01"}),
        ),
        ("undo", json!({"apply": true})),
        ("history", json!({"limit": 1.0, "offset": 1e0})),
        (
            "undo",
            json!({"apply": true, "request_id": "5f0c1c43-7d0e-4a8e-9b2f-0d6f4d1a9c11"}),
        ),
        ("save", json!({"intent": "x", "expected_version": "v-0123"})),
        (
            "history",
            json!({"path": "src/main.rs", "offset": 1_000_000_000u64}),
        ),
        (
            "work_resolve",
            json!({"name": "t", "path": "f", "delete": true}),
        ),
    ];
    for (name, args) in accepted {
        assert!(validate(tool(name), Some(&args)).is_ok(), "{name} {args}");
    }
    // An intent that looks like an option stays the description.
    let args = validate(tool("save"), Some(&json!({"intent": "--yes"}))).unwrap();
    let Command::Save { description, .. } = command(tool("save"), &args, None).unwrap() else {
        panic!("save maps to save");
    };
    assert_eq!(description.as_deref(), Some("--yes"));
    // Undo previews unless apply is true.
    let preview = command(tool("undo"), &Map::new(), None).unwrap();
    assert!(matches!(
        preview,
        Command::Undo {
            confirm: Confirm {
                yes: false,
                preview: true
            }
        }
    ));
    assert!(!preview.mutates());
}

#[test]
fn a_broker_binding_refuses_other_work() {
    let args = validate(find("work_show").unwrap(), Some(&json!({"name": "other"}))).unwrap();
    assert!(command(find("work_show").unwrap(), &args, Some("task")).is_err());
    let args = validate(find("diff").unwrap(), Some(&json!({"work": "other"}))).unwrap();
    assert!(command(find("diff").unwrap(), &args, Some("task")).is_err());
    let args = validate(find("work_show").unwrap(), Some(&json!({"name": "task"}))).unwrap();
    assert!(command(find("work_show").unwrap(), &args, Some("task")).is_ok());
}

#[test]
fn administration_commands_are_never_permitted() {
    let p = || PathBuf::from("x");
    let refused = [
        Command::Archives,
        Command::ArchiveDeleteCancel,
        Command::Unarchive { file: p() },
        Command::ArchiveDelete {
            file: p(),
            preview: true,
            checksum: None,
        },
        Command::Upgrade { store: None },
        Command::Resume { keep_edits: false },
        Command::Forget {
            preview: true,
            confirm: None,
        },
        Command::RestoreBackup {
            bundle: p(),
            store: p(),
        },
        Command::Recover {
            project_id: uuid::Uuid::nil(),
            to: p(),
        },
        Command::ExportGit { destination: p() },
        Command::Sync {
            sub: None,
            options: crate::sync_args::SyncOptions {
                to: None,
                ssh: None,
                take_theirs: false,
                mine: Vec::new(),
                theirs: Vec::new(),
                no_check: false,
            },
        },
        Command::Backup {
            output: p(),
            pre_upgrade: false,
        },
        Command::CheckBackup { file: p() },
        Command::Artifact { to: p() },
        Command::Verify,
        Command::Usage,
        Command::Interface,
        Command::Doctor,
        Command::Start {
            store: None,
            exclusions: vec![],
        },
        Command::Combine {
            no_check: false,
            work_name: "t".into(),
        },
        Command::Close { name: "t".into() },
        Command::Check {
            off: false,
            command: vec!["true".into()],
        },
        Command::Capabilities {
            principal: "a".into(),
            set: Some("save".into()),
        },
        Command::Mcp { connect: false },
        Command::Resolve {
            work_name: "t".into(),
            path: p(),
            choose: None,
            from_file: Some(p()),
            delete: false,
        },
        Command::Read {
            path: p(),
            at: None,
            saves: false,
        },
    ];
    for c in &refused {
        assert!(!permitted(c), "{}", c.name());
    }
}

#[test]
fn result_schemas_describe_recorded_modes() {
    // Review round 16: format 5 changes and conflict sides carry octal modes.
    for (name, fields) in [
        ("diff", &["before_mode", "after_mode"][..]),
        ("work_show", &["before_mode", "after_mode"][..]),
        ("review_show", &["before_mode", "after_mode"][..]),
        ("work_conflicts", &["\"mode\""][..]),
    ] {
        let schema = crate::mcp_schemas::output_schema(find(name).unwrap()).to_string();
        for field in fields {
            assert!(schema.contains(field), "{name} lacks {field}");
        }
    }
}
