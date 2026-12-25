//! `ntv find-break -- COMMAND`: runs a test on earlier saves until the one
//! that broke it is found. A read-only command: no history, no project file.
use crate::output::{self, Output, escaped, shown_line};
use ntv_core::{Context, Error, LineSave, Tried, Tryout};
use serde_json::json;
use std::ffi::OsString;
use std::path::Path;

struct Search<'a> {
    context: &'a Context,
    line: &'a [LineSave],
    command: &'a [OsString],
    place: Tryout,
    json: bool,
    /// What was tried: the place on the line, and how it went.
    tried: Vec<(usize, Tried)>,
}

fn named(save: &LineSave) -> String {
    format!("#{} \"{}\"", save.number, escaped(&save.intent))
}

impl Search<'_> {
    /// Whether the command succeeds with the files of `line[at]`.
    fn works(&mut self, at: usize) -> ntv_core::Result<bool> {
        let save = &self.line[at];
        self.place.put(self.context, save)?;
        let tried = self.place.run(self.command, &named(save))?;
        let works = tried.works;
        if !self.json {
            let what = match works {
                true => "works".to_owned(),
                false => format!("broken ({})", tried.ending),
            };
            output::tell(&format!("  {what}: {}", named(save)));
        }
        self.tried.push((at, tried));
        Ok(works)
    }

    /// The newest save that still works and the next one, which does not.
    /// `None` for the first: not even the oldest one works.
    fn find(&mut self, worked: Option<usize>) -> ntv_core::Result<Option<(Option<usize>, usize)>> {
        if self.works(0)? {
            return Ok(None);
        }
        let last = self.line.len() - 1;
        let mut broken = 0;
        let mut good = None;
        if let Some(at) = worked {
            if at == 0 || !self.works(at)? {
                return Err(Error::Message(format!(
                    "the command fails on {} too, the save you say it worked at",
                    named(&self.line[at])
                )));
            }
            good = Some(at);
        }
        let mut step = 1;
        while good.is_none() {
            if broken == last {
                return Ok(Some((None, last)));
            }
            let at = (broken + step).min(last);
            step *= 2;
            match self.works(at)? {
                true => good = Some(at),
                false => broken = at,
            }
        }
        let mut good = good.unwrap_or(last);
        while good - broken > 1 {
            let middle = broken + (good - broken) / 2;
            match self.works(middle)? {
                true => good = middle,
                false => broken = middle,
            }
        }
        Ok(Some((Some(good), broken)))
    }
}

pub fn run(
    cwd: &Path,
    worked_at: Option<&str>,
    command: &[OsString],
    json_mode: bool,
) -> ntv_core::Result<u8> {
    let context = match Context::discover_for(cwd, "find-break") {
        Err(Error::OperationDenied) => return Err(Error::OwnerOnly),
        other => other?,
    };
    // Without a command: the project's own check.
    let own: Vec<OsString>;
    let command = match command {
        [] => {
            let check = context.check_command()?.ok_or_else(|| {
                Error::Message(
                    "give your test command: ntv find-break -- COMMAND (or set one for the project: ntv check -- COMMAND)"
                        .into(),
                )
            })?;
            own = check.into_iter().map(OsString::from).collect();
            &own[..]
        }
        given => given,
    };
    let (line, worked) = context.saves_to_try(worked_at)?;
    let mut search = Search {
        context: &context,
        line: &line,
        command,
        place: Tryout::new(&context)?,
        json: json_mode,
        tried: Vec::new(),
    };
    let found = search.find(worked);
    let Search { place, tried, .. } = search;
    let left = place.directory.clone();
    if let Err(e) = place.finish() {
        output::tell(&format!(
            "The private copy could not be removed: {} ({e})",
            escaped(&left.display().to_string())
        ));
    }
    let found = found?;
    let show =
        |at: usize| json!({"number":line[at].number,"time":line[at].time,"intent":line[at].intent});
    let list: Vec<_> = tried
        .iter()
        .map(|(at, t)| json!({"number":line[*at].number,"works":t.works}))
        .collect();
    let mut data = json!({"broke_in":null,"worked_in":null,"tried":list});
    let text = match found {
        None => format!(
            "The last save works: {}.\nUnsaved changes are not tried; save them first if they are what broke it.",
            named(&line[0])
        ),
        Some((good, broken)) => {
            data["broke_in"] = show(broken);
            let output = tried.iter().rev().find(|(at, _)| *at == broken);
            let output = output.map_or("", |(_, tried)| tried.output.as_str());
            data["output"] = json!(output);
            let output: Vec<_> = output.lines().map(shown_line).collect();
            let output = output.join("\n");
            let mut text = if output.is_empty() {
                String::new()
            } else {
                format!("What the command said last:\n{output}\n\n")
            };
            let time = crate::status_view::local_time(&line[broken].time)?;
            match good {
                Some(good) => {
                    data["worked_in"] = show(good);
                    text.push_str(&format!(
                        "It broke in {} ({time}).\nThe save before, {}, works.\nSee what changed: ntv diff --from {} --to {}",
                        named(&line[broken]),
                        named(&line[good]),
                        line[good].number,
                        line[broken].number
                    ));
                }
                None => text.push_str(&format!(
                    "Every save tried is broken, the first one ({time}) included. The command may need something that is not in a save, such as installed packages."
                )),
            }
            text
        }
    };
    let result = Output::done(data, text);
    output::print(&result.receipt("find-break"), &result.text, None, json_mode)
}
