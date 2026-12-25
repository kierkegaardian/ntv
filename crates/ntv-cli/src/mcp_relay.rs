//! `ntv mcp --connect`: inside `ntv work run --mcp`, forward standard
//! input/output to the run's broker. It opens no project, store or file:
//! it connects to the broker socket beside its own executable (the relay
//! copy NTV put first on PATH) and copies bytes both ways until either side
//! ends.
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

pub fn run() -> u8 {
    match relay() {
        Ok(()) => 0,
        Err(e) => {
            crate::output::tell(&format!("ntv mcp --connect: {e}"));
            1
        }
    }
}

fn relay() -> io::Result<()> {
    let socket = ntv_core::mcp_channel::relay_socket()?;
    let stream = UnixStream::connect(&socket).map_err(|e| {
        io::Error::other(format!(
            "no MCP broker here ({e}); this works only inside `ntv work run --mcp`"
        ))
    })?;
    let mut outbound = stream.try_clone()?;
    // Requests: standard input to NTV; at its end, tell NTV no more come.
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut outbound);
        let _ = outbound.shutdown(std::net::Shutdown::Write);
    });
    // Replies: NTV to standard output, flushed as they arrive.
    let mut inbound = &stream;
    let mut out = io::stdout().lock();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = match inbound.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        out.write_all(&buffer[..n])?;
        out.flush()?;
    }
}
