//! A project that several computers have: what is new here goes to the
//! others once it works together with what they have. `ntv sync` does this
//! when asked, and every command that changes the project does it at its end.
use crate::check_actions::{self, alone, begin};
use crate::output::{self, escaped};
use crate::sync_actions::{both, decide, done, names};
use ntv_core::{Context, Error, ProjectCheck, SyncOptions, SyncReport, SyncSend, Verdict};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::path::Path;

/// Times the others may send something while the check runs here.
const ROUNDS: usize = 5;

/// What the check said about what was to be sent.
pub enum Tried {
    /// There is no check, or nothing to send.
    Not,
    Works(ProjectCheck),
    /// It fails, but what the others have does not work either.
    BrokenBefore(ProjectCheck),
    /// It fails, and only with what is new here: nothing was sent.
    Held(ProjectCheck),
    /// Files changed here and there in the same place have both versions
    /// now: nothing was sent, and there is nothing to check yet.
    Marked,
}

impl Tried {
    /// What is new here stays here for now.
    pub fn held(&self) -> bool {
        matches!(self, Self::Held(_) | Self::Marked)
    }
}

/// One sync; a person chooses between versions that do not fit together.
fn sync(c: &mut Context, options: &mut SyncOptions, json: bool) -> ntv_core::Result<SyncReport> {
    let report = loop {
        match c.sync(options) {
            Err(Error::SyncBoth(place, here, there, files))
                if !json && std::io::stdin().is_terminal() =>
            {
                if !decide(&here, &there, &files, options)? {
                    return Err(Error::SyncBoth(place, here, there, files));
                }
            }
            other => break other?,
        }
    };
    // Choices, and the place, are for the first time only.
    *options = SyncOptions::default();
    Ok(report)
}

/// Brings in what the others have, and sends what is new here if it works.
pub fn run(
    c: &mut Context,
    mut options: SyncOptions,
    check: bool,
    json: bool,
) -> ntv_core::Result<(SyncReport, Tried)> {
    let command = match check {
        true => c.check_command()?,
        false => None,
    };
    let Some(command) = command else {
        let report = sync(c, &mut options, json)?;
        let tried = match report.both_versions.is_empty() {
            true => Tried::Not,
            false => Tried::Marked,
        };
        return Ok((report, tried));
    };
    options.send = SyncSend::None;
    let mut report = sync(c, &mut options, json)?;
    let mut tried = Tried::Not;
    for _ in 0..ROUNDS {
        if report.unsent == 0 {
            return Ok((report, tried));
        }
        if !report.both_versions.is_empty() {
            return Ok((report, Tried::Marked));
        }
        begin(&command, json, " (Ctrl-C stops it; what is saved stays)");
        let verdict = match alone(json, |wait| c.check_to_send(wait)) {
            Ok(verdict) => verdict,
            Err(e) => return report.and_then(Err(e)).map(|report| (report, tried)),
        };
        (options.send, tried) = match verdict {
            Verdict::NotTried => (SyncSend::All, Tried::Not),
            Verdict::Works(save, check) => (SyncSend::Through(save), Tried::Works(check)),
            Verdict::BrokenBefore(save, check) => {
                (SyncSend::Through(save), Tried::BrokenBefore(check))
            }
            Verdict::Breaks(check) => return Ok((report, Tried::Held(check))),
        };
        report = report.and_then(sync(c, &mut options, json))?;
    }
    if report.unsent == 0 {
        return Ok((report, tried));
    }
    let busy = "the others kept sending saves while the check ran here";
    report
        .and_then(Err(Error::Message(busy.into())))
        .map(|report| (report, tried))
}

/// The check's part of what `ntv sync` or a save says: JSON and text.
pub fn told(tried: &Tried) -> ntv_core::Result<Option<(Value, Vec<String>)>> {
    Ok(match tried {
        Tried::Not | Tried::Marked => None,
        Tried::Works(check) => Some((serde_json::to_value(check)?, check_actions::said(check))),
        Tried::BrokenBefore(check) => {
            let mut lines = check_actions::said(check);
            let why = match check.nobody_else {
                true => "It has not worked before either, so it was sent all the same.",
                false => "What the others have does not work either, so it was sent all the same.",
            };
            lines.push(why.into());
            Some((check_actions::data(check)?, lines))
        }
        Tried::Held(check) => {
            let mut data = serde_json::to_value(check)?;
            data["next_action"] = json!(HELD);
            let mut lines = check_actions::said(check);
            let why = match check.nobody_else {
                true => {
                    "Not sent: the others would begin with a project that is broken. To send it as it is: ntv sync --no-check"
                }
                false => {
                    "Not sent: what the others have works, and together with what is new here it does not. Your folder has both."
                }
            };
            lines.push(why.into());
            lines.push(format!("Next: {HELD}"));
            Some((data, lines))
        }
    })
}

/// Files with both versions: what a person does about them.
pub fn marked(paths: &[String]) -> Vec<String> {
    vec![
        format!(
            "You and the others changed the same part of: {}",
            names(paths)
        ),
        "Not sent: the file has both versions, one after the other, between <<<<<<< and >>>>>>>."
            .into(),
        format!("Next: {MARKED}"),
    ]
}

pub const MARKED: &str = "make one version of it, take the <<<<<<<, ======= and >>>>>>> lines out and save, and it goes to them; to talk to them: ntv say \"...\"";

const HELD: &str = "fix it and save again, and it goes to them; to talk to them: ntv say \"...\"";

/// What came with the others' messages.
#[derive(Default)]
pub struct Talk {
    text: Vec<String>,
    private: Vec<Value>,
    /// There are others, and this reached them.
    pub reached: bool,
}

impl Talk {
    /// Adds what scripts need to `data`; returns what a person is told.
    pub fn into(self, data: &mut Value) -> Vec<String> {
        if !self.private.is_empty() {
            data["private_too"] = json!(self.private);
        }
        self.text
    }
}

/// What the others said meanwhile, and what became of the check.
pub fn talk(c: &Context) -> ntv_core::Result<Talk> {
    let Some(news) = c.talk()? else {
        return Ok(Talk::default());
    };
    let mut lines = Vec::new();
    if let Some(check) = &news.check {
        lines.push(format!(
            "{} changed the project's check, here too, to: {}",
            escaped(&check.by),
            escaped(&check.command.join(" "))
        ));
    }
    let (more, private) = crate::private_actions::news(c, &news.private);
    lines.extend(more);
    Ok(Talk {
        text: lines,
        private,
        reached: true,
    })
}

/// Which files are private goes to the others at once, not with a save.
/// `reached`, as for a message: null if there are no others.
pub fn pass_on(cwd: &Path, data: &mut Value) -> Vec<String> {
    let talked = Context::discover_mutation_for(cwd, "say").and_then(|c| talk(&c));
    data["reached"] = match &talked {
        Ok(talk) => json!(talk.reached.then_some(true)),
        Err(_) => json!(false),
    };
    match talked {
        Ok(talk) => talk.into(data),
        Err(e) => vec![format!(
            "The others do not know of it yet; they are told when you next save: {}",
            why(&e)
        )],
    }
}

/// The end of a command that changed the project here: `check` and `sync`
/// of its JSON result, and what a person is told. The change stands whatever
/// comes of this, so nothing here is a failure of that command.
#[derive(Default)]
pub struct After {
    pub check: Option<Value>,
    pub sync: Option<Value>,
    pub messages: Option<Value>,
    pub text: Vec<String>,
    /// The project's version now.
    pub version: Option<String>,
}

pub struct Wanted {
    pub check: bool,
    pub sync: bool,
}

pub fn after_change(cwd: &Path, wanted: &Wanted, json: bool) -> After {
    let mut after = After::default();
    let mut c = match Context::discover_mutation_for(cwd, "sync") {
        Ok(c) => c,
        Err(e) => {
            after.text.push(format!("Not checked or sent: {}", why(&e)));
            return after;
        }
    };
    c.clear_stopped_runs();
    let synced = wanted.sync && matches!(c.sync_status(), Ok(Some(_)));
    if !synced {
        if wanted.check
            && let Some((data, text)) = check_actions::after_change(&c, json)
        {
            after.check = Some(data);
            after.text.push(text);
        }
        return after;
    }
    // First, so that the check is the one the team has now.
    let mut talked = talk(&c);
    match run(&mut c, SyncOptions::default(), wanted.check, json) {
        Ok((report, tried)) => {
            after.sync = serde_json::to_value(&report).ok();
            if let Some(sync) = &mut after.sync {
                sync["held"] = json!(tried.held());
            }
            after
                .text
                .extend(shared(&report, &tried).unwrap_or_else(|e| vec![why(&e)]));
            if let Ok(Some((data, text))) = told(&tried) {
                after.check = Some(data);
                after.text.extend(text);
            }
        }
        Err(e) => {
            // The conversation is at the same place.
            if matches!(e, Error::SyncPlace(..)) {
                talked = Ok(Talk::default());
            }
            let (data, text) = not_sent(&e);
            after.sync = Some(data);
            after.text.extend(text);
        }
    }
    match talked {
        Ok(talk) => {
            let sync = after.sync.get_or_insert_with(|| json!({}));
            after.text.extend(talk.into(sync));
        }
        Err(e) => after
            .text
            .push(format!("Messages did not go through: {}", why(&e))),
    }
    if let Ok(Some((text, data))) = crate::say_actions::new(&c) {
        after.text.push(text);
        after.messages = Some(data);
    }
    after.version = c.version_token().ok();
    after
}

fn why(e: &Error) -> String {
    escaped(&e.to_string())
}

/// After a save, only what is not a matter of course.
fn shared(report: &SyncReport, tried: &Tried) -> ntv_core::Result<Vec<String>> {
    let quiet = report.received.is_empty()
        && report.earlier.is_none()
        && !report.ignores_changed
        && report.unsent == 0
        && !tried.held();
    if quiet {
        return Ok(match report.sent.is_empty() {
            true => Vec::new(),
            false => vec![format!("Sent to {}.", escaped(&report.place))],
        });
    }
    let mut lines = done(report)?;
    if matches!(tried, Tried::Marked) {
        lines.extend(marked(&report.both_versions));
    }
    Ok(lines)
}

fn not_sent(e: &Error) -> (Value, Vec<String>) {
    let (code, _, _, next) = crate::error_codes::classify(e);
    let next = match e {
        Error::SyncPlace(..) => "nothing: it goes out with your next save, or now with ntv sync",
        Error::SyncPartly(..) => "ntv sync",
        _ => next,
    };
    let message = e.to_string();
    let mut data = output::details(e).unwrap_or_else(|| json!({}));
    data["problem"] = json!({"code":code,"message":message,"next_action":next});
    let mut text = vec![format!("Not sent: {}", escaped(&message))];
    let more = match e {
        Error::SyncBoth(_, here, there, files) => both(here, there, files),
        Error::SyncPartly(report, _) => done(report),
        _ => Ok(Vec::new()),
    };
    text.extend(more.unwrap_or_default());
    text.push(format!("What to do: {next}"));
    (data, text)
}
