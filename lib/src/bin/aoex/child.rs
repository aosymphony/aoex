//! A FAMILY COMMAND RUNS AS AOEX'S CHILD AND DIES WITH IT.
//!
//! `aoex <family> …` starts `aoex-<family>` as a child and waits for it. A
//! signal meant for the call — a scenario's `kill $pid`, a timeout, a
//! parent's death — reaches aoex, so aoex hands it on:
//!
//! * SIGTERM, SIGINT and SIGHUP sent by a process (`kill`, `timeout`) are
//!   forwarded to the child; aoex waits for the child to end and then ends
//!   by the same signal, so its caller sees what it saw before.
//! * The same signals sent by the terminal (Ctrl-C, hang-up) already reach
//!   the whole foreground group, the child included, so they are not sent
//!   twice; aoex waits for the child and ends by the signal when the child
//!   ended by one.
//! * On Linux the child carries PR_SET_PDEATHSIG = SIGTERM: when aoex dies
//!   without a word (SIGKILL), the kernel ends the child.
//!
//! Exit codes are unchanged: the child's code, 1 when it ended by a signal
//! aoex did not receive.

use std::io;
use std::process::{Command, ExitStatus};

/// Start `cmd` as a supervised child and wait for it. A start refused with
/// ETXTBSY ("text file busy") is retried: a plugin file written a moment ago
/// can still be open for writing in a process forked meanwhile — a parallel
/// install, a test harness writing plugins on many threads. The window is
/// microseconds; a busy file past a second is reported as before.
pub fn status(cmd: &mut Command) -> io::Result<ExitStatus> {
    const ETXTBSY: i32 = 26;
    imp::prepare(cmd);
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(ETXTBSY) && tries < 40 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            r => break r?,
        }
    };
    imp::started(child.id());
    let status = child.wait();
    imp::ended(status.as_ref().ok());
    status
}

#[cfg(unix)]
mod imp {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, ExitStatus};
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use std::sync::Once;

    const FORWARDED: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

    /// The running child's pid (0: none).
    static CHILD: AtomicI32 = AtomicI32::new(0);
    /// The signal aoex received while a child ran (0: none).
    static RECEIVED: AtomicI32 = AtomicI32::new(0);
    /// Whether that signal came from a process (and so was forwarded).
    static FROM_PROCESS: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_signal(sig: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
        // si_code <= 0: sent by a process (SI_USER, SI_QUEUE, SI_TKILL);
        // > 0: by the kernel (the terminal's Ctrl-C or hang-up)
        let from_process = info.is_null() || unsafe { (*info).si_code } <= 0;
        RECEIVED.store(sig, Ordering::SeqCst);
        if from_process {
            FROM_PROCESS.store(true, Ordering::SeqCst);
            let pid = CHILD.load(Ordering::SeqCst);
            if pid > 0 {
                unsafe { libc::kill(pid, sig) };
            }
        }
    }

    fn install_handlers() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_signal as *const () as usize;
            sa.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
            libc::sigemptyset(&mut sa.sa_mask);
            for sig in FORWARDED {
                // a signal the caller set to ignored stays ignored (nohup)
                let mut old: libc::sigaction = std::mem::zeroed();
                libc::sigaction(sig, std::ptr::null(), &mut old);
                if old.sa_sigaction != libc::SIG_IGN {
                    libc::sigaction(sig, &sa, std::ptr::null_mut());
                }
            }
        });
    }

    pub fn prepare(cmd: &mut Command) {
        install_handlers();
        #[cfg(target_os = "linux")]
        {
            let parent = unsafe { libc::getpid() };
            // SAFETY: prctl and getppid are async-signal-safe
            unsafe {
                cmd.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong, 0, 0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // aoex died between fork and prctl: do not start orphaned
                    if libc::getppid() != parent {
                        return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                    }
                    Ok(())
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cmd;
    }

    pub fn started(pid: u32) {
        CHILD.store(pid as i32, Ordering::SeqCst);
        // a signal that came between the start and now
        let sig = RECEIVED.load(Ordering::SeqCst);
        if sig != 0 && FROM_PROCESS.load(Ordering::SeqCst) {
            unsafe { libc::kill(pid as i32, sig) };
        }
    }

    pub fn ended(status: Option<&ExitStatus>) {
        CHILD.store(0, Ordering::SeqCst);
        let sig = RECEIVED.load(Ordering::SeqCst);
        if sig == 0 {
            return;
        }
        let child_by_signal = status.is_some_and(|s| s.signal().is_some());
        if FROM_PROCESS.load(Ordering::SeqCst) || child_by_signal {
            // end by the signal aoex received, as before it was supervised
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
        // a terminal signal the child handled: the call goes on
        RECEIVED.store(0, Ordering::SeqCst);
    }
}

#[cfg(not(unix))]
mod imp {
    use std::process::{Command, ExitStatus};
    pub fn prepare(_: &mut Command) {}
    pub fn started(_: u32) {}
    pub fn ended(_: Option<&ExitStatus>) {}
}
