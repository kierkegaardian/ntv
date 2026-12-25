//! `ntv work run --mcp`: the unconfined NTV process serves MCP tools for
//! that one work while its command runs, on a socket in the run's private
//! TMPDIR, to processes of that run only (mcp_channel.rs). Every call runs in the work
//! directory with discovery pinned to the work's own view, so its authority
//! is exactly the work's; other work names are refused. Calls run one at a
//! time; when the command has ended NTV closes the broker (waiting for a
//! call in progress) before it checks or saves the work.
use crate::dispatch::Scope;
use crate::mcp::Executor;
use crate::mcp_tools::Tool;
use crate::mcp_wire::RateLimit;
use serde_json::{Map, Value};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// Connections served at once; more are closed at once.
const MAX_CONNECTIONS: usize = 8;

struct Gate {
    open: bool,
    /// The work's `.ntv` as NTV last left it; a call finding anything else
    /// is refused (the command changed the link).
    locator: Vec<u8>,
    /// Set if the link could not be derived after a call: every later call
    /// is refused and the run cannot save through any link.
    poisoned: bool,
    calls: usize,
    connections: usize,
}

struct Shared {
    name: String,
    directory: PathBuf,
    view: uuid::Uuid,
    store: PathBuf,
    /// Set first when the run ends: a call still waiting for the gate is
    /// refused even if it gets the gate before `finish` does.
    closing: AtomicBool,
    limit: Mutex<RateLimit>,
    gate: Mutex<Gate>,
    /// Connection sockets (to wake them at the end) and their threads.
    connections: Mutex<Vec<(UnixStream, JoinHandle<()>)>>,
}

pub struct Broker {
    shared: Arc<Shared>,
    socket: Arc<UnixListener>,
    listener: Option<JoinHandle<()>>,
}

pub struct Served {
    pub locator: Vec<u8>,
    pub poisoned: bool,
    pub calls: usize,
    pub connections: usize,
}

impl Broker {
    /// Serve `socket` for the work `name` in `directory`.
    pub fn start(
        socket: UnixListener,
        name: &str,
        directory: PathBuf,
        view: uuid::Uuid,
        store: PathBuf,
        locator: Vec<u8>,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            name: name.to_owned(),
            directory,
            view,
            store,
            closing: AtomicBool::new(false),
            limit: Mutex::new(RateLimit::new(Instant::now())),
            gate: Mutex::new(Gate {
                open: true,
                locator,
                poisoned: false,
                calls: 0,
                connections: 0,
            }),
            connections: Mutex::new(Vec::new()),
        });
        let socket = Arc::new(socket);
        let (s, l) = (Arc::clone(&shared), Arc::clone(&socket));
        let listener = std::thread::Builder::new()
            .name("ntv-mcp-broker".into())
            .spawn(move || listen(&s, &l))?;
        Ok(Self {
            shared,
            socket,
            listener: Some(listener),
        })
    }

    /// Stop serving: no call starts after this returns, one in progress
    /// finishes first, and every connection is closed.
    pub fn finish(mut self) -> Served {
        self.shared.closing.store(true, Ordering::SeqCst);
        #[cfg(debug_assertions)]
        test_finish_delay();
        let (locator, poisoned, calls, count) = {
            let mut gate = lock(&self.shared.gate);
            gate.open = false;
            (
                gate.locator.clone(),
                gate.poisoned,
                gate.calls,
                gate.connections,
            )
        };
        ntv_core::mcp_channel::shut_down(self.socket.as_raw_fd());
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        let connections = std::mem::take(&mut *lock(&self.shared.connections));
        for (stream, _) in &connections {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        for (_, thread) in connections {
            let _ = thread.join();
        }
        Served {
            locator,
            poisoned,
            calls,
            connections: count,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn listen(shared: &Arc<Shared>, socket: &UnixListener) {
    loop {
        let stream = match socket.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return, // shut down by `finish`
        };
        if !lock(&shared.gate).open {
            return;
        }
        // Only a live process of this run; anyone else is closed unanswered.
        if !ntv_core::mcp_channel::peer_in_run(stream.as_raw_fd()) {
            continue;
        }
        let mut connections = lock(&shared.connections);
        connections.retain(|(_, thread)| !thread.is_finished());
        if connections.len() >= MAX_CONNECTIONS {
            continue; // dropping `stream` refuses the connection
        }
        let (Ok(reader), Ok(writer), Ok(kept)) =
            (stream.try_clone(), stream.try_clone(), stream.try_clone())
        else {
            continue;
        };
        let s = Arc::clone(shared);
        let thread = std::thread::Builder::new()
            .name("ntv-mcp-connection".into())
            .spawn(move || {
                let reader = std::io::BufReader::new(reader);
                let _ = crate::mcp::serve(reader, &writer, &BrokerCalls(&s));
                // The broker keeps a copy to wake it at the end; the relay
                // must still see this connection end now.
                let _ = writer.shutdown(std::net::Shutdown::Both);
            });
        if let Ok(thread) = thread {
            connections.push((kept, thread));
            lock(&shared.gate).connections += 1;
        }
        drop(stream);
    }
}

struct BrokerCalls<'a>(&'a Shared);

impl Executor for BrokerCalls<'_> {
    fn admit(&self) -> bool {
        lock(&self.0.limit).admit(Instant::now())
    }
    fn call(&self, tool: &'static Tool, args: &Map<String, Value>, client: Option<&str>) -> String {
        let shared = self.0;
        let parsed = crate::mcp_args::command(tool, args, Some(&shared.name))
            .map(|c| crate::mcp_review::labelled(c, client))
            .and_then(|c| Ok((c, crate::mcp_args::flags(args)?)));
        let (command, flags) = match parsed {
            Ok(parsed) => parsed,
            Err(message) => return crate::mcp_call::invalid(tool, &message).to_string(),
        };
        let mut gate = lock(&shared.gate);
        if !gate.open || shared.closing.load(Ordering::SeqCst) {
            return crate::mcp_call::refused(
                tool,
                "UNAVAILABLE",
                "the run has ended; its MCP tools are closed",
                "nothing more can be done through this connection",
            )
            .to_string();
        }
        let link = &shared.directory;
        if gate.poisoned || read_link(link).as_deref() != Some(gate.locator.as_slice()) {
            return crate::mcp_call::refused(
                tool,
                "INVALID_BINDING",
                "the work directory's .ntv link changed during the run",
                "do not edit .ntv; the run cannot save through a changed link",
            )
            .to_string();
        }
        gate.calls += 1;
        #[cfg(debug_assertions)]
        test_delay();
        let scope = Scope {
            cwd: Some(shared.directory.clone()),
            pin: Some(shared.view),
            link: Some(gate.locator.clone()),
        };
        let reply = crate::mcp_call::run(tool, command, flags, &scope);
        // A save moves the link's version. Expect exactly what NTV writes for
        // this view now, from the store's records (never from the file the
        // run can write). If that cannot be read, nothing can be trusted:
        // later calls and the end-of-run save are refused.
        let expected = ntv_core::mcp_channel::expected_link(&shared.store, shared.view);
        #[cfg(debug_assertions)]
        let expected = match std::env::var_os("NTV_TEST_MCP_LINK_FAIL") {
            Some(_) => Err(ntv_core::Error::Unavailable),
            None => expected,
        };
        match expected {
            Ok(expected) => gate.locator = expected,
            Err(_) => gate.poisoned = true,
        }
        reply
    }
}

/// Test hook (debug builds): wait this long between setting the closing
/// flag and waiting for the call in progress, so a queued call provably gets
/// its turn first (and must be refused by the flag).
#[cfg(debug_assertions)]
fn test_finish_delay() {
    if let Some(ms) = std::env::var("NTV_TEST_MCP_FINISH_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// Test hook (debug builds): hold each call this long inside the broker.
#[cfg(debug_assertions)]
fn test_delay() {
    if let Some(ms) = std::env::var("NTV_TEST_MCP_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The work's `.ntv` bytes if it is a regular file (never through a link).
fn read_link(directory: &std::path::Path) -> Option<Vec<u8>> {
    ntv_core::mcp_channel::read_link_file(directory)
}
