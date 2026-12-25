//! 0.6.9 review arguments (NTV-009): recorded request arguments, decisions
//! kept out of MCP, and the attach/check argument rules.
use crate::args::{Cli, Command};
use crate::mcp_args::{command, permitted, validate};
use crate::mcp_review::labelled;
use crate::mcp_tools::find;
use clap::FromArgMatches;
use serde_json::json;

fn parse(args: &[&str]) -> Command {
    let matches = crate::help::command()
        .try_get_matches_from(std::iter::once("ntv").chain(args.iter().copied()))
        .unwrap();
    Cli::from_arg_matches(&matches).unwrap().command.normalize()
}

#[test]
fn plain_save_records_what_earlier_releases_recorded() {
    let save = parse(&["save", "works"]);
    assert_eq!(
        save.recorded().unwrap(),
        json!({"Save":{"description":"works"}})
    );
    let attached = parse(&["save", "works", "--attach", "a.log", "--check", "passed"]);
    assert_eq!(
        attached.recorded().unwrap(),
        json!({"Save":{"description":"works","attach":["a.log"],"check":"passed"}})
    );
}

#[test]
fn accept_is_combine_and_decisions_are_mutations() {
    let accept = parse(&["review", "accept", "w", "--yes"]);
    let combine = parse(&["work", "combine", "w"]);
    assert_eq!(accept.name(), "combine");
    assert_eq!(accept.recorded().unwrap(), combine.recorded().unwrap());
    assert!(accept.mutates());
    assert!(!parse(&["review", "accept", "w", "--preview"]).mutates());
    let back = parse(&["review", "send-back", "w", "--note", "fix"]);
    assert_eq!((back.name(), back.mutates()), ("send-back", true));
    let discard = parse(&["review", "discard", "w", "--yes"]);
    assert_eq!((discard.name(), discard.mutates()), ("discard", true));
    for read in [
        parse(&["review"]),
        parse(&["review", "w"]),
        parse(&["review", "show", "w"]),
        parse(&["review", "attachment", "a.log"]),
    ] {
        assert_eq!((read.name(), read.mutates()), ("review", false));
    }
}

#[test]
fn decisions_and_attachment_reads_are_never_mcp_commands() {
    for args in [
        &["review", "accept", "w", "--yes"][..],
        &["review", "send-back", "w", "--note", "x", "--yes"],
        &["review", "discard", "w", "--yes"],
        &["review", "attachment", "a.log"],
    ] {
        assert!(!permitted(&parse(args)), "{args:?}");
    }
    assert!(permitted(&parse(&["review"])) && permitted(&parse(&["review", "w"])));
    for name in [
        "review_accept",
        "review_send_back",
        "review_discard",
        "accept",
        "discard",
    ] {
        assert!(find(name).is_none(), "{name}");
    }
}

#[test]
fn attach_arguments_are_checked_and_the_client_is_a_label() {
    let tool = find("save").unwrap();
    for refused in [
        json!({"intent":"x","attach":["../a"]}),
        json!({"intent":"x","attach":["/etc/hostname"]}),
        json!({"intent":"x","attach":[".ntv"]}),
        json!({"intent":"x","attach":["a","a"]}),
        json!({"intent":"x","attach":[]}),
        json!({"intent":"x","attach":["-a"]}),
        json!({"intent":"x","check":"passed"}),
        json!({"intent":"x","attach":["a"],"check":"ok"}),
    ] {
        assert!(validate(tool, Some(&refused)).is_err(), "{refused}");
    }
    let args = validate(
        tool,
        Some(&json!({"intent":"x","attach":["a.log"],"check":"failed"})),
    )
    .unwrap();
    let Command::Save { evidence, .. } = labelled(command(tool, &args, None).unwrap(), Some("c 1"))
    else {
        panic!("save maps to save");
    };
    assert_eq!(evidence.attach, [std::path::PathBuf::from("a.log")]);
    assert_eq!(evidence.client.as_deref(), Some("c 1"));
    // The client label is never part of recorded arguments.
    let recorded = serde_json::to_value(&evidence).unwrap();
    assert!(recorded.get("client").is_none());
}
