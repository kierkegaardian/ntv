//! Git only receives a private, sanitized metadata copy and private work directory.
use crate::{Error, Result};
use std::{
    io::{Read, Write},
    path::Path,
    process::{ChildStdout, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) const OUTPUT_LIMIT: u64 = 32 * 1024 * 1024;

fn command(root: &Path) -> Command {
    let mut c = Command::new("/usr/bin/git");
    c.current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C")
        .env("XDG_CONFIG_HOME", root.join("work"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--no-pager")
        .arg("--no-optional-locks")
        .arg("--git-dir")
        .arg(root.join("metadata"))
        .arg("--work-tree")
        .arg(root.join("work"))
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "protocol.allow=never",
        ])
        .stderr(Stdio::null());
    c
}

fn execute<T: Send + 'static>(
    root: &Path,
    args: &[&str],
    input: Vec<u8>,
    allowed: &[i32],
    read: impl FnOnce(ChildStdout) -> Result<T> + Send + 'static,
) -> Result<T> {
    if input.len() as u64 > OUTPUT_LIMIT {
        return Err(Error::Message("Git inventory input limit exceeded".into()));
    }
    let mut child = command(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let started = Instant::now();
    let mut stdin = child.stdin.take().ok_or(Error::Unavailable)?;
    let stdout = child.stdout.take().ok_or(Error::Unavailable)?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let result = read(stdout);
        // A timeout may already have dropped the receiver; the join owns result.
        let _ = tx.send(());
        result
    });
    let mut completed = rx.recv_timeout(Duration::from_secs(30)).is_ok();
    if !completed && child.try_wait()?.is_none() {
        child.kill()?;
    }
    // Once the reader returns/overflows, closing stdout ends any remaining writer.
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(30) {
            completed = false;
            child.kill()?;
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let written = writer
        .join()
        .map_err(|_| Error::Message("Git input worker failed".into()))?;
    let output = reader
        .join()
        .map_err(|_| Error::Message("Git output worker failed".into()))?;
    if !completed {
        return Err(Error::Message(
            "Git inspection exceeded its 30-second deadline".into(),
        ));
    }
    let output = output?;
    if !status.code().is_some_and(|code| allowed.contains(&code)) {
        return Err(Error::Integrity(
            "Git inspection failed; metadata is incomplete or unsupported".into(),
        ));
    }
    written?;
    Ok(output)
}

pub(super) fn run(root: &Path, args: &[&str], input: Vec<u8>, allowed: &[i32]) -> Result<Vec<u8>> {
    execute(root, args, input, allowed, |stdout| {
        let mut output = Vec::new();
        stdout.take(OUTPUT_LIMIT + 1).read_to_end(&mut output)?;
        if output.len() as u64 > OUTPUT_LIMIT {
            return Err(Error::Message("Git inventory output limit exceeded".into()));
        }
        Ok(output)
    })
}

pub(super) fn object_id(id: &str) -> Result<()> {
    if ![40, 64].contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Integrity("invalid Git object identity".into()));
    }
    Ok(())
}

/// Raw bytes only: no attributes, clean filters, text conversion or checkout.
pub(super) fn blob_hash(root: &Path, id: &str, expected_size: u64) -> Result<String> {
    object_id(id)?;
    if expected_size > super::adopt_preview::PREVIEW_FILE_LIMIT {
        return Err(Error::Message(
            "Git saved-content file limit exceeded".into(),
        ));
    }
    execute(
        root,
        &["cat-file", "blob", id],
        vec![],
        &[0],
        move |mut output| {
            let mut hasher = blake3::Hasher::new();
            let mut size = 0;
            let mut buffer = [0; 65536];
            loop {
                let n = output.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                if size > expected_size {
                    return Err(Error::Integrity("Git blob size mismatch".into()));
                }
                hasher.update(&buffer[..n]);
            }
            if size != expected_size {
                return Err(Error::Integrity("Git blob size mismatch".into()));
            }
            Ok(hasher.finalize().to_hex().to_string())
        },
    )
}
