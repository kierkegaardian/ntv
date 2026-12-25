use ntv_core::{Error, Result};
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Execute exactly the checked bytes, sealed against concurrent file modification.
pub fn interface(bytes: &[u8]) -> Result<Value> {
    crate::package::elf(bytes)?;
    let fd = unsafe {
        libc::memfd_create(
            c"ntv-checked".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(bytes)?;
    if unsafe {
        libc::fcntl(
            fd,
            libc::F_ADD_SEALS,
            libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    let mut child = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .args(["--json", "interface"])
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Message("missing inspection output".into()))?;
    let reader = std::thread::spawn(move || {
        let mut result = Vec::new();
        stdout
            .take(1024 * 1024)
            .read_to_end(&mut result)
            .map(|_| result)
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            child.kill()?;
            child.wait()?;
            let _ = reader.join();
            return Err(Error::Message("release inspection timed out".into()));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let bytes = reader
        .join()
        .map_err(|_| Error::Message("inspection reader failed".into()))??;
    if !status.success() {
        return Err(Error::Integrity("release inspection failed".into()));
    }
    let value: Value = serde_json::from_slice(&bytes)?;
    let info = &value["data"];
    if value["schema_version"] != 1
        || value["outcome"] != "completed"
        || info["interface_version"] != 1
        || info["build"]["profile"] != "release"
        || info["build"]["development_fault_hooks"] != false
        || info["build"]["target"] != "x86_64-unknown-linux-gnu"
    {
        return Err(Error::Integrity(
            "requires a supported release with fault hooks disabled".into(),
        ));
    }
    Ok(info.clone())
}
