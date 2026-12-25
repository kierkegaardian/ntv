//! Where a project is synced, and the three things done there: name the
//! newest file, read one, add one. Everything runs as a small POSIX shell
//! script, over SSH for another computer or directly for a mounted folder,
//! so both take the same path.
use super::place_scripts::{ADD, FLUSH, FOLLOWS, LATEST};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};

/// `HOST:FOLDER` over SSH, or an absolute folder on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncPlace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    folder: String,
    /// Run instead of `ssh HOST`: a program that takes the remote command as
    /// its one argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<String>,
}

/// The newest file in the folder: its number and the checksum it ends with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Latest {
    pub number: u64,
    pub digest: String,
}

impl SyncPlace {
    /// `text` as typed; a relative folder on this computer is taken from
    /// `cwd`, one on a host from its home folder.
    pub fn parse(text: &str, program: Option<&str>, cwd: &Path) -> Result<Self> {
        let bad = |why: &str| Err(Error::Message(format!("cannot sync with `{text}`: {why}")));
        if text.chars().any(char::is_control) {
            return bad("the name has control characters");
        }
        let (host, folder) = match text.split_once(':') {
            Some((host, folder)) if !host.contains('/') => (Some(host), folder),
            _ => (None, text),
        };
        if let Some(host) = host
            && (host.is_empty()
                || host.starts_with('-')
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b)))
        {
            return bad("write it as HOST:FOLDER, for example server:ntv-sync/my-project");
        }
        if host.is_none() && program.is_some() {
            return bad("--ssh goes with HOST:FOLDER");
        }
        if program.is_some_and(|p| {
            p.is_empty() || p.starts_with('-') || p.chars().any(|c| c.is_control() || c == ' ')
        }) {
            return bad("--ssh takes the name of one program, without options");
        }
        // A name alone is looked up when it runs; a path means the same
        // program from every folder of the project.
        let program = match program {
            Some(path) if path.contains('/') => {
                let path = Path::new(path);
                let folder = crate::setup_paths::resolved(cwd, path.parent().unwrap_or(path));
                let full = path.file_name().map(|name| folder.join(name));
                match full.as_ref().and_then(|full| full.to_str()) {
                    Some(full) => Some(full.to_owned()),
                    None => return bad("--ssh does not name a program"),
                }
            }
            name => name.map(str::to_owned),
        };
        let folder = folder.strip_prefix("~/").unwrap_or(folder);
        let folder = match folder.trim_end_matches('/') {
            "" | "~" => return bad("name a folder to keep this project in"),
            folder => folder,
        };
        let folder = if host.is_none() {
            let path = crate::setup_paths::resolved(cwd, Path::new(folder));
            match path.to_str() {
                Some(path) => path.to_owned(),
                None => return bad("the folder name is not plain text"),
            }
        } else {
            folder.to_owned()
        };
        Ok(Self {
            host: host.map(str::to_owned),
            folder,
            program,
        })
    }

    /// The folder in it that keeps the team's conversation and check. NTV
    /// before 0.11.0 looks at numbered files only, so it is not in their way.
    pub(crate) fn team(&self) -> Self {
        Self {
            folder: format!("{}/team", self.folder),
            ..self.clone()
        }
    }

    /// As shown to people.
    pub fn label(&self) -> String {
        match &self.host {
            Some(host) => format!("{host}:{}", self.folder),
            None => self.folder.clone(),
        }
    }

    /// A folder on this computer may not be inside what it is a copy of.
    pub(crate) fn require_outside(&self, protected: &[&Path]) -> Result<()> {
        if self.host.is_some() {
            return Ok(());
        }
        // The folder may not exist yet: the part that does is resolved.
        let real = crate::setup_paths::resolved(Path::new("/"), Path::new(&self.folder));
        let project = |a: &Path| std::fs::symlink_metadata(a.join(".ntv")).is_ok();
        if real.ancestors().any(project)
            || protected
                .iter()
                .map(|p| crate::setup_paths::resolved(Path::new("/"), p))
                .any(|p| real.starts_with(&p) || p.starts_with(&real))
        {
            return Err(Error::Message(
                "choose a folder outside NTV projects, agent work and NTV's history".into(),
            ));
        }
        Ok(())
    }

    /// `known` is the checksum of the newest file already accepted. Any other
    /// one is first made sure to be on disk there: whoever added it may have
    /// been told that it might not be.
    pub(crate) fn latest(&self, known: Option<&str>) -> Result<Option<Latest>> {
        let known = known.filter(|d| crate::trees::digest_ok(d)).unwrap_or("");
        let script = LATEST.replace("@FLUSH@", FLUSH).replace("@KNOWN@", known);
        let answer = self.ask(&script, None)?;
        if answer == "empty" {
            return Ok(None);
        }
        let mut words = answer.split(' ').map(str::to_owned);
        let mut number = || words.next()?.parse::<u64>().ok();
        let (newest, count) = (number(), number());
        let digest = words.next().filter(|d| crate::trees::digest_ok(d));
        match (newest, count, digest) {
            (Some(number), Some(count), Some(digest)) if number == count => {
                Ok(Some(Latest { number, digest }))
            }
            (Some(_), Some(_), Some(_)) => {
                Err(Error::SyncDamaged("some of its files are gone".into()))
            }
            _ => Err(Error::SyncDamaged("its newest file is cut short".into())),
        }
    }

    /// Copies file `number` into `into`.
    pub(crate) fn read(&self, number: u64, into: &File) -> Result<()> {
        let script = format!("cat \"$d/{}\"", name(number));
        self.run(&script, Stdio::null(), Stdio::from(into.try_clone()?))
            .map(|_| ())
    }

    /// Adds `file` (positioned at its start, `size` bytes) as `number`,
    /// after the file that ends with the checksum `previous`. `false`: the
    /// folder changed since it was read, for example because another
    /// computer added that number first.
    pub(crate) fn add(
        &self,
        number: u64,
        previous: Option<&str>,
        file: &File,
        size: u64,
    ) -> Result<bool> {
        let follows = match previous {
            Some(digest) if crate::trees::digest_ok(digest) && number > 1 => FOLLOWS
                .replace("@PREVIOUS@", &name(number - 1))
                .replace("@DIGEST@", digest),
            None if number == 1 => String::new(),
            _ => return Err(Error::Integrity("sync file does not follow another".into())),
        };
        let script = ADD
            .replace("@FLUSH@", FLUSH)
            .replace("@FOLLOWS@", &follows)
            .replace("@NAME@", &name(number))
            .replace("@SIZE@", &size.to_string())
            .replace("@TEMP@", &uuid::Uuid::new_v4().to_string());
        match self.ask(&script, Some(file))?.as_str() {
            "stored" => Ok(true),
            "taken" | "changed" => Ok(false),
            _ => Err(self.failed("it gave an unexpected answer")),
        }
    }

    /// Runs `script` and returns the rest of its `ntv-sync ` line; anything
    /// else on standard output (a login message) is not an answer.
    fn ask(&self, script: &str, input: Option<&File>) -> Result<String> {
        let input = match input {
            Some(file) => Stdio::from(file.try_clone()?),
            None => Stdio::null(),
        };
        let output = self.run(script, input, Stdio::piped())?;
        String::from_utf8_lossy(&output)
            .lines()
            .find_map(|line| line.strip_prefix("ntv-sync ").map(str::to_owned))
            .ok_or_else(|| self.failed("it gave no answer"))
    }

    fn run(&self, script: &str, input: Stdio, output: Stdio) -> Result<Vec<u8>> {
        // A relative folder starts with `./`, so no name is read as an option.
        let folder = if self.folder.starts_with('/') {
            self.folder.clone()
        } else {
            format!("./{}", self.folder)
        };
        let script = format!("umask 077\nd={}\n{script}\n", quoted(&folder));
        let mut command = match (&self.host, &self.program) {
            (None, _) => {
                let mut c = Command::new("sh");
                c.args(["-c", &script]);
                c
            }
            (Some(_), Some(program)) => {
                let mut c = Command::new(program);
                c.arg(format!("sh -c {}", quoted(&script)));
                c
            }
            (Some(host), None) => {
                let mut c = Command::new("ssh");
                c.args(["-T", "-o", "ConnectTimeout=15"]);
                c.args(["-o", "ServerAliveInterval=15", "--", host]);
                c.arg(format!("sh -c {}", quoted(&script)));
                c
            }
        };
        let result = command
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|child| child.wait_with_output())
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    let program = command.get_program().to_string_lossy();
                    self.failed(&format!("{program} cannot be run here: {e}"))
                }
                // Nothing the other computer could help with.
                _ => e.into(),
            })?;
        if !result.status.success() {
            let said = String::from_utf8_lossy(&result.stderr);
            let last = said.trim().lines().last().unwrap_or("it gave no reason");
            return Err(self.failed(last));
        }
        Ok(result.stdout)
    }

    fn failed(&self, why: &str) -> Error {
        let why: String = why.chars().filter(|c| !c.is_control()).take(300).collect();
        Error::SyncPlace(self.label(), why)
    }
}

fn name(number: u64) -> String {
    format!("{number:08}.ntvsync")
}

/// One single-quoted POSIX shell word.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
