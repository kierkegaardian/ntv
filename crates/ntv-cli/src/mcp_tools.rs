//! The MCP tool set: a closed table. Each tool maps onto exactly one
//! ordinary NTV command (`command`, the `command` value of its JSON result);
//! nothing else, and no owner-administration command, is reachable.
use crate::mcp_schemas::Kind;
use serde_json::{Value, json};

pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    pub description: &'static str,
}

pub struct Tool {
    pub name: &'static str,
    /// The NTV command it runs (`ntv --json COMMAND`'s result `command`).
    pub command: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub fields: &'static [Field],
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
}

const fn field(name: &'static str, kind: Kind, required: bool, description: &'static str) -> Field {
    Field {
        name,
        kind,
        required,
        description,
    }
}

const WORK: Field = field("name", Kind::Name, true, "Work name");
const REQUEST: Field = field(
    "request_id",
    Kind::RequestId,
    false,
    "Make the change safe to retry: repeat it with the same UUID (like --request-id)",
);
const EXPECTED: Field = field(
    "expected_version",
    Kind::Version,
    false,
    "Refuse unless the project is still at this version (data.version; like --expected-version)",
);
const APPLY: Field = field(
    "apply",
    Kind::Bool,
    false,
    "true applies it (like --yes); omitted or false only shows what would change",
);

#[rustfmt::skip]
pub const TOOLS: &[Tool] = &[
    Tool { name: "status", command: "status", title: "Status",
        description: "Last save, unsaved changes, agent work and anything that needs attention (ntv --json status).",
        fields: &[], read_only: true, destructive: false, idempotent: true },
    Tool { name: "save", command: "save", title: "Save",
        description: "Save the current files with a short description of what works (ntv --json save). In a work directory, or under ntv work run --mcp, this saves the work.",
        fields: &[
            field("intent", Kind::Intent, true, "What works now, in a few words"),
            field("attach", Kind::Paths, false, "Project files to attach as evidence, as paths from the project's (or work's) root, not the server's starting folder; readable by whoever may read that path"),
            field("check", Kind::Check, false, "The check result these attachments show (like --check); needs attach. A label you report, not verified"),
            REQUEST,
            EXPECTED,
        ],
        read_only: false, destructive: false, idempotent: false },
    Tool { name: "diff", command: "diff", title: "Diff",
        description: "Show changes (ntv --json diff): by default the last saved change (in a work: its saved changes); or unsaved edits, an agent work, or between two saves.",
        fields: &[
            field("summary", Kind::Bool, false, "List changed files without their contents"),
            field("unsaved", Kind::Bool, false, "Compare the files here with the last save"),
            field("work", Kind::Name, false, "Compare this agent work with the project"),
            field("from", Kind::SaveRef, false, "First save to compare (#N, \"2 saves ago\", a time or words); needs to"),
            field("to", Kind::SaveRef, false, "Second save to compare; needs from"),
            field("path", Kind::Path, false, "Only this file or folder (with from/to)"),
        ],
        read_only: true, destructive: false, idempotent: true },
    Tool { name: "history", command: "history", title: "History",
        description: "List saves and other recorded changes, oldest first; filter by words, file or day (ntv --json history). Read-only.",
        fields: &[
            field("text", Kind::Text, false, "Only entries whose description contains this text (case-sensitive)"),
            field("path", Kind::Path, false, "Only entries that changed this file or folder"),
            field("since", Kind::Day, false, "From this day, YYYY-MM-DD (UTC)"),
            field("until", Kind::Day, false, "Up to this day, YYYY-MM-DD (UTC)"),
            field("limit", Kind::Limit, false, "At most this many (1-1000, default 50)"),
            field("offset", Kind::Offset, false, "Skip this many matches (next page)"),
        ],
        read_only: true, destructive: false, idempotent: true },
    Tool { name: "undo", command: "undo", title: "Undo",
        description: "Undo the last change. Without apply: true it only previews (ntv --json undo --preview); with it, it applies (ntv --json undo --yes). Nothing is lost; redo brings it back.",
        fields: &[APPLY, REQUEST, EXPECTED], read_only: false, destructive: false, idempotent: false },
    Tool { name: "redo", command: "redo", title: "Redo",
        description: "Redo what undo reversed. Without apply: true it only previews; with it, it applies (ntv --json redo --yes).",
        fields: &[APPLY, REQUEST, EXPECTED], read_only: false, destructive: false, idempotent: false },
    Tool { name: "work_list", command: "works", title: "List work",
        description: "List agent work you may see and what each needs next (ntv --json work list).",
        fields: &[], read_only: true, destructive: false, idempotent: true },
    Tool { name: "work_show", command: "inspect", title: "Show work",
        description: "One piece of work: directory, status, changes and conflicts (ntv --json work show NAME).",
        fields: &[WORK], read_only: true, destructive: false, idempotent: true },
    Tool { name: "work_refresh", command: "refresh", title: "Refresh work",
        description: "Update work with the project's latest saves and permissions; overlapping edits become conflicts (ntv --json work refresh NAME).",
        fields: &[WORK, REQUEST, EXPECTED], read_only: false, destructive: false, idempotent: false },
    Tool { name: "work_conflicts", command: "conflicts", title: "List conflicts",
        description: "The conflicts of one piece of work, with each side's content (base64) and whether it is decided.",
        fields: &[WORK], read_only: true, destructive: false, idempotent: true },
    Tool { name: "work_resolve", command: "resolve", title: "Resolve a conflict",
        description: "Decide one conflict: keep the project's or the work's side (choose), or delete the file (delete: true) (ntv --json work resolve).",
        fields: &[
            WORK,
            field("path", Kind::Path, true, "The conflicting file"),
            field("choose", Kind::Choice, false, "Which side to keep: project or work"),
            field("delete", Kind::Bool, false, "true deletes the file instead"),
            REQUEST,
            EXPECTED,
        ],
        read_only: false, destructive: false, idempotent: false },
    Tool { name: "review", command: "review", title: "Review queue",
        description: "Work waiting for review that you may see (in a work directory: your own): intent, author labels, files, check result, conflicts, evidence and review notes (ntv --json review). Read-only; accepting, sending back and discarding are the owner's, outside MCP.",
        fields: &[field("all", Kind::Bool, false, "Include combined and closed work")],
        read_only: true, destructive: false, idempotent: true },
    Tool { name: "review_show", command: "review", title: "Show work for review",
        description: "One piece of work as a reviewer sees it, with its changes, evidence and review notes, including a note it was sent back with (ntv --json review NAME). Read-only.",
        fields: &[WORK], read_only: true, destructive: false, idempotent: true },
    Tool { name: "messages", command: "messages", title: "Read the conversation",
        description: "What the project's owner and its agents said to each other, oldest first; new counts the last ones you have not answered (ntv --json say). status shows the new ones too.",
        fields: &[], read_only: true, destructive: false, idempotent: true },
    Tool { name: "say", command: "say", title: "Say something",
        description: "Tell the project's owner and its other agents something, such as why you need a change they made to stay or go (ntv --json say TEXT). Everybody who works on the project reads it.",
        fields: &[field("text", Kind::Text, true, "What to say, in plain words; no secrets"), REQUEST],
        read_only: false, destructive: false, idempotent: false },
];

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

/// The `tools/list` entries: name, title, description, schemas, hints.
pub fn tool_list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|t| {
            json!({"name":t.name,"title":t.title,"description":t.description,
                "inputSchema":crate::mcp_schemas::input_schema(t),
                "outputSchema":crate::mcp_schemas::output_schema(t),
                "annotations":{"title":t.title,"readOnlyHint":t.read_only,
                    "destructiveHint":t.destructive,"idempotentHint":t.idempotent,
                    "openWorldHint":false}})
        })
        .collect()
}
