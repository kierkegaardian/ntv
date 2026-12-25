//! Show what undo, redo or an in-place restore will change, then ask.
//! `--yes` skips the question; `--json` never asks (scripts keep their
//! 0.6.4 behavior). Without a terminal to ask on, the command applies nothing
//! (discovery may still finish an earlier interrupted operation, as every
//! mutation has since 0.6.0).
use crate::output::{escaped, prompt, tell};
use crate::restore_args::RestoreOptions;
use ntv_core::{Context, NavigationPreview};
use std::fs::Metadata;
use std::io::{self, BufRead, IsTerminal};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};

/// Exit code when the change was shown but not applied.
pub const NOT_APPLIED: u8 = 2;

pub enum Answer {
    Yes,
    /// Declined at the prompt, or no terminal to ask on.
    No(u8),
}

/// What the question is about. If it cannot be shown, nothing is asked or
/// applied, also when only the reader has gone. A person who will be asked
/// sees it where the question is, on standard error, unless the terminal they
/// answer on or that same stream already has it.
fn show(text: &str) -> io::Result<()> {
    let text = format!("{text}\n");
    crate::output::say(text.as_bytes())?;
    if !io::stdin().is_terminal() {
        return Ok(());
    }
    let (input, out, err) = (
        target(io::stdin())?,
        target(io::stdout())?,
        target(io::stderr())?,
    );
    let same = |a: &Metadata, b: &Metadata| (a.dev(), a.ino()) == (b.dev(), b.ino());
    if same(&out, &input) {
        return Ok(());
    }
    // `/dev/null` also stands in for a stream that was closed at the start.
    let null = std::fs::metadata("/dev/null")?;
    if err.file_type().is_char_device() && err.rdev() == null.rdev() {
        return Err(io::Error::other(
            "there is nowhere to show what would change, so nothing was changed",
        ));
    }
    if !same(&out, &err) {
        prompt(&text)?;
    }
    Ok(())
}

/// What a stream writes to.
fn target(stream: impl AsFd) -> io::Result<Metadata> {
    std::fs::File::from(stream.as_fd().try_clone_to_owned()?).metadata()
}

fn ask(question: &str, retry: &str) -> io::Result<Answer> {
    if !io::stdin().is_terminal() {
        tell(&format!(
            "This command changed nothing. To apply without being asked: {retry}"
        ));
        return Ok(Answer::No(NOT_APPLIED));
    }
    prompt(&format!("{question} [y/N] "))?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    if matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
        Ok(Answer::Yes)
    } else {
        tell("This command changed nothing.");
        Ok(Answer::No(0))
    }
}

pub fn navigation_text(preview: &NavigationPreview, redo: bool) -> String {
    let verb = if redo { "Redo" } else { "Undo" };
    let mut lines = vec![if preview.changes.is_empty() {
        format!("{verb} changes no files.")
    } else {
        format!("{verb} will change {} file(s):", preview.changes.len())
    }];
    for c in &preview.changes {
        lines.push(format!("  {}: {}", c.kind, escaped(&c.path)));
    }
    if preview.restores_unsaved {
        lines.push(
            "These are your unsaved edits: they come back unsaved; save them to keep them.".into(),
        );
    }
    if preview.redo_available > 0 {
        lines.push(format!(
            "{} earlier undo(s) here can still be redone (ntv redo).",
            preview.redo_available
        ));
    }
    if !preview.keeps_unsaved.is_empty() {
        lines.push(
            "Your unsaved edits are saved in history first (ntv redo brings them back):".into(),
        );
        for p in &preview.keeps_unsaved {
            lines.push(format!("  {}", escaped(p)));
        }
    }
    lines.join("\n")
}

/// Preview undo/redo and ask. `Ok(Some)` is the accepted preview to apply.
/// The newest save, so a repeated command after a lost response shows that
/// the earlier one already finished.
/// Omitted where this directory may not inspect status (undo alone is allowed).
fn last_change(c: &Context) -> ntv_core::Result<()> {
    let last = match c.last_save() {
        Ok(last) => last,
        Err(ntv_core::Error::OperationDenied) => None,
        Err(e) => return Err(e),
    };
    if let Some(l) = last {
        show(&format!(
            "Last change: #{} \"{}\" ({})",
            l.number,
            escaped(&l.intent),
            crate::status_view::local_time(&l.time)?
        ))?;
    }
    Ok(())
}

pub fn navigation(c: &Context, redo: bool) -> ntv_core::Result<Result<NavigationPreview, u8>> {
    let preview = c.navigation_preview(redo)?;
    last_change(c)?;
    show(&navigation_text(&preview, redo))?;
    let verb = if redo { "redo" } else { "undo" };
    Ok(
        match ask(&format!("Apply this {verb}?"), &format!("ntv {verb} --yes"))? {
            Answer::Yes => Ok(preview),
            Answer::No(code) => Err(code),
        },
    )
}

/// Preview an in-place restore, ask unless `--yes`, and fill in the exact plan
/// so the restore applies only what was shown. `Err(code)`: not applied.
pub fn restore(c: &Context, options: &mut RestoreOptions) -> ntv_core::Result<Result<(), u8>> {
    let preview = c.selected_restore_preview(&options.state, &options.paths)?;
    if !options.yes && !preview.changes.is_empty() {
        let mut lines = vec![if preview.changes.is_empty() {
            "These files already match that save.".to_owned()
        } else {
            format!("Restore will change {} file(s):", preview.changes.len())
        }];
        for c in &preview.changes {
            lines.push(format!(
                "  {}: {}{}",
                c.kind,
                escaped(&c.path),
                crate::restore_actions::permission_change(c)
            ));
        }
        if !preview.preserved_unsaved.is_empty() {
            lines.push(format!(
                "{} unsaved edit(s) here are saved in history first (ntv undo brings them back).",
                preview.preserved_unsaved.len()
            ));
        }
        lines.push("Full change: add --preview.".into());
        last_change(c)?;
        show(&lines.join("\n"))?;
        let mut retry = vec![
            "ntv".to_owned(),
            "restore".into(),
            shell_word(&options.state),
        ];
        for p in &options.paths {
            retry.extend(["--path".into(), shell_word(p)]);
        }
        retry.push("--yes".into());
        if let Answer::No(code) = ask("Apply this restore?", &retry.join(" "))? {
            return Ok(Err(code));
        }
    }
    options.plan = Some(preview.plan.clone());
    Ok(Ok(()))
}

/// Show a review decision and ask unless `--yes`. `Err(code)`: not applied.
pub fn review(
    c: &Context,
    action: &crate::review_args::Decision,
) -> ntv_core::Result<Result<(), u8>> {
    use crate::review_args::Decision;
    show(&crate::review_preview::preview(c, action)?.text.join("\n"))?;
    let name = shell_word(action.work().unwrap_or_default());
    let (question, retry) = match action {
        Decision::Accept { .. } => (
            "Accept this work?",
            format!("ntv review accept {name} --yes"),
        ),
        Decision::SendBack { note, .. } => (
            "Send this work back?",
            format!(
                "ntv review send-back {name} --note={} --yes",
                shell_word(note)
            ),
        ),
        Decision::Discard {
            note: Some(note), ..
        } if !note.trim().is_empty() => (
            "Discard this work?",
            format!(
                "ntv review discard {name} --note={} --yes",
                shell_word(note)
            ),
        ),
        _ => (
            "Discard this work?",
            format!("ntv review discard {name} --yes"),
        ),
    };
    Ok(match ask(question, &retry)? {
        Answer::Yes => Ok(()),
        Answer::No(code) => Err(code),
    })
}

fn shell_word(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
    {
        value.to_owned()
    } else if value.chars().any(char::is_control) {
        // Bash ANSI-C quoting: exact bytes back, nothing raw on the terminal.
        let mut out = String::from("$'");
        for c in value.chars() {
            match c {
                '\\' | '\'' => out.extend(['\\', c]),
                c if c.is_control() => {
                    let mut buffer = [0; 4];
                    for b in c.encode_utf8(&mut buffer).bytes() {
                        out.push_str(&format!("\\x{b:02x}"));
                    }
                }
                c => out.push(c),
            }
        }
        out.push('\'');
        out
    } else {
        // Single quotes keep every other character exactly.
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}
