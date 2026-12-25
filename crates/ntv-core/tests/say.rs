//! `ntv say`: one conversation for a project's owner and its agents.
mod common;
use common::Fixture;
use ntv_core::Context;
use serial_test::serial;
use std::path::Path;

fn said(c: &Context) -> Vec<(String, String)> {
    let (messages, _) = c.conversation().unwrap();
    messages.into_iter().map(|m| (m.by, m.text)).collect()
}

fn new(c: &Context) -> Vec<String> {
    let messages = c.new_messages().unwrap();
    messages.into_iter().map(|m| m.text).collect()
}

#[test]
#[serial]
fn everybody_hears_it_until_they_answer_or_save() {
    let f = Fixture::new(&[("a", "one")]);
    f.grant(".");
    let work = f.work("task");
    let agent = || Context::discover(&work).unwrap();
    assert!(said(&f.owner()).is_empty());
    f.owner()
        .say("  Why the new name?\nThe list has the old one.\n")
        .unwrap();
    f.owner().say("Take your time.").unwrap();
    assert_eq!(new(&f.owner()), [""; 0], "one's own is not new");
    assert_eq!(
        new(&agent()),
        [
            "Why the new name?\nThe list has the old one.",
            "Take your time."
        ]
    );
    assert_eq!(new(&agent()).len(), 2, "looking does not end it");
    agent().say("It clashed.").unwrap();
    assert_eq!(new(&agent()), [""; 0]);
    assert_eq!(new(&f.owner()), ["It clashed."]);
    f.write("a", "two");
    f.owner().save("two").unwrap();
    assert_eq!(new(&f.owner()), [""; 0]);
    let owner = f.owner().view.principal.clone();
    let by: Vec<_> = said(&agent()).into_iter().map(|(by, _)| by).collect();
    assert_eq!(by, [owner.as_str(), &owner, "agent"]);
    // Words change no file and are no step of undo.
    assert_eq!(f.owner().status().unwrap(), []);
    f.owner().say("Fine.").unwrap();
    f.owner().undo().unwrap();
    assert_eq!(std::fs::read_to_string(f.root.join("a")).unwrap(), "one");
    f.owner().verify().unwrap();
}

#[test]
#[serial]
fn a_message_is_text_of_some_length() {
    let f = Fixture::new(&[("a", "one")]);
    for text in ["", " \n", "a\0b", &"x".repeat(100_000)] {
        assert!(f.owner().say(text).is_err());
    }
    assert!(said(&f.owner()).is_empty());
}

#[test]
#[serial]
fn an_agent_without_permission_to_look_hears_nothing() {
    use ntv_core::authorization::Capability;
    let f = Fixture::new(&[("a", "one")]);
    f.grant(".");
    f.owner().say("CANARY").unwrap();
    let work = common::work_with_operations(&f.owner(), "t", "agent", "t", &[Capability::Save]);
    let agent = Context::discover(&work.path).unwrap();
    assert!(agent.conversation().is_err() && new(&agent).is_empty());
    // It is not among the things its files tell either.
    assert!(
        !agent
            .list(Some(Path::new(".")))
            .is_ok_and(|l| l.iter().any(|p| p.contains("CANARY")))
    );
}

/// `ntv status` asks for new messages in every directory, also in agent work
/// of a history in format 1 or 2, which it has always shown.
#[test]
#[serial]
fn a_history_that_needs_an_upgrade_has_no_messages() {
    let f = Fixture::new(&[("a", "one")]);
    f.grant(".");
    let work = f.owner().work("t", "agent", None).unwrap();
    let agent = Context::discover(&work.path).unwrap();
    let project = f.owner().store.root.join("project.json");
    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    old["format"] = 1.into();
    std::fs::write(&project, serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(matches!(
        agent.conversation(),
        Err(ntv_core::Error::UpgradeRequired)
    ));
    assert!(new(&agent).is_empty());
}
