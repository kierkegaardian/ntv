//! Bounded, isolated Git children. Inputs and raw-object verification stream.
use crate::{Error, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) enum Output {
    Bytes(Vec<u8>),
    Digest(String, u64),
}

pub(crate) fn git(
    root: &Path,
    args: &[&str],
    input: Option<Box<dyn Read + Send>>,
    digest: bool,
) -> Result<Output> {
    let binary = ["/usr/bin/git", "/bin/git"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .ok_or_else(|| Error::Git("system Git is required in /usr/bin or /bin".into()))?;
    let mut c = Command::new(binary);
    c.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "commit.gpgSign=false",
        "-c",
        "gc.auto=0",
        "-c",
        "gc.autoDetach=false",
        "-c",
        "maintenance.auto=false",
    ])
    .args(args)
    .current_dir(root)
    .env_clear()
    .env("PATH", "/usr/bin:/bin")
    .env("LANG", "C")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .env("GIT_ATTR_NOSYSTEM", "1")
    .env("GIT_AUTHOR_NAME", "NTV Export")
    .env("GIT_AUTHOR_EMAIL", "ntv-export@invalid.local")
    .env("GIT_COMMITTER_NAME", "NTV Export")
    .env("GIT_COMMITTER_EMAIL", "ntv-export@invalid.local");
    run(c, input, digest, Duration::from_secs(120))
}

fn run(
    mut command: Command,
    input: Option<Box<dyn Read + Send>>,
    digest: bool,
    timeout: Duration,
) -> Result<Output> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut owned = crate::git_supervisor::spawn(command)?;
    let child = &mut owned.child;
    let mut stdin = child.stdin.take().ok_or(Error::Unavailable)?;
    let stdout = child.stdout.take().ok_or(Error::Unavailable)?;
    let writer = std::thread::spawn(move || -> Result<()> {
        if let Some(mut input) = input {
            std::io::copy(&mut input, &mut stdin)?;
            stdin.flush()?;
        }
        Ok(())
    });
    let reader = std::thread::spawn(move || collect(stdout, digest));
    let deadline = Instant::now() + timeout;
    let mut status = None;
    let timed_out = loop {
        if status.is_none() {
            status = child.try_wait()?;
        }
        if status.is_some() && writer.is_finished() && reader.is_finished() {
            break false;
        }
        if Instant::now() >= deadline {
            break true;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if timed_out {
        owned.cancel();
        owned.child.wait()?;
    }
    let written = writer
        .join()
        .map_err(|_| Error::Git("input worker failed".into()))?;
    let read = reader
        .join()
        .map_err(|_| Error::Git("output worker failed".into()))?;
    if timed_out {
        return Err(Error::GitTimeout);
    }
    if status.is_none_or(|s| !s.success()) {
        return Err(Error::Git(
            "system Git exited unsuccessfully; unpublished output retained".into(),
        ));
    }
    written?;
    read
}

fn collect(mut source: impl Read, digest: bool) -> Result<Output> {
    let mut buffer = [0_u8; 65536];
    let mut hash = blake3::Hasher::new();
    let mut bytes = Vec::new();
    let mut size = 0_u64;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size = size.checked_add(n as u64).ok_or(Error::Unavailable)?;
        if digest {
            hash.update(&buffer[..n]);
        } else {
            if size > 16 * 1024 * 1024 {
                return Err(Error::Git("Git metadata output exceeds its bound".into()));
            }
            bytes.extend_from_slice(&buffer[..n]);
        }
    }
    Ok(if digest {
        Output::Digest(hash.finalize().to_hex().to_string(), size)
    } else {
        Output::Bytes(bytes)
    })
}

#[cfg(test)]
#[path = "git_process_tests.rs"]
mod tests;
