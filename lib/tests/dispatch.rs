//! Integration tests for the `aoex` dispatcher.
//!
//! Strategy: for each test, build a tempdir with fake `aoex-*`
//! shell scripts in various positions (env override dir, fake
//! install dir, a dir that will be added to `$PATH`), then spawn
//! the real `aoex` binary with a controlled environment and
//! assert on its stdout / stderr / exit code.
//!
//! Linux/macOS only for now. Windows plugins need to be real `.exe`
//! files (cmd scripts won't satisfy the executable check), and
//! compiling a helper binary per test is overhead we're skipping
//! in Phase 5.0. The library logic is cross-platform; these tests
//! prove the Unix flow end-to-end.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// A scratch AO_DATA for every call (one per test process): env_clear()
/// leaves none, and a family binary the dispatcher runs falls back to the
/// live default /dat/ao.
fn scratch_data() -> &'static Path {
    static D: std::sync::OnceLock<TempDir> = std::sync::OnceLock::new();
    D.get_or_init(|| TempDir::new().unwrap()).path()
}

/// Path to the compiled `aoex` binary. Cargo sets this for us.
fn aoex_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_aoex"))
}

/// Write a minimal executable shell script at `path` that prints
/// its argv (prefixed with an identifier) and exits with the given
/// code. Used as a stand-in for real plugin binaries.
fn write_plugin(path: &Path, marker: &str, exit_code: u8) {
    let body = format!(
        "#!/bin/sh\necho '{marker}' \"$@\"\nexit {exit_code}\n",
    );
    fs::write(path, body).expect("write plugin");
    make_executable(path);
}

/// A COPY OF A BINARY THAT A TEST RUNS, written by a child process
/// (`install`): a copy this process wrote would be open for writing in
/// every child another test's thread forks at that moment, and running it
/// "Text file busy" (see `make_executable`).
fn install_executable(from: &Path, to: &Path) {
    let st = Command::new("install").args(["-m", "755"]).arg(from).arg(to).status().expect("run install");
    assert!(st.success(), "install {} failed", to.display());
}

/// Helper: run `aoex` with a fully controlled env. The test
/// always clears `AO_PLUGIN_DIR` and `PATH` before setting only
/// what the test supplies, so the real host env doesn't leak in.
fn run_aoex(
    args: &[&str],
    plugin_dir: Option<&Path>,
    install_dir: Option<&Path>,
    path_dirs: &[&Path],
) -> std::process::Output {
    let mut cmd = Command::new(aoex_bin());
    cmd.args(args);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    // assert_cmd-style tests capture stdout via a pipe, which AO's
    // agent-mode auto-detection reads as "piped → agent mode → JSON".
    // Our existing text-help assertions expect the prose form, so
    // force human mode explicitly. Tests that want to exercise the
    // JSON path override with AO_MODE=agent / AI_AGENT=1.
    cmd.env("AO_MODE", "human");
    if let Some(p) = plugin_dir {
        cmd.env("AO_PLUGIN_DIR", p);
    }
    // The install-dir override isn't a public env var — the
    // dispatcher reads the hardcoded constant. For tests, we force
    // PATH to contain the install dir so Source::Path catches what
    // Source::Install can't, THEN rely on a separate test for the
    // env-override precedence. A true install-dir test would need
    // a compile-time override hook we haven't built; deferred.
    // So: these tests exercise $AO_PLUGIN_DIR precedence and $PATH
    // fallback; the install-dir precedence is covered by the lib
    // unit tests via `Env::install_dir_override`.
    let _ = install_dir; // documented above
    if !path_dirs.is_empty() {
        let joined: Vec<String> = path_dirs
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        cmd.env("PATH", joined.join(":"));
    }
    run(&mut cmd)
}


/// Run it. Every executable these tests write or copy is made by a child
/// process (`make_executable`, `install_executable`), so none is ever open
/// for writing in this process or in a child forked beside a test: a start
/// refused with "Text file busy" would be a finding, and is not retried.
fn run(cmd: &mut Command) -> std::process::Output {
    cmd.output().unwrap_or_else(|e| panic!("spawn aoex: {e}"))
}

#[test]
fn bare_invocation_prints_help() {
    let out = run_aoex(&[], None, None, &[]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("aoex"));
    // The new help layout groups plugins by maturity — SHIPPED,
    // PLANNED, RESERVED — instead of listing a flat "WELL-KNOWN
    // PLUGINS" table. The customer-facing signal about which
    // plugins are usable today is now an explicit heading.
    assert!(stdout.contains("SHIPPED"));
    assert!(stdout.contains("RESERVED"));
    assert!(stdout.contains("disc"));  // still listed (under Planned)
    assert!(stdout.contains("prg"));  // still listed (under Reserved)
}

#[test]
fn version_flag_prints_version() {
    let out = run_aoex(&["--version"], None, None, &[]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("aoex "),
        "expected 'aoex <version>' line, got {stdout:?}",
    );
    // the release of the checkout it was built from (its cohort tag, how
    // far past it, -dirty), not the crate's 1.0.0 — the fleet's one rule;
    // an AO_RELEASE given to the build (a packager's word, the release gate's
    // AO_RELEASE=v1.x.y) is said as given
    let given = std::env::var("AO_RELEASE").ok().filter(|s| !s.trim().is_empty());
    let release = given.unwrap_or_else(|| command_spec::release::describe(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), env!("CARGO_PKG_VERSION")));
    assert_eq!(stdout.trim(), format!("aoex {release}"));
}

#[test]
fn missing_plugin_exits_127() {
    let out = run_aoex(&["nonexistent"], None, None, &[]);
    assert_eq!(out.status.code(), Some(127));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("plugin not found"));
    assert!(stderr.contains("aoex-nonexistent"));
}

#[test]
fn env_dir_plugin_wins_and_args_pass_through() {
    let tmp = TempDir::new().unwrap();
    let plugin = tmp.path().join("aoex-foo");
    write_plugin(&plugin, "from-env", 0);

    let out = run_aoex(
        &["foo", "bar", "baz", "--qux"],
        Some(tmp.path()),
        None,
        &[],
    );

    assert!(out.status.success(), "exit = {:?}", out.status.code());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "from-env bar baz --qux");
}

#[test]
fn plugin_exit_code_propagates() {
    let tmp = TempDir::new().unwrap();
    let plugin = tmp.path().join("aoex-foo");
    write_plugin(&plugin, "marker", 42);

    let out = run_aoex(&["foo"], Some(tmp.path()), None, &[]);
    assert_eq!(out.status.code(), Some(42));
}

#[test]
fn path_fallback_finds_plugin_when_env_unset() {
    let tmp = TempDir::new().unwrap();
    let plugin = tmp.path().join("aoex-foo");
    write_plugin(&plugin, "from-path", 0);

    let out = run_aoex(&["foo", "hi"], None, None, &[tmp.path()]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "from-path hi");
}

#[test]
fn env_dir_beats_path_when_both_have_the_plugin() {
    let env_dir = TempDir::new().unwrap();
    let path_dir = TempDir::new().unwrap();
    write_plugin(&env_dir.path().join("aoex-foo"), "winner-env", 0);
    write_plugin(&path_dir.path().join("aoex-foo"), "loser-path", 0);

    let out = run_aoex(
        &["foo"],
        Some(env_dir.path()),
        None,
        &[path_dir.path()],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "winner-env");
}

#[test]
fn plugin_list_enumerates_binaries_across_sources() {
    let env_dir = TempDir::new().unwrap();
    let path_dir = TempDir::new().unwrap();
    write_plugin(&env_dir.path().join("aoex-alpha"), "a", 0);
    write_plugin(&path_dir.path().join("aoex-beta"), "b", 0);
    // A plugin in PATH that shadows one in env — only env-source
    // should win in the output.
    write_plugin(&env_dir.path().join("aoex-gamma"), "g-env", 0);
    write_plugin(&path_dir.path().join("aoex-gamma"), "g-path", 0);

    // Isolate the aoex binary so its `self_dir` doesn't pick up
    // the 20+ aoex-* sibling binaries cargo builds into
    // target/debug. Without this, the kubectl-style "look next to
    // me" fallback enumerates every workspace plugin and the
    // assertion that exactly 3 plugins were found fails.
    // Hard-link (not copy) to avoid `ExecutableFileBusy` (ETXTBSY)
    // race when other tests in this binary spawn the same source
    // binary concurrently.
    let isolated = TempDir::new().unwrap();
    let aoex_copy = isolated.path().join("aoex");
    // Hard-link to dodge the ETXTBSY race; but fall back to copy when the
    // temp dir is on a different filesystem than the build tree (hard links
    // can't cross devices). A copy is a separate inode, so no busy race.
    if let Err(e) = fs::hard_link(aoex_bin(), &aoex_copy) {
        if e.kind() == std::io::ErrorKind::CrossesDevices {
            install_executable(&aoex_bin(), &aoex_copy);
        } else {
            panic!("hard-link aoex: {e}");
        }
    }

    let out = run_aoex_at(
        &aoex_copy,
        &["list", "plugins"],
        Some(env_dir.path()),
        None,
        &[path_dir.path()],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);

    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 plugins, got {lines:?}");

    // Each line: `<short>\t<source>\t<abspath>`
    let names_and_sources: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| {
            let mut parts = l.split('\t');
            (parts.next().unwrap(), parts.next().unwrap())
        })
        .collect();
    assert!(names_and_sources.contains(&("alpha", "env")));
    assert!(names_and_sources.contains(&("beta", "path")));
    // Gamma resolved via env, not shadowed by path copy.
    assert!(names_and_sources.contains(&("gamma", "env")));
}

/// Like `run_aoex` but invokes a specific aoex binary path,
/// useful for tests that need an isolated `self_dir` (no sibling
/// `aoex-*` plugins next to the running binary).
fn run_aoex_at(
    aoex_path: &Path,
    args: &[&str],
    plugin_dir: Option<&Path>,
    install_dir: Option<&Path>,
    path_dirs: &[&Path],
) -> std::process::Output {
    let mut cmd = Command::new(aoex_path);
    cmd.args(args);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    cmd.env("AO_MODE", "human");
    if let Some(p) = plugin_dir {
        cmd.env("AO_PLUGIN_DIR", p);
    }
    let _ = install_dir;
    if !path_dirs.is_empty() {
        let joined: Vec<String> = path_dirs
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        cmd.env("PATH", joined.join(":"));
    }
    run(&mut cmd)
}

#[test]
fn plugin_path_resolves_without_execing() {
    let tmp = TempDir::new().unwrap();
    let plugin_path = tmp.path().join("aoex-foo");
    // Note: write a plugin that would fail if actually run — proof
    // that `aoex plugin path` does not exec it.
    write_plugin(&plugin_path, "should-not-run", 99);

    let out = run_aoex(
        &["plugin", "path", "foo"],
        Some(tmp.path()),
        None,
        &[],
    );
    assert!(out.status.success(), "exit = {:?}", out.status.code());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), plugin_path.display().to_string());
}

#[test]
fn plugin_path_for_missing_plugin_is_127() {
    let out = run_aoex(&["plugin", "path", "nope"], None, None, &[]);
    assert_eq!(out.status.code(), Some(127));
}

#[test]
fn non_executable_file_is_not_a_plugin() {
    let tmp = TempDir::new().unwrap();
    let not_exec = tmp.path().join("aoex-foo");
    fs::write(&not_exec, "#!/bin/sh\necho nope\n").unwrap();
    // Deliberately leave without execute bit.

    let out = run_aoex(&["foo"], Some(tmp.path()), None, &[]);
    assert_eq!(out.status.code(), Some(127));
}

#[test]
fn elapsed_flag_prints_timing_to_stderr() {
    let tmp = TempDir::new().unwrap();
    write_plugin(&tmp.path().join("aoex-foo"), "ok", 0);

    let out = run_aoex(&["--elapsed", "foo"], Some(tmp.path()), None, &[]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("elapsed"),
        "expected 'elapsed' in stderr, got {stderr:?}",
    );
}

// ═══════════════════════════════════════════════════════════════════
// Agent-mode JSON help
// ═══════════════════════════════════════════════════════════════════

/// Same as run_aoex but in agent mode, ASKED for: help is JSON only when the
/// caller asks (`AO_MODE=agent`, `--agent`, `--output json` — base
/// cli-common `wants_json_help`); an agent-framework variable such as
/// AI_AGENT alone keeps help text.
fn run_aoex_agent(
    args: &[&str],
    plugin_dir: Option<&Path>,
    path_dirs: &[&Path],
) -> std::process::Output {
    let mut cmd = Command::new(aoex_bin());
    cmd.args(args);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    cmd.env("AI_AGENT", "1");
    cmd.env("AO_MODE", "agent");
    if let Some(p) = plugin_dir {
        cmd.env("AO_PLUGIN_DIR", p);
    }
    if !path_dirs.is_empty() {
        let joined: Vec<String> = path_dirs
            .iter().map(|p| p.to_string_lossy().into_owned()).collect();
        cmd.env("PATH", joined.join(":"));
    }
    run(&mut cmd)
}

#[test]
fn help_in_agent_mode_emits_valid_json() {
    let out = run_aoex_agent(&[], None, &[]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let _parsed: serde_json::Value = serde_json::from_str(&stdout)
        .expect("stdout should be valid JSON");
}

#[test]
fn json_help_reports_installed_plugins() {
    let tmp = TempDir::new().unwrap();
    write_plugin(&tmp.path().join("aoex-obsv"), "ok", 0);
    write_plugin(&tmp.path().join("aoex-mftr"), "ok", 0);

    let out = run_aoex_agent(&["--help"], Some(tmp.path()), &[]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout).unwrap();

    let installed = parsed["installed_plugins"]
        .as_array().expect("installed_plugins array");
    let names: Vec<&str> = installed.iter()
        .filter_map(|p| p["name"].as_str()).collect();
    assert!(names.contains(&"obsv"), "expected obsv in {names:?}");
    assert!(names.contains(&"mftr"), "expected mftr in {names:?}");
}

#[test]
fn json_help_describes_plugin_subcommand_tree() {
    let out = run_aoex_agent(&[], None, &[]);
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    // Dispatcher's own command tree is present
    assert!(parsed["commands"][""].is_object());
    assert!(parsed["commands"]["list"].is_object());
    assert!(parsed["commands"]["list.plugins"].is_object());
    assert!(parsed["commands"]["plugin"].is_object());
    assert!(parsed["commands"]["plugin.path"].is_object());
    // --elapsed flag is documented
    let root_flags = parsed["commands"][""]["flags"]
        .as_array().expect("root flags");
    assert!(root_flags.iter().any(|f| f["name"] == "elapsed"));
}

#[test]
fn json_help_includes_well_known_plugins_with_install_status() {
    let tmp = TempDir::new().unwrap();
    write_plugin(&tmp.path().join("aoex-mftr"), "ok", 0);

    let out = run_aoex_agent(&["--help"], Some(tmp.path()), &[]);
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    let well_known = parsed["well_known_plugins"]
        .as_array().expect("well_known_plugins array");

    let mftr = well_known.iter().find(|p| p["short"] == "mftr")
        .expect("mftr in well-known plugins");
    assert_eq!(mftr["installed"], true);
}

#[test]
fn json_help_includes_maturity_per_plugin() {
    let out = run_aoex_agent(&[], None, &[]);
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    let well_known = parsed["well_known_plugins"].as_array().unwrap();

    // Every plugin entry carries a maturity tier.
    for p in well_known {
        let maturity = p["maturity"].as_str()
            .unwrap_or_else(|| panic!("missing maturity on {:?}", p));
        assert!(matches!(maturity, "shipped" | "planned" | "reserved"),
            "unexpected maturity {maturity} on plugin {:?}", p["short"]);
    }

    // Concrete commitments customers rely on:
    let find = |short: &str| well_known.iter()
        .find(|p| p["short"] == short)
        .unwrap_or_else(|| panic!("short {short:?} not in JSON help"));
    assert_eq!(find("obsv")["maturity"], "shipped");
    assert_eq!(find("mftr")["maturity"], "shipped");
    assert_eq!(find("wfen")["maturity"], "shipped");
    assert_eq!(find("prot")["maturity"], "shipped");
    assert_eq!(find("disc")["maturity"], "shipped");
    assert_eq!(find("migr")["maturity"], "shipped");
    assert_eq!(find("rec")["maturity"], "reserved");
    assert_eq!(find("prg")["maturity"], "reserved");
}

#[test]
fn json_help_carries_search_order_metadata() {
    let out = run_aoex_agent(&[], None, &[]);
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    let search = parsed["search_order"].as_array().expect("search_order array");
    assert_eq!(search.len(), 3);
    assert_eq!(search[0]["source"], "env");
    assert_eq!(search[1]["source"], "install");
    assert_eq!(search[2]["source"], "path");
}

// ═══════════════════════════════════════════════════════════════════
// End-to-end — dispatch to real aoex-obsv and aoex-mftr binaries
// ═══════════════════════════════════════════════════════════════════

/// Locate a sibling cargo-built binary from the aoex target dir.
/// Cargo puts `aoex-obsv`, `aoex-mftr`, etc. in the same target dir
/// as our `aoex` test binary, so the parent of CARGO_BIN_EXE_aoex
/// contains them.
fn sibling_bin(name: &str) -> Option<PathBuf> {
    let me = aoex_bin();
    let parent = me.parent()?;
    let candidate = parent.join(name);
    if candidate.exists() { return Some(candidate); }
    // a target that holds this repository alone: the gate's program folder
    let named = PathBuf::from(std::env::var_os("AO_PLUGIN_DIR")?).join(name);
    if named.exists() { Some(named) } else { None }
}

#[test]
fn dispatcher_can_invoke_real_aoex_obsv() {
    // Locate the real aoex-obsv binary in the same target dir.
    let obsv = match sibling_bin("aoex-obsv") {
        Some(p) => p,
        None => {
            eprintln!("aoex-obsv not built alongside aoex; skipping");
            return;
        }
    };
    // Place it in a tempdir as AO_PLUGIN_DIR.
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("aoex-obsv");
    install_executable(&obsv, &dest);

    // Ask the real aoex-obsv binary via the dispatcher for its help schema.
    let mut cmd = Command::new(aoex_bin());
    cmd.args(["obsv", "--help"]);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    cmd.env("AI_AGENT", "1");
    // help is JSON only when asked for (base cli-common wants_json_help)
    cmd.env("AO_MODE", "agent");
    cmd.env("AO_PLUGIN_DIR", tmp.path());
    let out = cmd.output().expect("spawn");

    assert!(out.status.success(),
        "aoex obsv --help failed: stderr={:?}",
        String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)
        .expect("aoex-obsv should emit JSON help in agent mode");
    assert_eq!(parsed["name"], "aoex-obsv");
}

#[test]
fn dispatcher_can_invoke_real_aoex_mftr() {
    let mftr = match sibling_bin("aoex-mftr") {
        Some(p) => p,
        None => {
            eprintln!("aoex-mftr not built alongside aoex; skipping");
            return;
        }
    };
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("aoex-mftr");
    install_executable(&mftr, &dest);

    let mut cmd = Command::new(aoex_bin());
    cmd.args(["mftr", "--help"]);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    cmd.env("AI_AGENT", "1");
    // help is JSON only when asked for (base cli-common wants_json_help)
    cmd.env("AO_MODE", "agent");
    cmd.env("AO_PLUGIN_DIR", tmp.path());
    let out = cmd.output().expect("spawn");

    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)
        .expect("aoex-mftr should emit JSON help in agent mode");
    assert_eq!(parsed["name"], "aoex-mftr");
}

#[test]
fn exit_code_from_plugin_is_forwarded() {
    let tmp = TempDir::new().unwrap();
    write_plugin(&tmp.path().join("aoex-fail"), "boom", 7);
    let out = run_aoex(&["fail"], Some(tmp.path()), None, &[]);
    assert_eq!(out.status.code(), Some(7),
        "expected dispatcher to forward exit 7 from plugin");
}

/// D17 (user-ruled 2026-10-19): `aoex <family> prvd …` reaches aoex-prvd
/// as `aoex-prvd <family> …` — the family's own binary is not called.
#[test]
fn the_family_prvd_form_reaches_aoex_prvd() {
    let tmp = TempDir::new().unwrap();
    write_plugin(&tmp.path().join("aoex-prvd"), "prvd", 0);
    write_plugin(&tmp.path().join("aoex-wfen"), "wfen", 0);
    let a = run_aoex(&["wfen", "prvd", "list", "--point", "wfen.runner"], Some(tmp.path()), None, &[]);
    assert!(a.status.success(), "exit = {:?}", a.status.code());
    assert_eq!(String::from_utf8_lossy(&a.stdout).trim(), "prvd wfen list --point wfen.runner");
    let b = run_aoex(&["prvd", "wfen", "list", "--point", "wfen.runner"], Some(tmp.path()), None, &[]);
    assert_eq!(a.stdout, b.stdout, "both forms are one command");
    let c = run_aoex(&["ao-wfen", "prvd"], Some(tmp.path()), None, &[]);
    assert_eq!(String::from_utf8_lossy(&c.stdout).trim(), "prvd wfen");
    // a family verb that is not prvd still goes to the family
    let d = run_aoex(&["wfen", "list"], Some(tmp.path()), None, &[]);
    assert_eq!(String::from_utf8_lossy(&d.stdout).trim(), "wfen list");
    // a family named like a prvd verb: refused, usage
    let e = run_aoex(&["check", "prvd"], Some(tmp.path()), None, &[]);
    assert_eq!(e.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&e.stderr).contains("is a prvd verb"));
}

/// THE ESTATE VERBS (user-ruled 2026-10-20): `aoex install --family <family> …`
/// runs the sdlc family's `install` card through the workflow engine with
/// FAMILY=<family>; `aoex install --family ao` is refused; an unknown family is
/// refused naming the known ones.
fn run_estate(args: &[&str], plugins: &Path, ao_home: &Path) -> std::process::Output {
    run_estate_as_of(args, plugins, ao_home, None)
}

/// [`run_estate`] judged as the release `as_of` (AO_FORMER_AS_OF: from
/// v1.1.71 on a former form is refused).
fn run_estate_as_of(args: &[&str], plugins: &Path, ao_home: &Path, as_of: Option<&str>) -> std::process::Output {
    let mut cmd = Command::new(aoex_bin());
    cmd.args(args);
    cmd.env_clear();
    // judged as the release before the refusal unless the test names another
    cmd.env("AO_FORMER_AS_OF", as_of.unwrap_or("1.1.70"));
    cmd.env("AO_DATA", scratch_data());
    // no on-demand install from a test of something else (it would ask the
    // install module of whatever aoex-sdlc is next to the binary)
    cmd.env("AO_ON_DEMAND_ACTIVE", "test");
    cmd.env("AO_MODE", "human");
    cmd.env("AO_PLUGIN_DIR", plugins);
    cmd.env("AO_HOME", ao_home);
    run(&mut cmd)
}

fn estate_plane(tmp: &Path) -> (PathBuf, PathBuf) {
    let plugins = tmp.join("plugins");
    let home = tmp.join("home");
    let base = home.join("sdlc/specs/run/wf/base");
    fs::create_dir_all(&plugins).unwrap();
    fs::create_dir_all(&base).unwrap();
    fs::create_dir_all(home.join("ao")).unwrap();
    for v in ["install", "uninstall", "update", "verify", "rebuild", "build"] {
        fs::write(base.join(format!("{v}.yaml")), format!("name: {v}\n")).unwrap();
    }
    fs::write(
        home.join("ao/REPOS.toml"),
        "[repo.ao-ao]\noffering = \"product\"\n[repo.ao-prot]\noffering = \"product\"\n\
         [repo.ao-base]\nposition = [\"embedded\"]\n[repo.ao-gone]\nretired = true\n",
    )
    .unwrap();
    write_plugin(&plugins.join("aoex-wfen"), "wfen", 0);
    write_plugin(&plugins.join("aoex-prot"), "prot", 0);
    // the install gate admits (a stand-in for the install module)
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\nexit 0\n");
    (plugins, home)
}

fn write_script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    make_executable(path);
}

/// A copy of the aoex binary alone in a directory of its own. The resolver
/// also looks NEXT TO the running binary (kubectl-style), and in a shared
/// target directory every family's aoex-<x> sits beside aoex — a test of a
/// family that is not installed must not find one there.
fn lone_aoex(dir: &Path) -> PathBuf {
    let bin = dir.join("lone-bin");
    fs::create_dir_all(&bin).unwrap();
    let dest = bin.join("aoex");
    if !dest.exists() {
        install_executable(&aoex_bin(), &dest);
    }
    dest
}

/// ON-DEMAND INSTALL (2026-10-31): a family with no command is handed to the
/// install module (`aoex-sdlc install on-demand --family <family>`); on 0 the command
/// runs, unchanged; on 3 the call stops with 3; on 127 it is "plugin not found".
fn run_plain(args: &[&str], plugins: &Path) -> std::process::Output {
    let mut cmd = Command::new(lone_aoex(plugins.parent().unwrap_or(plugins)));
    cmd.args(args);
    cmd.env_clear();
    cmd.env("AO_DATA", scratch_data());
    cmd.env("AO_MODE", "human");
    cmd.env("AO_PLUGIN_DIR", plugins);
    cmd.env("AO_HOME", plugins.join("no-home"));
    run(&mut cmd)
}

#[test]
fn a_family_not_installed_is_installed_on_demand_and_the_call_goes_on() {
    let tmp = TempDir::new().unwrap();
    let plugins = tmp.path().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    // the module "installs" prot by writing its command, which echoes its args
    write_script(
        &plugins.join("aoex-sdlc"),
        &format!(
            "#!/bin/sh\n[ \"$1 $2 $3\" = \"install on-demand --family\" ] || exit 9\ncase \"$4\" in\n prot) printf '#!/bin/sh\\necho prot-ran \"$@\"\\n' > {p}/aoex-prot; chmod +x {p}/aoex-prot; exit 0 ;;\n eamp) echo refused >&2; exit 3 ;;\n *) exit 127 ;;\nesac\n",
            p = plugins.display()
        ),
    );
    let a = run_plain(&["prot", "--help", "x"], &plugins);
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    assert_eq!(String::from_utf8_lossy(&a.stdout).trim(), "prot-ran --help x", "the command line is unchanged");
    let b = run_plain(&["eamp", "list"], &plugins);
    assert_eq!(b.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&b.stderr).contains("refused"));
    let c = run_plain(&["nosuch"], &plugins);
    assert_eq!(c.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&c.stderr).contains("plugin not found: aoex-nosuch"));
}

#[test]
fn the_install_gate_refuses_before_the_engine_runs() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\n[ \"$1 $2 $3 $4 $5\" = \"check admission --quiet true --family\" ] && echo \"refused $6\" >&2 && exit 3\nexit 9\n");
    let a = run_estate(&["install", "--family", "prot"], &plugins, &home);
    assert_eq!(a.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&a.stderr).contains("refused prot"));
    assert!(a.stdout.is_empty(), "the engine is not called");
    // an install module from before the gate was `check admission` answers by its earlier name
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\n[ \"$1 $2 $3 $4 $5\" = \"install admit --quiet true --family\" ] && echo \"refused earlier $6\" >&2 && exit 3\nexit 2\n");
    let b = run_estate(&["install", "--family", "prot"], &plugins, &home);
    assert_eq!(b.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&b.stderr).contains("refused earlier prot"));
    assert!(b.stdout.is_empty(), "the engine is not called");
}

#[test]
fn families_and_licence_reach_the_install_module() {
    let tmp = TempDir::new().unwrap();
    let plugins = tmp.path().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\necho \"module $*\"\n");
    let a = run_plain(&["families", "available", "--class", "suite"], &plugins);
    assert_eq!(String::from_utf8_lossy(&a.stdout).trim(), "module families available --class suite");
    let b = run_plain(&["licence", "show"], &plugins);
    assert_eq!(String::from_utf8_lossy(&b.stdout).trim(), "module licence show");
}

#[test]
fn the_estate_verb_runs_the_sdlc_card_through_the_engine() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    let card = home.join("sdlc/specs/run/wf/base/install.yaml");
    let a = run_estate(&["install", "--family", "prot"], &plugins, &home);
    assert!(a.status.success(), "exit = {:?} {}", a.status.code(), String::from_utf8_lossy(&a.stderr));
    assert_eq!(
        String::from_utf8_lossy(&a.stdout).trim(),
        format!("wfen workflow run --file {} --param FAMILY=prot --param DEPLOY_CATEGORY=host", card.display())
    );
    assert!(!String::from_utf8_lossy(&a.stderr).contains("old form"), "today's form has no note: {}", String::from_utf8_lossy(&a.stderr));
    // the category and its component; ao-<family> is accepted
    let b = run_estate(&["verify", "--family", "ao-prot", "--category", "host", "--component", "all"], &plugins, &home);
    assert!(String::from_utf8_lossy(&b.stdout).contains("verify.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host all"));
    // the driver's options come last and are handed on
    let c = run_estate(&["update", "--family", "prot", "--category", "host", "--release", "v1.1.65"], &plugins, &home);
    assert!(String::from_utf8_lossy(&c.stdout).contains("update.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host --release v1.1.65"));
}

/// AN INSTALLATION FROM PACKAGES: `install` and `update` are one call of the platform's packages.py, no engine between;
/// an installation from git stays with the estate card. On a server without AO the program is beside the binary.
#[test]
fn an_installation_from_packages_calls_the_package_program() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    let program = "import sys; print('packages', *sys.argv[1:]); sys.exit(7 if 'v7' in sys.argv else 0)\n";
    let out = |a: &std::process::Output| String::from_utf8_lossy(&a.stdout).trim().to_string();
    let err = |a: &std::process::Output| String::from_utf8_lossy(&a.stderr).to_string();
    let all = ["update", "--all", "true", "--release", "v1.1.91"];
    let h = home.display();
    fs::create_dir_all(home.join("ao/deploy/host")).unwrap();
    fs::write(home.join("ao/deploy/host/packages.py"), program).unwrap();
    // from git: the card, as before
    fs::write(home.join("ao/.install-stamp"), "commit=abc\nrelease=v1.1.90\n").unwrap();
    assert!(out(&run_estate(&all, &plugins, &home)).contains("update.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=--release v1.1.91"));
    assert!(out(&run_estate(&["install", "--family", "prot"], &plugins, &home)).contains("install.yaml --param FAMILY=prot"));
    // from git, and the call that changes the way
    let way = run_estate(&["update", "--all", "true", "--release", "v1.1.91", "--install-from", "package", "--repository", "/disk"], &plugins, &home);
    assert_eq!(out(&way), format!("packages update --home {h} --release v1.1.91 --repository /disk"));
    // from packages
    fs::write(home.join("ao/.install-stamp"), "commit=abc\nrelease=v1.1.90\nfrom=package\n").unwrap();
    assert_eq!(out(&run_estate(&all, &plugins, &home)), format!("packages update --home {h} --release v1.1.91"));
    assert_eq!(out(&run_estate(&["update", "--family", "prot", "--release", "v1.1.91"], &plugins, &home)), format!("packages update --home {h} --family prot --release v1.1.91"));
    for form in [&["install", "--family", "prot"][..], &["prot", "install"], &["install", "prot"]] {
        assert_eq!(out(&run_estate(form, &plugins, &home)), format!("packages install --home {h} --family prot"), "{form:?}");
    }
    assert_eq!(run_estate(&["update", "--all", "true", "--release", "v7"], &plugins, &home).status.code(), Some(7), "its exit code is the call's");
    let back = run_estate(&["update", "--all", "true", "--release", "v1.1.91", "--install-from", "github"], &plugins, &home);
    assert!(out(&back).contains("update.yaml --param FAMILY=prot"), "{}", out(&back));
    let none = run_estate(&["update", "--release", "v1.1.91"], &plugins, &home);
    assert!(none.status.code() == Some(2) && none.stdout.is_empty() && err(&none).contains("which family?"), "{}", err(&none));
    // an empty server: the first package has the program beside the binary
    let lone = lone_aoex(tmp.path());
    fs::write(lone.with_file_name("packages.py"), program).unwrap();
    let empty = tmp.path().join("empty");
    let first = |more: &[&str]| {
        let mut c = Command::new(&lone);
        c.args(["install"]).args(more).env_clear().env("AO_DATA", scratch_data()).env("AO_MODE", "human").env("AO_ON_DEMAND_ACTIVE", "test").env("AO_HOME", &empty).env("PATH", "/usr/bin:/bin");
        run(&mut c)
    };
    let one = first(&["--install-from", "package", "--repository", "/disk", "--release", "v1", "--data", "/d", "--no-start"]);
    assert_eq!(out(&one), format!("packages install --home {} --repository /disk --release v1 --data /d -- --no-start", empty.display()), "{}", err(&one));
    let bare = first(&["--family", "prot"]);
    assert!(bare.status.code() == Some(2) && err(&bare).contains("--install-from package"), "{}", err(&bare));
}

/// THE FLAG FORM AND THE FORMER FORM OF EACH OF THE SIX ESTATE COMMANDS: today's
/// (`--family`, `--category`) and the former one (the category as a positional
/// word, and the family too but for install and uninstall) reach the engine with the same words; the former one
/// is named on stderr with today's, and refused from v1.1.71 on.
#[test]
fn both_forms_of_the_six_estate_commands_reach_the_engine_alike() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    for v in ["install", "uninstall", "update", "verify", "rebuild", "build"] {
        let card = home.join(format!("sdlc/specs/run/wf/base/{v}.yaml"));
        let engine = format!("wfen workflow run --file {} --param FAMILY=prot --param DEPLOY_CATEGORY=host", card.display());
        // today's form
        let new = run_estate(&[v, "--family", "prot", "--category", "host"], &plugins, &home);
        assert!(new.status.success(), "{v}: {}", text(&new.stderr));
        assert_eq!(text(&new.stdout).trim(), engine, "{v}");
        assert!(!text(&new.stderr).contains("old form"), "{v}: {}", text(&new.stderr));
        let alone = run_estate(&[v, "--family", "prot"], &plugins, &home);
        assert_eq!(text(&alone.stdout).trim(), engine, "{v}: the category is host by default");
        // the former form: the same call of the engine, and the warning
        let old = run_estate(&[v, "prot", "host"], &plugins, &home);
        assert!(old.status.success(), "{v}: {}", text(&old.stderr));
        assert_eq!(text(&old.stdout), text(&new.stdout), "{v}: the former form runs what today's runs");
        assert!(
            text(&old.stderr).lines().any(|l| l == format!("warning: aoex {v} prot host is an old form — write aoex {v} --family prot --category host (the old one is refused from v1.1.71)")),
            "{v}: {}",
            text(&old.stderr)
        );
        let bare = run_estate(&[v, "prot"], &plugins, &home);
        assert_eq!(text(&bare.stdout).trim(), engine, "{v}");
        // one family alone is a full form of install and uninstall
        let full = matches!(v, "install" | "uninstall");
        assert_eq!(text(&bare.stderr).contains(&format!("warning: aoex {v} prot is an old form — write aoex {v} --family prot (the old one")), !full, "{v}: {}", text(&bare.stderr));
        assert_eq!(text(&bare.stderr).contains("old form"), !full, "{v}: {}", text(&bare.stderr));
        // a component and a driver option, as the scripts of the fleet write them
        let old = run_estate(&[v, "ao-prot", "host", "all", "--release", "v1.1.65"], &plugins, &home);
        let new = run_estate(&[v, "--family", "prot", "--category", "host", "--component", "all", "--release", "v1.1.65"], &plugins, &home);
        assert!(text(&old.stdout).contains(&format!("{v}.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host all --release v1.1.65")), "{v}: {}", text(&old.stdout));
        assert_eq!(text(&old.stdout), text(&new.stdout), "{v}");
        assert!(text(&old.stderr).contains(&format!("write aoex {v} --family prot --category host --component all --release v1.1.65 (the old one")), "{v}: {}", text(&old.stderr));
        // a switch without its value
        let old = run_estate(&[v, "--all"], &plugins, &home);
        let new = run_estate(&[v, "--all", "true"], &plugins, &home);
        assert!(old.status.success() && new.status.success(), "{v}");
        assert_eq!(text(&old.stdout), text(&new.stdout), "{v}");
        assert!(text(&old.stderr).contains("warning: --all without a value is an old form — write --all true (the old one is refused from v1.1.71)"), "{v}: {}", text(&old.stderr));
        assert!(!text(&new.stderr).contains("old form"), "{v}");
        // from the release that refuses the former forms on: nothing runs
        for former in [&[v, "prot", "host"][..], &[v, "prot"], &[v, "prot", "--dry-run"], &[v, "--all"], &[v, "--family", "prot", "--dry-run"]] {
            if full && former == [v, "prot"] {
                continue;
            }
            let over = run_estate_as_of(former, &plugins, &home, Some("1.1.71"));
            assert_eq!(over.status.code(), Some(2), "{former:?}");
            assert!(over.stdout.is_empty(), "{former:?}: the engine is not called");
            assert!(text(&over.stderr).contains("is an old form, refused since v1.1.71 — write "), "{former:?}: {}", text(&over.stderr));
        }
        let still = run_estate_as_of(&[v, "--family", "prot", "--category", "host", "--dry-run", "false"], &plugins, &home, Some("1.1.71"));
        assert!(still.status.success(), "{v}: {}", text(&still.stderr));
        assert_eq!(text(&still.stdout).trim(), engine, "{v}: today's form is never refused");
    }
    // the family form: the family by its place, the category by its flag
    let new = run_estate(&["prot", "install", "--category", "host", "--component", "bench"], &plugins, &home);
    assert!(text(&new.stdout).contains("install.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host bench"), "{}", text(&new.stdout));
    assert!(!text(&new.stderr).contains("old form"), "{}", text(&new.stderr));
    let old = run_estate(&["prot", "uninstall", "host"], &plugins, &home);
    assert!(text(&old.stdout).contains("uninstall.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host"));
    assert!(text(&old.stderr).contains("warning: aoex prot uninstall host is an old form — write aoex prot uninstall --category host (the old one"), "{}", text(&old.stderr));
    assert!(!text(&run_estate(&["prot", "install"], &plugins, &home).stderr).contains("old form"));
}

/// THE THREE FORMS OF ONE CALL for one family: before the command, after it,
/// and by `--family` — with the options after them.
fn three_forms<'a>(verb: &'a str, family: &'a str, rest: &[&'a str]) -> [Vec<&'a str>; 3] {
    [vec![family, verb], vec![verb, family], vec![verb, "--family", family]].map(|mut c| {
        c.extend_from_slice(rest);
        c
    })
}

/// A stand-in that writes down what it is handed — its words, one per line, and
/// its whole environment — and then runs `then`.
fn recorder(path: &Path, file: &Path, then: &str) {
    write_script(path, &format!("#!/bin/sh\n{{ printf '%s\\n' \"$@\"; echo ---; env | sort; }} >> '{}'\n{then}\n", file.display()));
}

/// ONE CANONICAL CALL: the install gate, the engine (which checks the right,
/// asks for the approval and records the run) and the purge are handed the same
/// words and the same environment in all three forms.
#[test]
fn every_form_hands_on_the_same_call() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    let seen = tmp.path().join("seen.txt");
    for name in ["aoex-wfen", "aoex-sdlc", "aoex-ao"] {
        recorder(&plugins.join(name), &seen, "exit 0");
    }
    for v in ["install", "uninstall"] {
        for rest in [
            &[][..],
            &["--category", "host", "--component", "bench"],
            &["--dry-run", "true"],
            &["--release", "v1.1.65", "--approval", "ap-1"],
            &["--purge", "true", "--dry-run", "false", "--approval", "ap-1"],
        ] {
            if v == "install" && rest.contains(&"--purge") {
                continue;
            }
            let handed = three_forms(v, "prot", rest).map(|call| {
                let _ = fs::remove_file(&seen);
                let a = run_estate_as_of(&call, &plugins, &home, Some("9.9.9"));
                assert!(a.status.success(), "{call:?}: {}", String::from_utf8_lossy(&a.stderr));
                assert!(a.stderr.is_empty(), "{call:?}: no warning: {}", String::from_utf8_lossy(&a.stderr));
                fs::read_to_string(&seen).unwrap()
            });
            assert!(handed[0].contains("prot"), "{}", handed[0]);
            assert_eq!(handed[0], handed[1], "{v} {rest:?}");
            assert_eq!(handed[0], handed[2], "{v} {rest:?}");
        }
    }
}

/// FOUR EYES: an approval asked for in one form is the approval of the same
/// call in the others, and of no other call. The stand-ins bind an approval to
/// the words they are handed, as the engine and `aoex ao purge` do.
#[test]
fn an_approval_asked_for_in_one_form_binds_the_others() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    fs::write(home.join("ao/REPOS.toml"), "[repo.ao-prot]\noffering = \"product\"\n[repo.ao-pkgm]\noffering = \"product\"\n").unwrap();
    let asked = tmp.path().join("asked.txt");
    // without an approval: the call is written down and refused (3); with one: only the call written down runs, else 4
    let four_eyes = format!(
        "#!/bin/sh\ncall=$(printf '%s ' \"$@\" | sed 's/ --approval ap-1//')\ncase \"$*\" in\n *'--approval ap-1'*) [ \"$call\" = \"$(cat '{f}')\" ] || exit 4; echo \"ran $call\" ;;\n *) printf '%s' \"$call\" > '{f}'; exit 3 ;;\nesac\n",
        f = asked.display()
    );
    for name in ["aoex-wfen", "aoex-ao"] {
        write_script(&plugins.join(name), &four_eyes);
    }
    for (v, rest) in [("install", &["--category", "host"][..]), ("uninstall", &["--category", "host"]), ("uninstall", &["--purge", "true", "--dry-run", "false"])] {
        let with: Vec<&str> = rest.iter().copied().chain(["--approval", "ap-1"]).collect();
        for ask in three_forms(v, "prot", rest) {
            let _ = fs::remove_file(&asked);
            let a = run_estate_as_of(&ask, &plugins, &home, Some("9.9.9"));
            assert_eq!(a.status.code(), Some(3), "{ask:?}: {}", String::from_utf8_lossy(&a.stderr));
            for run in three_forms(v, "prot", &with) {
                let b = run_estate_as_of(&run, &plugins, &home, Some("9.9.9"));
                assert!(b.status.success(), "asked {ask:?}, run {run:?}: {:?} {}", b.status.code(), String::from_utf8_lossy(&b.stderr));
                assert!(String::from_utf8_lossy(&b.stdout).starts_with("ran "));
            }
            for other in three_forms(v, "pkgm", &with) {
                assert_eq!(run_estate_as_of(&other, &plugins, &home, Some("9.9.9")).status.code(), Some(4), "asked {ask:?}, run {other:?}: another family");
            }
        }
    }
}

/// A RIGHT that is refused is refused in every form, with the same answer, and
/// so is what the edition does not allow (the install gate).
#[test]
fn a_refused_right_is_refused_in_every_form() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    let engine = "#!/bin/sh\ncase \"$*\" in *'FAMILY=prot '*) echo 'refused: no right to run this card for prot' >&2; exit 3 ;; esac\necho ran\n";
    write_script(&plugins.join("aoex-wfen"), engine);
    write_script(&plugins.join("aoex-ao"), "#!/bin/sh\necho 'refused: no right to purge' >&2\nexit 3\n");
    for (v, rest) in [("install", &[][..]), ("uninstall", &[]), ("uninstall", &["--purge", "true"])] {
        let said = three_forms(v, "prot", rest).map(|call| {
            let a = run_estate_as_of(&call, &plugins, &home, Some("9.9.9"));
            assert_eq!(a.status.code(), Some(3), "{call:?}");
            assert!(a.stdout.is_empty(), "{call:?}: nothing runs");
            String::from_utf8_lossy(&a.stderr).to_string()
        });
        assert!(said[0].contains("refused: no right") && said[0] == said[1] && said[0] == said[2], "{said:?}");
    }
    // the install gate: refused before the engine is asked
    write_script(&plugins.join("aoex-wfen"), "#!/bin/sh\necho ran\n");
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\necho \"refused by the edition: $*\" >&2\nexit 3\n");
    let said = three_forms("install", "prot", &[]).map(|call| {
        let a = run_estate_as_of(&call, &plugins, &home, Some("9.9.9"));
        assert_eq!((a.status.code(), a.stdout.is_empty()), (Some(3), true), "{call:?}");
        String::from_utf8_lossy(&a.stderr).to_string()
    });
    assert!(said[0].contains("--family prot") && said[0] == said[1] && said[0] == said[2], "{said:?}");
}

#[test]
fn several_families_run_in_dependency_order_and_uninstall_reverses() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    fs::write(
        home.join("ao/REPOS.toml"),
        "[repo.ao-ao]\noffering = \"product\"\n[repo.ao-prot]\noffering = \"product\"\n[repo.ao-pkgm]\noffering = \"product\"\n",
    )
    .unwrap();
    fs::create_dir_all(home.join("ao/specs/deploy")).unwrap();
    fs::write(
        home.join("ao/specs/deploy/family-deps.yaml"),
        "families:\n- family: prot\n  require-all: [ao, pkgm, prot]\n- family: pkgm\n  require-all: [ao, pkgm]\n",
    )
    .unwrap();
    let fams = |out: &std::process::Output| -> Vec<String> {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split("FAMILY=").nth(1).map(|r| r.split_whitespace().next().unwrap_or("").to_string()))
            .collect()
    };
    let a = run_estate(&["install", "--family", "prot", "--family", "pkgm", "--category", "host"], &plugins, &home);
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    assert_eq!(fams(&a), ["pkgm", "prot"], "pkgm first: prot requires it");
    assert!(String::from_utf8_lossy(&a.stderr).contains("2 families — ok: pkgm prot"));
    let b = run_estate(&["uninstall", "--all", "true"], &plugins, &home);
    assert_eq!(fams(&b), ["prot", "pkgm"], "reversed");
    // the former form: several families as leading words
    let c = run_estate(&["install", "prot", "pkgm", "host"], &plugins, &home);
    assert_eq!(fams(&c), ["pkgm", "prot"]);
    assert!(String::from_utf8_lossy(&c.stderr).contains("write aoex install --family prot --family pkgm --category host (the old one is refused from v1.1.71)"), "{}", String::from_utf8_lossy(&c.stderr));
}

#[test]
fn the_estate_verb_refuses_ao_and_unknown_families() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    for v in ["install", "uninstall", "update", "verify", "rebuild", "build"] {
        for call in [&[v, "--family", "ao", "--category", "host"][..], &[v, "ao", "host"]] {
            let a = run_estate(call, &plugins, &home);
            assert_eq!(a.status.code(), Some(2), "{call:?}");
            let e = String::from_utf8_lossy(&a.stderr);
            assert!(e.contains(&format!("the platform family is installed from its checkout: `scripts/aoex.sh {v} ao`")), "{e}");
            assert!(a.stdout.is_empty(), "the engine is not called for ao");
        }
    }
    for fam in ["nosuch", "base", "gone"] {
        for call in [&["install", "--family", fam][..], &["install", fam]] {
            let b = run_estate(call, &plugins, &home);
            assert_eq!(b.status.code(), Some(2), "{call:?}");
            let e = String::from_utf8_lossy(&b.stderr);
            assert!(e.contains("is not a family of this fleet") && e.contains("the families: prot"), "{e}");
            assert!(b.stdout.is_empty(), "{call:?}: the engine is not called");
        }
    }
    let c = run_estate(&["install"], &plugins, &home);
    assert_eq!(c.status.code(), Some(2));
    let h = run_estate(&["install", "--help"], &plugins, &home);
    assert!(h.status.success() && String::from_utf8_lossy(&h.stdout).contains("usage: aoex <family> install   |   aoex install <family>   |   aoex install --family <family>"));
    let h = run_estate(&["install", "--family", "prot", "--help"], &plugins, &home);
    assert!(h.status.success() && String::from_utf8_lossy(&h.stdout).contains("usage: aoex <family> install   |   aoex install <family>   |   aoex install --family <family>"));
    // listed in the help
    let top = run_estate(&["--help"], &plugins, &home);
    assert!(String::from_utf8_lossy(&top.stdout).contains("aoex <family> install") && String::from_utf8_lossy(&top.stdout).contains("aoex install --family <family>"));
}

/// THE INSTALL MODULE IS aoex-sdlc, and only aoex-sdlc: aoex-ao (the
/// platform's own command) and aoex-dvop (sdlc's name before the rename) are
/// never asked.
#[test]
fn the_install_module_is_sdlc_only() {
    let tmp = TempDir::new().unwrap();
    let plugins = tmp.path().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    write_script(&plugins.join("aoex-ao"), "#!/bin/sh\necho \"ao $*\"\n");
    write_script(&plugins.join("aoex-dvop"), "#!/bin/sh\necho \"dvop $*\"\n");
    let a = run_plain(&["families", "installed"], &plugins);
    assert_eq!(a.status.code(), Some(127), "{}", String::from_utf8_lossy(&a.stderr));
    assert!(a.stdout.is_empty(), "neither aoex-ao nor aoex-dvop runs");
    assert!(String::from_utf8_lossy(&a.stderr).contains("(aoex-sdlc) is not installed"));
    write_script(&plugins.join("aoex-sdlc"), "#!/bin/sh\necho \"sdlc $*\"\n");
    let b = run_plain(&["families", "installed"], &plugins);
    assert_eq!(String::from_utf8_lossy(&b.stdout).trim(), "sdlc families installed");
    let c = run_plain(&["licence", "show"], &plugins);
    assert_eq!(String::from_utf8_lossy(&c.stdout).trim(), "sdlc licence show");
}

/// THE ESTATE CARDS ARE sdlc's (`$AO_HOME/sdlc/specs/run/wf/base/<verb>.yaml`);
/// a card of that name under ao or an old dvop subtree is never run. The
/// registry stays ao's.
#[test]
fn the_estate_verb_runs_only_sdlcs_card() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    for other in ["ao", "dvop"] {
        let base = home.join(other).join("specs/run/wf/base");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("install.yaml"), "name: install\n").unwrap();
    }
    let a = run_estate(&["install", "--family", "prot"], &plugins, &home);
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    let out = String::from_utf8_lossy(&a.stdout);
    assert!(out.contains(&format!("--file {} ", home.join("sdlc/specs/run/wf/base/install.yaml").display())), "{out}");
    // no sdlc card: refused, naming sdlc — ao's is not taken instead
    fs::remove_file(home.join("sdlc/specs/run/wf/base/install.yaml")).unwrap();
    let b = run_estate(&["install", "--family", "prot"], &plugins, &home);
    assert_eq!(b.status.code(), Some(2), "{}", String::from_utf8_lossy(&b.stdout));
    assert!(b.stdout.is_empty(), "the engine is not called");
    assert!(String::from_utf8_lossy(&b.stderr).contains("the `install` card (sdlc) is not found"), "{}", String::from_utf8_lossy(&b.stderr));
}

/// `aoex dvop …` is refused by name: the family is sdlc now (no alias).
#[test]
fn the_old_family_name_dvop_is_refused_with_the_new_one() {
    let tmp = TempDir::new().unwrap();
    let plugins = tmp.path().join("plugins");
    fs::create_dir_all(&plugins).unwrap();
    write_script(&plugins.join("aoex-dvop"), "#!/bin/sh\necho \"dvop $*\"\n");
    let a = run_plain(&["dvop", "gate", "list"], &plugins);
    assert_eq!(a.status.code(), Some(2));
    let e = String::from_utf8_lossy(&a.stderr);
    assert!(e.contains("renamed to sdlc") && e.contains("aoex sdlc gate list"), "{e}");
    assert!(a.stdout.is_empty(), "the old binary is not run");
}


/// MAKE A FILE THIS TEST WROTE RUNNABLE, without "Text file busy": a file
/// written by this process is, for a moment, open for writing in every child
/// another test's thread forks just then (the descriptor is closed at that
/// child's exec, not at its fork) — and running a file someone holds open for
/// writing is ETXTBSY. So the file that is run is a fresh copy a child process
/// (`install`) writes and this process only renames into place: no process of
/// this test ever holds the executable open for writing.
fn make_executable(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    let mut fresh = path.as_os_str().to_owned();
    fresh.push(".fresh");
    let st = std::process::Command::new("install").args(["-m", "755"]).arg(path).arg(&fresh).status().expect("run install");
    assert!(st.success(), "install {} failed", path.display());
    std::fs::rename(&fresh, path).unwrap();
}

/// THE LAYERS OF AN ENVIRONMENT SETTING: a family's own value reaches its
/// command, a nested command of another family gets ITS value, a variable
/// given to the call wins, and without a value over the host's line nothing
/// is set.
#[test]
fn a_family_gets_its_own_value_of_an_environment_setting() {
    let t = TempDir::new().unwrap();
    let (home, data, bin) = (t.path().join("home"), t.path().join("data"), t.path().join("bin"));
    let put = |p: PathBuf, s: &str| {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    };
    put(home.join("config/ao.env"), "AO_DEMO_RUNS_LIMIT=4\n");
    put(
        home.join("demo/specs/configs/settings.yaml"),
        "family: demo\nsettings:\n  - { key: demo.runs.limit, group: resources, scope: estate, store: ao-env, label: l, type: int, default: 1, help: h }\n  - { key: demo.runs.start, group: runs, scope: estate, store: env-file, file: config/demo.env, label: l, type: string, default: '00:00', help: h }\n",
    );
    put(home.join("ao/specs/deploy/family-deps.yaml"), "families:\n- { family: prot, class: product, require-all: [ao, pkgm, prot] }\n- { family: pkgm, class: substrate, require-all: [ao, pkgm] }\n");
    fs::create_dir_all(&bin).unwrap();
    let say = "echo \"$0 ${AO_DEMO_RUNS_LIMIT:-none} ${AO_DEMO_RUNS_START:-none} mark=${AO_CFGS_LAYERED:+yes}\" | sed 's,.*/aoex-,,'";
    fs::write(bin.join("aoex-pkgm"), format!("#!/bin/sh\n{say}\n")).unwrap();
    fs::write(bin.join("aoex-prot"), format!("#!/bin/sh\n{say}\n[ -z \"$1\" ] || {} pkgm\n", aoex_bin().display())).unwrap();
    make_executable(&bin.join("aoex-pkgm"));
    make_executable(&bin.join("aoex-prot"));
    let call = |args: &[&str], env: &[(&str, &str)]| {
        let mut c = Command::new(aoex_bin());
        c.args(args).env_clear().env("AO_HOME", &home).env("AO_DATA", &data).env("AO_PLUGIN_DIR", &bin).env("PATH", "/usr/bin:/bin").env("AO_ON_DEMAND_ACTIVE", "test").env("USER", "anna").envs(env.iter().copied());
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect::<Vec<_>>()
    };
    assert_eq!(call(&["prot", "x"], &[]), ["prot 4 none mark=", "pkgm 4 none mark="], "no layer: the host's line alone");
    put(data.join("prot/cfgs/env.json"), r#"{"values": {"demo.runs.limit": 9, "demo.runs.start": "06:00"}}"#);
    assert_eq!(call(&["prot", "x"], &[]), ["prot 9 06:00 mark=yes", "pkgm 4 none mark="], "prot's values are not handed down to pkgm");
    assert_eq!(call(&["prot", "x"], &[("AO_RUN_FAMILY", "prot")]), ["prot 9 06:00 mark=yes", "pkgm 9 06:00 mark=yes"], "in a run of prot they are pkgm's");
    put(data.join("pkgm/cfgs/env.json"), r#"{"values": {"demo.runs.limit": 2}}"#);
    assert_eq!(call(&["prot", "x"], &[("AO_RUN_FAMILY", "prot")]), ["prot 9 06:00 mark=yes", "pkgm 2 06:00 mark=yes"]);
    assert_eq!(call(&["pkgm"], &[("AO_DEMO_RUNS_LIMIT", "7")]), ["pkgm 7 none mark="], "given to the call");
    // THROUGH A SUITE its values are the defaults of the product and of the substrate the product runs
    put(home.join("ao/REPOS.toml"), "[repo.ictm]\noffering = \"suite\"\n[repo.vift]\noffering = \"suite\"\n[repo.prot]\noffering = \"product\"\nsuite = \"ictm\"\n[repo.pkgm]\noffering = \"substrate\"\nsuite = \"vift\"\n");
    put(data.join("ictm/cfgs/env.json"), r#"{"values": {"demo.runs.start": "05:00", "demo.runs.limit": 3}}"#);
    put(data.join("vift/cfgs/env.json"), r#"{"values": {"demo.runs.start": "04:00"}}"#);
    fs::remove_file(data.join("prot/cfgs/env.json")).unwrap();
    assert_eq!(call(&["ictm", "prot", "x"], &[]), ["prot 4 none mark=", "pkgm 2 none mark=yes"], "a suite that is not installed here gives nothing");
    for s in ["ictm", "vift"] {
        fs::create_dir_all(home.join(s)).unwrap();
    }
    assert_eq!(call(&["ictm", "prot", "x"], &[]), ["prot 3 05:00 mark=yes", "pkgm 2 05:00 mark=yes"], "pkgm's own value of the limit stays");
    assert_eq!(call(&["prot", "x"], &[]), ["prot 4 none mark=", "pkgm 2 none mark=yes"], "without a suite nothing changes");
    assert_eq!(call(&["vift", "pkgm"], &[("AO_RUN_SUITE", "ictm")]), ["pkgm 2 05:00 mark=yes"], "the outermost suite counts");
    // a mark that is no suite is said and left out
    let o = Command::new(aoex_bin()).args(["pkgm"]).env_clear().env("AO_HOME", &home).env("AO_DATA", &data).env("AO_PLUGIN_DIR", &bin).env("PATH", "/usr/bin:/bin").env("USER", "anna").env("AO_RUN_SUITE", "prot").output().unwrap();
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("pkgm 2 none"), "{}", String::from_utf8_lossy(&o.stdout));
    assert!(String::from_utf8_lossy(&o.stderr).contains("warning: AO_RUN_SUITE=\"prot\" is ignored: not a suite"), "{}", String::from_utf8_lossy(&o.stderr));
    put(data.join("ao/cfgs/layer.json"), r#"{"values": {}, "forced": ["demo.runs.limit"]}"#);
    assert_eq!(call(&["pkgm"], &[]), ["pkgm 4 none mark="], "forced: the host's value");
}

/// A command two members have is named with its member — unless the suite has
/// a command level of that name itself: then the suite answers, its help too.
#[test]
fn a_suites_own_command_level_goes_before_its_members() {
    let tmp = TempDir::new().unwrap();
    let (plugins, home) = estate_plane(tmp.path());
    fs::write(
        home.join("ao/REPOS.toml"),
        "[repo.ao-vift]\noffering = \"suite\"\n[repo.ao-vvft]\noffering = \"product\"\nsuite = \"vift\"\n[repo.ao-vcft]\noffering = \"product\"\nsuite = \"vift\"\n",
    )
    .unwrap();
    let member = "commands:\n  check: {about: the self-test}\n  watch: {about: watch}\n";
    for (fam, spec) in [("vift", "commands:\n  check:\n    commands:\n      placement: {about: the rules}\n"), ("vvft", member), ("vcft", member)] {
        let dir = home.join(fam).join("specs/run/cli");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("cli.yaml"), spec).unwrap();
        write_plugin(&plugins.join(format!("aoex-{fam}")), fam, 0);
    }
    for args in [&["vift", "check", "--help"][..], &["vift", "check"][..]] {
        let o = run_estate(args, &plugins, &home);
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(String::from_utf8_lossy(&o.stdout).contains("vift"), "{args:?}: the suite answers");
    }
    let o = run_estate(&["vift", "watch"], &plugins, &home);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("a command of vvft and vcft"), "{}", String::from_utf8_lossy(&o.stderr));
}
