use crate::{
    output::{Output, escaped},
    restore_args::RestoreOptions,
};
use ntv_core::{Context, Error};
use serde_json::json;
use std::path::Path;

pub fn preview(cwd: &Path, options: &RestoreOptions, json_mode: bool) -> ntv_core::Result<u8> {
    let (r, _guard) = ntv_core::selective_preview(cwd, &options.state, &options.paths)?;
    let mut lines = Vec::new();
    for c in &r.changes {
        lines.push(format!(
            "{}: {}{}",
            c.kind,
            escaped(&c.path),
            permission_change(c)
        ));
        if let Some(patch) = &c.patch {
            // A permission-only change has an empty patch: say so instead.
            if patch.lines().any(|l| l.starts_with("@@")) {
                lines.extend(patch.lines().map(crate::output::shown_line));
            } else if c.kind == "changed" {
                lines.push("(same content)".into());
            }
        } else if let Some(reason) = &c.manual_reason {
            lines.push(reason.clone());
        }
    }
    if !r.preserved_unsaved.is_empty() {
        lines.push(format!(
            "{} unsaved edit(s) to these files will be saved in history first. Other unsaved work stays as it is.",
            r.preserved_unsaved.len()
        ));
    }
    if r.changes.is_empty() {
        lines.push("These files already match that save.".into());
    }
    lines.push(
        "To apply: repeat without --preview. For the exact plan token (for --plan), use --json with --preview."
            .into(),
    );
    let o = Output::done(serde_json::to_value(r)?, lines.join("\n"));
    crate::output::print(&o.receipt("restore"), &o.text, None, json_mode)
}

pub fn run(c: &mut Context, options: &RestoreOptions) -> ntv_core::Result<Output> {
    if options.in_place {
        // No plan only when finishing an interrupted request (core checks).
        let result =
            c.restore_selected_with(&options.state, &options.paths, options.plan.as_deref())?;
        Ok(Output::done(
            json!({"changed":result.changed,"in_place":true}),
            if result.changed == 0 {
                "These files already match that save; no files were changed (the request is recorded).".into()
            } else {
                format!(
                    "Restored {} file change(s). Other files were left as they were.\nTo reverse it: ntv undo",
                    result.changed
                )
            },
        ))
    } else {
        let to = options
            .to
            .as_ref()
            .ok_or_else(|| Error::Message("supply --to".into()))?;
        c.publish_paths("restore", Some(&options.state), to, &options.paths)?;
        Ok(Output::done(
            json!({"destination":to}),
            "Copied the save into the new directory. Files saved before 0.4.2 may not keep their executable flag.",
        ))
    }
}

/// The permission change shown after a file in a restore preview: the
/// recorded modes when both are known and differ (0.8.2), otherwise the
/// executable flag.
pub fn permission_change(c: &ntv_core::ContentChange) -> String {
    match (&c.before_mode, &c.after_mode) {
        (Some(a), Some(b)) if a != b => format!(" (permissions {a} → {b})"),
        (Some(_), Some(_)) => String::new(),
        _ => executable_change(c.before_executable, c.after_executable),
    }
}

fn executable_change(before: Option<bool>, after: Option<bool>) -> String {
    if before == after {
        return String::new();
    }
    let label = |v| match v {
        Some(true) => "executable",
        Some(false) => "not executable",
        None => "absent",
    };
    format!(" ({} → {})", label(before), label(after))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(before: Option<&str>, after: Option<&str>) -> ntv_core::ContentChange {
        ntv_core::ContentChange {
            path: "app".into(),
            kind: "changed".into(),
            patch: None,
            manual_reason: None,
            before_executable: Some(false),
            after_executable: Some(false),
            before_mode: before.map(str::to_owned),
            after_mode: after.map(str::to_owned),
        }
    }

    #[test]
    fn a_mode_only_change_is_shown() {
        assert_eq!(
            permission_change(&change(Some("0600"), Some("0644"))),
            " (permissions 0600 → 0644)"
        );
        assert_eq!(permission_change(&change(Some("0644"), Some("0644"))), "");
        // Older saves without recorded modes fall back to the executable flag.
        assert_eq!(permission_change(&change(None, Some("0644"))), "");
    }

    #[test]
    fn permission_changes_are_plain_and_only_when_changed() {
        assert_eq!(executable_change(Some(false), Some(false)), "");
        assert_eq!(
            executable_change(Some(false), Some(true)),
            " (not executable → executable)"
        );
        assert_eq!(
            executable_change(None, Some(true)),
            " (absent → executable)"
        );
    }
}
