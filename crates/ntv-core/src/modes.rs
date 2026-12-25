//! Full file modes (store format 5): what is recorded, compared and restored.
//!
//! Recorded: `st_mode & 0o7777`. Restored and compared: the tracked bits
//! `mode & 0o755`, so a restore never sets group/other write or
//! setuid/setgid/sticky, and those bits alone never count as a change (they
//! are kept in the record, like a file's ownership is not). Entries without a
//! mode keep the format 4 behaviour: 0600, or 0700 if executable.
use crate::model::ManifestEntry;
use crate::{Error, Result};

/// Bits a restore may ever set, and the bits compared.
pub const RESTORABLE: u32 = 0o755;

/// The mode recorded for a scanned file.
pub fn captured(metadata: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o7777
}

/// The part of a mode NTV restores and compares.
pub fn tracked(mode: u32) -> u32 {
    mode & RESTORABLE
}

/// A recorded mode must be a permission value the owner could read (NTV
/// cannot have captured anything else) and agree with the executable flag.
pub fn validate(entry: &ManifestEntry) -> Result<()> {
    validate_flags(entry.executable, entry.mode)
}

/// `validate` for a file's executable flag and mode.
pub fn validate_flags(executable: Option<bool>, mode: Option<u32>) -> Result<()> {
    if let Some(mode) = mode
        && (mode & !0o7777 != 0 || mode & 0o400 == 0 || executable != Some(mode & 0o111 != 0))
    {
        return Err(Error::Integrity("invalid recorded file mode".into()));
    }
    Ok(())
}

/// The permission bits materialization gives `entry`: never more than it
/// was saved with, never group/other write or special bits.
pub fn install_mode(entry: &ManifestEntry) -> u32 {
    match entry.mode {
        Some(saved) => tracked(saved),
        None => private_mode(entry),
    }
}

/// Format 4 behaviour (entries without a mode, and outputs kept private).
pub fn private_mode(entry: &ManifestEntry) -> u32 {
    if entry.executable.unwrap_or(false) {
        0o700
    } else {
        0o600
    }
}

/// `mode` as it is once the file may run, or no longer may: who can read it
/// stays the same.
pub fn with_flag(mode: u32, executable: bool) -> u32 {
    if executable {
        mode | (mode & 0o444) >> 2
    } else {
        mode & !0o111
    }
}

/// Two recorded images are the same file: bytes, executable flag, and the
/// tracked mode when both record one (a missing mode is older history).
pub fn same_image(a: &ManifestEntry, b: &ManifestEntry) -> bool {
    a.blob == b.blob
        && a.size == b.size
        && a.executable.unwrap_or(false) == b.executable.unwrap_or(false)
        && same_mode(a.mode, b.mode)
}

/// Tracked modes agree, or one side predates recorded modes.
pub fn same_mode(a: Option<u32>, b: Option<u32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => tracked(a) == tracked(b),
        _ => true,
    }
}

/// A file on disk (`actual`, as observed with its mode) holds `image`: same
/// bytes, and the tracked mode (or, for an image without a mode, the
/// executable flag).
pub fn holds(actual: &ManifestEntry, image: &ManifestEntry) -> bool {
    if actual.blob != image.blob || actual.size != image.size {
        return false;
    }
    match actual.mode {
        Some(mode) => mode_holds(mode, image),
        None => actual.executable.unwrap_or(false) == image.executable.unwrap_or(false),
    }
}

/// The permission part of `holds` for a file whose mode is `actual`.
pub fn mode_holds(actual: u32, image: &ManifestEntry) -> bool {
    match image.mode {
        Some(saved) => tracked(actual) == tracked(saved),
        None => (actual & 0o111 != 0) == image.executable.unwrap_or(false),
    }
}

/// Before format 5 no record may carry a mode: retained clients would drop
/// it when they re-serialize the record and then fail its checksum.
pub fn refuse_in_format(format: u32, manifest: &crate::model::Manifest) -> Result<()> {
    if !crate::model::records_modes(format) && manifest.entries.iter().any(|e| e.mode.is_some()) {
        return Err(mode_in_old_format());
    }
    Ok(())
}

/// The same check for any record about to be written to a store: an object
/// with both `blob` and `mode` members is a file entry carrying a mode.
pub fn refuse_json_in_format(format: u32, value: &serde_json::Value) -> Result<()> {
    if crate::model::records_modes(format) {
        return Ok(());
    }
    fn carries(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(o) => {
                (o.contains_key("blob") && o.contains_key("mode")) || o.values().any(carries)
            }
            serde_json::Value::Array(a) => a.iter().any(carries),
            _ => false,
        }
    }
    if carries(value) {
        return Err(mode_in_old_format());
    }
    Ok(())
}

fn mode_in_old_format() -> Error {
    Error::Integrity("a file mode reached a format 4 record".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(mode: Option<u32>, executable: bool) -> ManifestEntry {
        ManifestEntry {
            path: "f".into(),
            blob: "0".repeat(64),
            size: 1,
            executable: Some(executable),
            mode,
        }
    }

    #[test]
    fn restore_never_adds_write_or_special_bits() {
        for (saved, want) in [
            (0o644, 0o644),
            (0o755, 0o755),
            (0o664, 0o644),
            (0o666, 0o644),
            (0o777, 0o755),
            (0o4755, 0o755),
            (0o2755, 0o755),
            (0o1777, 0o755),
            (0o600, 0o600),
            (0o444, 0o444),
            (0o640, 0o640),
            (0o611, 0o611),
        ] {
            let e = entry(Some(saved), saved & 0o111 != 0);
            let got = install_mode(&e);
            assert_eq!(got, want, "saved {saved:o}");
            assert_eq!(got & !saved, 0, "never more permissive than saved");
            let mut on_disk = e.clone();
            on_disk.mode = Some(got);
            on_disk.executable = Some(got & 0o111 != 0);
            assert!(holds(&on_disk, &e), "{saved:o}");
            assert!(
                same_image(&on_disk, &e),
                "restored file is unchanged: {saved:o}"
            );
        }
    }

    #[test]
    fn missing_modes_keep_format_4_behaviour() {
        assert_eq!(install_mode(&entry(None, false)), 0o600);
        assert_eq!(install_mode(&entry(None, true)), 0o700);
        assert!(same_image(&entry(None, false), &entry(Some(0o644), false)));
        assert!(!same_image(
            &entry(Some(0o600), false),
            &entry(Some(0o644), false)
        ));
        assert!(same_image(
            &entry(Some(0o664), false),
            &entry(Some(0o644), false)
        ));
        assert!(!same_image(&entry(None, true), &entry(Some(0o644), false)));
    }

    #[test]
    fn a_changed_flag_keeps_who_can_read() {
        for (mode, runs, still) in [
            (0o644, 0o755, 0o644),
            (0o400, 0o500, 0o400),
            (0o640, 0o750, 0o640),
            (0o755, 0o755, 0o644),
        ] {
            assert_eq!(with_flag(mode, true), runs, "{mode:o}");
            assert_eq!(with_flag(mode, false), still, "{mode:o}");
        }
    }

    #[test]
    fn tracked_changes_are_seen() {
        let saved = entry(Some(0o644), false);
        assert!(holds(&entry(Some(0o664), false), &saved));
        assert!(!holds(&entry(Some(0o444), false), &saved));
        assert!(!holds(&entry(Some(0o600), false), &saved));
        assert!(!holds(&entry(Some(0o640), false), &saved));
        assert!(holds(&entry(Some(0o4644), false), &saved));
    }

    #[test]
    fn recorded_modes_are_validated() {
        assert!(validate(&entry(Some(0o644), false)).is_ok());
        assert!(validate(&entry(Some(0o644), true)).is_err());
        assert!(validate(&entry(Some(0o244), false)).is_err());
        assert!(validate(&entry(Some(0o10644), false)).is_err());
        assert!(validate(&entry(None, true)).is_ok());
    }
}
