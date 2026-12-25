//! Ctrl-C, and being asked to stop, ends the command that NTV runs and not
//! NTV itself: it still has to put away the private files it lent.
use std::sync::atomic::{AtomicI32, Ordering};

static CHILD: AtomicI32 = AtomicI32::new(0);
static CAME: AtomicI32 = AtomicI32::new(0);

const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

extern "C" fn pass_on(signal: libc::c_int) {
    CAME.store(signal, Ordering::SeqCst);
    let child = CHILD.load(Ordering::SeqCst);
    if child > 0 {
        // SAFETY: kill takes two numbers and may be called in a handler. The
        // child has not been waited for, so the number is still its own.
        unsafe { libc::kill(child, signal) };
    }
}

/// While this lives, signals go to the child. One at a time in a process.
pub(super) struct Passed {
    before: Vec<(libc::c_int, libc::sigaction)>,
}

impl Passed {
    pub fn begin() -> Self {
        CAME.store(0, Ordering::SeqCst);
        let mut before = Vec::new();
        for signal in SIGNALS {
            // SAFETY: both structures are plain data, valid for the call, and
            // the handler uses only atomics and kill.
            unsafe {
                let mut old: libc::sigaction = std::mem::zeroed();
                libc::sigaction(signal, std::ptr::null(), &raw mut old);
                // One that is ignored (nohup) stays so, here and in the child.
                if old.sa_sigaction == libc::SIG_IGN {
                    continue;
                }
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = pass_on as extern "C" fn(libc::c_int) as libc::sighandler_t;
                new.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&raw mut new.sa_mask);
                if libc::sigaction(signal, &raw const new, std::ptr::null_mut()) == 0 {
                    before.push((signal, old));
                }
            }
        }
        Self { before }
    }

    pub fn to(&self, child: u32) {
        CHILD.store(child.cast_signed(), Ordering::SeqCst);
        // It came before there was a child.
        let came = CAME.load(Ordering::SeqCst);
        if came != 0 {
            pass_on(came);
        }
    }

    /// How the child ended, and whether a signal came. Its number is
    /// forgotten here before the system can give it to another process.
    pub fn wait(
        &self,
        child: &mut std::process::Child,
    ) -> std::io::Result<(std::process::ExitStatus, bool)> {
        // WNOWAIT: it has ended, and its number is still taken.
        // SAFETY: the structure is plain data and valid for the call.
        let ended = unsafe {
            let mut about: libc::siginfo_t = std::mem::zeroed();
            loop {
                let options = libc::WEXITED | libc::WNOWAIT;
                if libc::waitid(libc::P_PID, child.id(), &raw mut about, options) == 0 {
                    break Ok(());
                }
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    break Err(error);
                }
            }
        };
        CHILD.store(0, Ordering::SeqCst);
        ended?;
        Ok((child.wait()?, CAME.load(Ordering::SeqCst) != 0))
    }
}

impl Drop for Passed {
    fn drop(&mut self) {
        CHILD.store(0, Ordering::SeqCst);
        for (signal, old) in &self.before {
            // SAFETY: this is what was in place before.
            unsafe { libc::sigaction(*signal, &raw const *old, std::ptr::null_mut()) };
        }
    }
}
