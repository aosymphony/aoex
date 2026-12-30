//! A TOOL RUNS AS ITS COMMAND: `aoex <family> <words> <flags>` through the
//! dispatcher (aliases, suites, the layered settings, on-demand install —
//! everything a typed command gets), as a child with no terminal, its
//! output captured and handed back. The family's router checks the caller
//! again (the S4 question) — over HTTP with the request's session and the
//! access check ENFORCING (a network caller never gets the warn mode).

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

/// The most output handed back (per stream).
pub const MAX_OUTPUT: usize = 512 * 1024;

/// Whose call it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    /// The server's own process (stdio): its environment as it is.
    Inherit,
    /// The request's session (HTTP): it alone, and the check enforcing.
    Token(String),
}

/// What a run gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// THE DISPATCHER: `AO_AOEX_BIN`, else `aoex` beside this binary, else `aoex` on PATH.
pub fn aoex_bin() -> PathBuf {
    if let Some(b) = std::env::var_os("AO_AOEX_BIN").filter(|b| !b.is_empty()) {
        return PathBuf::from(b);
    }
    if let Some(b) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("aoex"))).filter(|b| b.is_file()) {
        return b;
    }
    PathBuf::from("aoex")
}

fn cut(mut s: String) -> String {
    if s.len() > MAX_OUTPUT {
        let mut at = MAX_OUTPUT;
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        s.truncate(at);
        s.push_str("\n… (cut: more than 512 KiB)\n");
    }
    s
}

/// The command line handed to the dispatcher: the family, then the call;
/// a dry run with `--dry-run true` as its one dry-run flag.
pub fn argv(family: &str, call: &[String], dry_run: bool) -> Vec<String> {
    let mut a = vec![family.to_string()];
    if dry_run {
        a.extend(command_spec::dry_run::ensure_on(call));
    } else {
        a.extend(call.iter().cloned());
    }
    a
}

/// The processes of a run, ended when this goes.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(p) = self.0 {
            fndn_prim::call::end_group(p);
        }
    }
}

/// RUN IT.
pub async fn run(family: &str, call: &[String], dry_run: bool, session: &Session, timeout: Duration) -> Outcome {
    let mut c = tokio::process::Command::new(aoex_bin());
    c.args(argv(family, call, dry_run)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // an assistant reads the answer: the agent mode (JSON where a command has it)
    c.env("AO_MODE", "agent");
    if dry_run {
        // THE LATCH (command_spec::dry_run): nothing under it runs for real
        c.env(command_spec::dry_run::LATCH_ENV, "1");
    } else {
        c.env_remove(command_spec::dry_run::LATCH_ENV);
    }
    if let Session::Token(t) = session {
        c.env("AO_SESSION", t).env("AO_SESSION_FILE", command_spec::rest::auth::NO_SESSION_FILE).env("AO_ACCESS_CLI", "enforce");
        for k in ["AO_SERVICE_ACCOUNT", "AO_SERVICE_KEY", "AO_SERVICE_KEY_FILE"] {
            c.env_remove(k);
        }
    }
    // a group of its own: the limit, and a caller that goes, end the command with
    // all it started, not the dispatcher alone
    c.process_group(0);
    let child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return Outcome { code: 127, stdout: String::new(), stderr: format!("{}: {e}", aoex_bin().display()), timed_out: false },
    };
    let mut group = Group(child.id());
    let came = tokio::time::timeout(timeout, child.wait_with_output()).await;
    if matches!(came, Ok(Ok(_))) {
        // it ended by itself: its number may be another's by now
        group.0 = None;
    }
    match came {
        Ok(Ok(o)) => Outcome {
            code: o.status.code().unwrap_or(1),
            stdout: cut(String::from_utf8_lossy(&o.stdout).into_owned()),
            stderr: cut(String::from_utf8_lossy(&o.stderr).into_owned()),
            timed_out: false,
        },
        Ok(Err(e)) => Outcome { code: 1, stdout: String::new(), stderr: e.to_string(), timed_out: false },
        // its group is ended with `group`
        Err(_) => Outcome { code: 124, stdout: String::new(), stderr: format!("stopped after {} s (aoex.mcp.timeout)", timeout.as_secs()), timed_out: true },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn a_dry_run_carries_one_dry_run_flag() {
        assert_eq!(argv("obsv", &s(&["delete", "rule", "--rule", "r"]), false), s(&["obsv", "delete", "rule", "--rule", "r"]));
        assert_eq!(argv("obsv", &s(&["delete", "rule", "--rule", "r"]), true), s(&["obsv", "delete", "rule", "--rule", "r", "--dry-run", "true"]));
        assert_eq!(argv("obsv", &s(&["apply", "rule", "--dry-run", "false"]), true), s(&["obsv", "apply", "rule", "--dry-run", "true"]));
    }

    #[test]
    fn the_limit_ends_what_the_command_started() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (bin, pid) = (d.path().join("aoex"), d.path().join("pid"));
        std::fs::write(&bin, format!("#!/bin/sh\nsleep 60 &\necho $! > {}\nwait\n", pid.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("AO_AOEX_BIN", &bin);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let o = rt.block_on(run("demo", &s(&["show"]), false, &Session::Inherit, Duration::from_secs(1)));
        std::env::remove_var("AO_AOEX_BIN");
        assert!(o.timed_out);
        let p = std::fs::read_to_string(&pid).unwrap();
        let start = std::time::Instant::now();
        let ended = || std::fs::read_to_string(format!("/proc/{}/stat", p.trim())).map_or(true, |t| t.contains(") Z"));
        while !ended() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ended(), "the sleep outlived the call that was \"stopped\"");
    }

    #[test]
    fn long_output_is_cut() {
        let long = "é".repeat(MAX_OUTPUT);
        let c = cut(long);
        assert!(c.len() < MAX_OUTPUT + 64 && c.ends_with("KiB)\n"));
    }
}
