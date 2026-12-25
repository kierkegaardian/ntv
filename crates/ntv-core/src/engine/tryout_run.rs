//! Running a command on the files of a try-out folder.
use super::tryout::Tryout;
use super::*;
use std::ffi::OsStr;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus, Stdio};

/// Lines of the command's own output that are kept.
const TAIL: usize = 20;
const TAIL_BYTES: u64 = 16 * 1024;

/// How a command ended.
#[derive(Debug, Clone)]
pub struct Tried {
    pub works: bool,
    /// `exit 101`, for people.
    pub ending: String,
    /// The last lines it wrote, as it wrote them.
    pub output: String,
}

fn ending(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit {code}"),
        (None, Some(signal)) => format!("stopped by signal {signal}"),
        _ => "stopped".into(),
    }
}

impl Tryout {
    /// Runs `command` in the folder. `on` says which files are there, for an
    /// error: a command that cannot be run tells nothing about them.
    pub fn run<S: AsRef<OsStr>>(&mut self, command: &[S], on: &str) -> Result<Tried> {
        let tried = self.run_here(command, on);
        self.take_back()?;
        tried
    }

    /// The private files the command had, as far as they are text of a size
    /// that people write.
    fn lent_texts(&self) -> Vec<String> {
        const MOST: u64 = 1024 * 1024;
        let text = |path: &String| {
            let mut bytes = Vec::new();
            // The command may have changed its copy.
            let path = self.root.join(path);
            let file = path.is_file().then(|| fs::File::open(path))?.ok()?;
            file.take(MOST).read_to_end(&mut bytes).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        };
        self.lent().iter().filter_map(text).collect()
    }

    fn run_here<S: AsRef<OsStr>>(&self, command: &[S], on: &str) -> Result<Tried> {
        let (program, args) = command.split_first().ok_or(Error::Unavailable)?;
        let mut log = self.log()?;
        let signals = super::tryout_signals::Passed::begin();
        let mut child = Command::new(program)
            .args(args)
            .current_dir(&self.directory)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .spawn()
            .map_err(|e| {
                // A path such as ./check.sh is looked for among the saved files.
                let program = Path::new(program.as_ref());
                let inside = program.components().count() > 1 && program.is_relative();
                let hint = match inside {
                    true => {
                        ". It has to be in that save; to use one that is not, give its full path"
                    }
                    false => "",
                };
                let program = program.to_string_lossy();
                Error::Message(format!("cannot run {program} on {on}: {e}{hint}"))
            })?;
        signals.to(child.id());
        let (status, stopped) = signals.wait(&mut child)?;
        drop(signals);
        let size = log.seek(SeekFrom::End(0))?;
        let from = size.saturating_sub(TAIL_BYTES);
        log.seek(SeekFrom::Start(from))?;
        let mut end = Vec::new();
        log.read_to_end(&mut end)?;
        let end = String::from_utf8_lossy(&end);
        // Half a line could have half a password.
        let end = match end.split_once('\n') {
            Some((_, whole)) if from > 0 => whole,
            _ => &end,
        };
        let mut texts = self.lent_texts();
        texts.push(crate::secrets::in_environment(env::vars_os()));
        let end = crate::secrets::hide(end.to_owned(), &texts);
        let lines: Vec<_> = end.lines().collect();
        let output = lines[lines.len().saturating_sub(TAIL)..].join("\n");
        // The shell's way of saying that there was nothing to run, and a
        // person's of stopping it: neither tells anything about the files.
        if matches!(status.code(), Some(126 | 127))
            || stopped && !status.success()
            || matches!(status.signal(), Some(libc::SIGINT | libc::SIGTERM))
        {
            let ending = ending(status);
            return Err(Error::Message(format!(
                "the command could not be tried on {on} ({ending}): {output}"
            )));
        }
        Ok(Tried {
            works: status.success(),
            ending: ending(status),
            output,
        })
    }
}
