use crate::output::Output;
use serde_json::{Value, json};

pub const IGNORE_REMOVE_REQUIRES: &str = "path";
/// The store format `ntv admin upgrade` produces and new projects use.
pub const WRITE_FORMAT: u32 = 5;

fn describe(command: &clap::Command) -> Value {
    json!({"name": command.get_name(),
        "description": command.get_about().map(ToString::to_string),
        "hidden": command.is_hide_set(),
        "aliases": command.get_all_aliases().collect::<Vec<_>>(),
        "groups":command.get_groups().map(|g|json!({"name":g.get_id().as_str(),
            "required":g.is_required_set(),"multiple":g.clone().is_multiple(),
            "arguments":g.get_args().map(|id|id.as_str()).collect::<Vec<_>>()
        })).collect::<Vec<_>>(),
        "arguments": command.get_arguments().map(|a| json!({
            "name":a.get_id().as_str(), "long":a.get_long(),
            "position":a.get_index(),
            "required":a.is_required_set(), "global":a.is_global_set(),
            "conflicts":command.get_arg_conflicts_with(a).iter().map(|arg|arg.get_id().as_str()).collect::<Vec<_>>(),
            "requires":if command.get_name() == "ignore" && a.get_id() == "remove" {vec![IGNORE_REMOVE_REQUIRES]}else{vec![]},
            "default_values":a.get_default_values().iter().map(|v|v.to_string_lossy()).collect::<Vec<_>>(),
            "action":format!("{:?}",a.get_action()),
            "values":a.get_value_parser().possible_values().map(|v| v.map(|p|p.get_name().to_owned()).collect::<Vec<_>>())
        })).collect::<Vec<_>>(),
        "commands":command.get_subcommands().map(describe).collect::<Vec<_>>()})
}

pub fn print(json_mode: bool) -> ntv_core::Result<u8> {
    let mut command = crate::help::command();
    command.build();
    let data = json!({"interface_version":1,"result_schema_version":1,
        "release_version":env!("CARGO_PKG_VERSION"),
        "build":{"source_blake3":env!("NTV_SOURCE_DIGEST"),"source_sha256":env!("NTV_SOURCE_SHA256"),
            "target":env!("NTV_BUILD_TARGET"),"profile":env!("NTV_BUILD_PROFILE"),
            "compiler":env!("NTV_COMPILER"),"development_fault_hooks":ntv_core::DEVELOPMENT_FAULT_HOOKS},
        "store_formats":{"read":[1,2,3,4,5],"write":5,"writable":[4,5],"explicit_upgrade":true},
        "backup_formats":{"read":[1,2],"write":2},
        "features":["scoped-sessions","request-replay","expected-version","text-merge","read-only-doctor","history-archive","initial-exclusions","owner-operational-visibility","adoption-preview","adoption-git-inventory","adoption-execution","owner-project-overview","history-navigation","backup-coverage","recovery-rehearsal","selective-recovery","logical-undo-redo","unchanged-save-receipts","streaming-files","nonmutating-inspection","status-diagnostics","exact-git-export","resume-keep-edits","nested-metadata-notices","undo-window","stat-cache","command-tiers","status-dashboard","confirm-rewrites","save-references","automatic-retry","parallel-hashing","sandboxed-work-run","mcp-server","review-queue","save-evidence","store-format-5","tree-manifests","restored-modes","habit-guidance","automatic-save-description","start-suggestions","unsaved-diff-default","recent-history","state-notes","restore-project-id","ssh-sync","data-directory-check","streaming-backup","sync-combine","save-paths","line-origins","find-break","project-check","conversation","team-sync","both-versions","private-files"],
        "exit_codes":{"completed":0,"failed":1,"invalid_usage":2,"conflicts":3,"stale":4,"recovery_pending":5,"busy":5},
        "authority":"command availability does not grant permission; task and session ceilings still apply",
        "command_tiers":{"everyday":crate::help_text::EVERYDAY,"more":crate::help_text::MORE,"groups":crate::help_text::TOOLS,"earlier_names":crate::help_text::ALIASES.iter().map(|(old,new)|json!({"name":old,"replaced_by":new})).collect::<Vec<_>>(),"note":"earlier names remain accepted and hidden from help; result command values are unchanged"},
        "save_references":"#N or N (history number), current, previous, \"N saves ago\", \"yesterday[ HH:MM]\", \"today HH:MM\", \"HH:MM\", \"YYYY-MM-DD[ HH:MM]\" (local time; newest save before the end of that minute or day), or intent text (exact, then substring; several matches fail with AMBIGUOUS_SAVE and data.candidates)",
        "confirmation":"human undo/redo/in-place restore and review accept/send-back/discard preview and ask on a terminal; --yes applies; review decisions with --json need --preview or --yes, and their --preview is read-only; without a terminal the command applies nothing (exit 2); --json never asks; undo/redo --preview is read-only; as for every mutation, discovery may first finish an earlier interrupted operation",
        "request_flags":{"request_id":"mutations, including start/recover/restore-backup; required for adopt execution and rehearse-backup; allocated when omitted for in-place restore, undo, redo and access issue/replace (session issue/replace), reusing an unfinished request with identical arguments (access: the work's pending replacement)", "expected_version":"mutations in existing views", "expected_version_exclusions":["start","recover","restore-backup","rehearse-backup","adopt"],
            "other_exclusions":["sync","sync get"],
            "read_only_exclusions":["interface","doctor","projects","usage","check-backup","backup-coverage","adopt --preview","backup --pre-upgrade","restore --in-place --preview","undo --preview","redo --preview","review","review NAME","review show","review attachment","review accept --preview","review send-back --preview","review discard --preview"],
            "validation":"syntax describes parser arguments; authorization and state preconditions are checked at execution"},
        "syntax":describe(&command)});
    let output = Output::done(
        data,
        format!(
            "NTV {}\nInterface 1; JSON results 1. Reads history formats 1–5; new projects use format 5; format 4 stays 4 until ntv admin upgrade.\nScripts: ntv --json admin interface lists every command. This directory: ntv doctor.",
            env!("NTV_DISPLAY_VERSION")
        ),
    );
    crate::output::print(&output.receipt("interface"), &output.text, None, json_mode)
}

pub fn doctor(root: &std::path::Path, json_mode: bool) -> ntv_core::Result<u8> {
    let (report, _guard) = ntv_core::doctor(root)?;
    let first = report.checks.iter().find(|c| c.exit != 0);
    let exit = first.map_or(0, |c| c.exit);
    let output = Output::done(
        serde_json::to_value(&report)?,
        report
            .checks
            .iter()
            .map(|c| {
                format!(
                    "{}: {}\n  {}",
                    label(c.check),
                    match (c.code, c.exit) {
                        ("READY", _) => "ok".into(),
                        ("NOT_RUN", 0) => "not checked".into(),
                        (code, 0) => code.to_lowercase(),
                        (code, _) => format!("needs attention ({code})"),
                    },
                    c.next_action
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let mut receipt = output.receipt("doctor");
    if let Some(check) = first {
        receipt.outcome = "failed".into();
        receipt.error = Some(json!({"code":check.code,"retryable":check.exit == 5,
            "message":"this directory needs attention before ordinary work", "next_action":check.next_action}));
    }
    crate::output::print(&receipt, &output.text, None, json_mode)?;
    Ok(exit)
}

fn label(check: &str) -> &str {
    match check {
        "recovery" => "Interrupted operation",
        "binding" => "Directory link",
        "compatibility" => "History format",
        "authorization" => "Permissions",
        "projection" => "Agent permissions",
        "handoff" => "Access replacement",
        "verification" => "Full check",
        other => other,
    }
}
