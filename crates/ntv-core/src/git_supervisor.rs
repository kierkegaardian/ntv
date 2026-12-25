//! Linux lifetime-pipe supervision. The post-fork path uses only libc syscalls.
use crate::Result;
use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::CommandExt,
    process::{Child, Command},
};
pub(crate) struct OwnedChild {
    pub child: Child,
    lifetime: Option<OwnedFd>,
}
impl OwnedChild {
    pub fn cancel(&mut self) {
        self.lifetime.take();
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        self.cancel();
        let _ = self.child.wait();
    }
}
pub(crate) fn spawn(mut command: Command) -> Result<OwnedChild> {
    let mut pipe = [-1; 2];
    if unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let read = unsafe { OwnedFd::from_raw_fd(pipe[0]) };
    let write = unsafe { OwnedFd::from_raw_fd(pipe[1]) };
    let read_fd = read.as_raw_fd();
    let write_fd = write.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            libc::umask(0o077);
            if libc::setpgid(0, 0) != 0
                || libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(write_fd);
            let pid = libc::fork();
            if pid < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if pid == 0 {
                libc::close(read_fd);
                if libc::setpgid(0, 0) != 0 {
                    libc::_exit(125);
                }
                return Ok(());
            }
            // Establish the child's group in both processes, before watching EOF.
            if libc::setpgid(pid, pid) != 0 {
                let errno = *libc::__errno_location();
                if errno != libc::EACCES && errno != libc::ESRCH {
                    libc::kill(pid, libc::SIGKILL);
                    libc::waitpid(pid, std::ptr::null_mut(), 0);
                    libc::_exit(125);
                }
            }
            supervise(pid, read_fd);
        });
    }
    let child = command.spawn()?;
    drop(read);
    Ok(OwnedChild {
        child,
        lifetime: Some(write),
    })
}
// No allocations, Rust destructors, mutexes or std I/O on this post-fork path.
unsafe fn supervise(pid: i32, lifetime: i32) -> ! {
    unsafe {
        libc::close(0);
        libc::close(1);
        libc::close(2);
        let left = if lifetime > 3 {
            libc::syscall(libc::SYS_close_range, 3u32, (lifetime - 1) as u32, 0u32)
        } else {
            0
        };
        let right = libc::syscall(libc::SYS_close_range, (lifetime + 1) as u32, u32::MAX, 0u32);
        let mut failed = (lifetime > 3 && left < 0) || right < 0;
        let mut cancelled = false;
        loop {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            if libc::waitid(
                libc::P_PID,
                pid as u32,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) != 0
            {
                failed = true;
                break;
            }
            if info.si_pid() == pid {
                break;
            }
            let mut p = libc::pollfd {
                fd: lifetime,
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            };
            let result = libc::poll(&mut p, 1, 5);
            if result < 0 && *libc::__errno_location() != libc::EINTR {
                failed = true;
                break;
            }
            if p.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                cancelled = true;
                break;
            }
            if failed {
                break;
            }
        }
        // Leader stays unreaped until this kill, preventing PID/PGID reuse.
        if libc::kill(-pid, libc::SIGKILL) != 0 && *libc::__errno_location() != libc::ESRCH {
            failed = true;
        }
        let mut status = None;
        let pause = libc::timespec {
            tv_sec: 0,
            tv_nsec: 5_000_000,
        };
        for _ in 0..400 {
            loop {
                let mut value = 0;
                let reaped = libc::waitpid(-1, &mut value, libc::WNOHANG);
                if reaped == pid {
                    status = Some(value);
                }
                if reaped > 0 {
                    continue;
                }
                if reaped < 0 {
                    let errno = *libc::__errno_location();
                    if errno == libc::EINTR {
                        continue;
                    }
                    if errno == libc::ECHILD {
                        libc::_exit(if failed {
                            125
                        } else if cancelled {
                            124
                        } else {
                            match status {
                                Some(s) if libc::WIFEXITED(s) => libc::WEXITSTATUS(s),
                                _ => 125,
                            }
                        });
                    }
                    failed = true;
                }
                break;
            }
            libc::nanosleep(&pause, std::ptr::null_mut());
        }
        // Escaped/daemonized descendants are unsupported and cannot report success.
        libc::_exit(125);
    }
}
