//! A family command dies with aoex: a signal sent to `aoex <family> …` ends
//! the family command too (forwarded), and so does aoex's death by SIGKILL
//! (PR_SET_PDEATHSIG, Linux). Before, the family command lived on with
//! parent 1 — `aoex <fam> <long-running cmd> & kill $!` left it running.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

fn write_script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// `aoex <fam> <args>` with the plugins of `dir`, stdio away from the test.
fn start_aoex(dir: &Path, data: &Path, args: &[&str]) -> Child {
    for _ in 0..40 {
        match Command::new(env!("CARGO_BIN_EXE_aoex"))
            .args(args)
            .env_clear()
            .env("AO_DATA", data)
            .env("AO_ON_DEMAND_ACTIVE", "test")
            .env("AO_MODE", "human")
            .env("AO_PLUGIN_DIR", dir)
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => return c,
            Err(e) if e.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => panic!("spawn aoex: {e}"),
        }
    }
    panic!("aoex: text file busy");
}

/// The pid the plugin wrote to `file`, once it is there.
fn wait_pid(file: &Path) -> i32 {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Ok(s) = fs::read_to_string(file) {
            if let Ok(p) = s.trim().parse() {
                return p;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the plugin never started");
}

/// Whether `pid` still runs (a zombie counts as ended).
fn alive(pid: i32) -> bool {
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'),
        Err(_) => false,
    }
}

fn ends_within(pid: i32, d: Duration) -> bool {
    let until = Instant::now() + d;
    while Instant::now() < until {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn signal(pid: u32, sig: &str) {
    assert!(Command::new("kill").args([sig, &pid.to_string()]).status().unwrap().success());
}

struct Fixture {
    tmp: TempDir,
}

impl Fixture {
    fn new(plugin: &str) -> Self {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("plugins");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(tmp.path().join("data")).unwrap();
        let body = plugin.replace("@DIR@", &tmp.path().display().to_string());
        write_script(&dir.join("aoex-lrun"), &body);
        Fixture { tmp }
    }
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("plugins")
    }
    fn data(&self) -> PathBuf {
        self.tmp.path().join("data")
    }
    fn file(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
}

const SLEEPER: &str = "#!/bin/sh\necho $$ > @DIR@/pid\nexec sleep 300\n";

/// `aoex lrun & kill $!` — the family command ends; aoex ends by SIGTERM
/// as before.
#[test]
fn sigterm_to_aoex_ends_the_family_command() {
    let f = Fixture::new(SLEEPER);
    let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun", "serve"]);
    let pid = wait_pid(&f.file("pid"));
    signal(aoex.id(), "-TERM");
    let st = aoex.wait().unwrap();
    assert_eq!(st.signal(), Some(15), "aoex ends by the signal it got: {st:?}");
    assert!(ends_within(pid, Duration::from_secs(5)), "the family command {pid} outlived aoex");
}

#[test]
fn sighup_and_sigint_from_a_process_are_forwarded() {
    for (sig, num) in [("-HUP", 1), ("-INT", 2)] {
        let f = Fixture::new(SLEEPER);
        let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun", "serve"]);
        let pid = wait_pid(&f.file("pid"));
        signal(aoex.id(), sig);
        let st = aoex.wait().unwrap();
        assert_eq!(st.signal(), Some(num), "{sig}: {st:?}");
        assert!(ends_within(pid, Duration::from_secs(5)), "{sig}: the family command {pid} outlived aoex");
    }
}

/// The family command receives the signal itself (it may clean up), and aoex
/// waits for it to end.
#[test]
fn the_family_command_receives_the_signal_and_aoex_waits() {
    let f = Fixture::new(
        "#!/bin/sh\ntrap 'kill $s; echo cleaned > @DIR@/trapped; exit 0' TERM\necho $$ > @DIR@/pid\nsleep 300 &\ns=$!\nwait\n",
    );
    let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun", "serve"]);
    let pid = wait_pid(&f.file("pid"));
    signal(aoex.id(), "-TERM");
    let st = aoex.wait().unwrap();
    assert_eq!(st.signal(), Some(15), "{st:?}");
    assert_eq!(fs::read_to_string(f.file("trapped")).unwrap_or_default().trim(), "cleaned");
    assert!(!alive(pid));
}

/// aoex killed without a word (SIGKILL): the kernel ends the family command.
#[cfg(target_os = "linux")]
#[test]
fn sigkill_to_aoex_ends_the_family_command() {
    let f = Fixture::new(SLEEPER);
    let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun", "serve"]);
    let pid = wait_pid(&f.file("pid"));
    signal(aoex.id(), "-KILL");
    aoex.wait().unwrap();
    assert!(ends_within(pid, Duration::from_secs(5)), "the family command {pid} outlived aoex");
}

/// A family command that ends by a signal aoex did not get: exit 1, as
/// before.
#[test]
fn a_family_command_ended_by_its_own_signal_exits_1() {
    let f = Fixture::new("#!/bin/sh\nkill -TERM $$\n");
    let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun"]);
    let st = aoex.wait().unwrap();
    assert_eq!(st.code(), Some(1), "{st:?}");
}

/// A family command's exit code passes through.
#[test]
fn the_exit_code_passes_through() {
    let f = Fixture::new("#!/bin/sh\nexit 42\n");
    let mut aoex = start_aoex(&f.dir(), &f.data(), &["lrun"]);
    assert_eq!(aoex.wait().unwrap().code(), Some(42));
}
