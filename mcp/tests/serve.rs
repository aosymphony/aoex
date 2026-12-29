//! `aoex mcp serve` over stdio, the binary itself: an estate without
//! accounts (open), one family's spec, and a stand-in dispatcher that says
//! what it was called with. Newline-delimited JSON-RPC, as an MCP client
//! speaks it.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Server {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    _dir: tempfile::TempDir,
}

fn estate(changes: bool) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let h = d.path().join("home");
    std::fs::create_dir_all(h.join("obsv/specs/run/cli")).unwrap();
    std::fs::create_dir_all(h.join("config/aoex")).unwrap();
    std::fs::create_dir_all(d.path().join("data")).unwrap();
    std::fs::create_dir_all(d.path().join("plugins")).unwrap();
    std::fs::write(
        h.join("obsv/specs/run/cli/cli.yaml"),
        "family: obsv\nbinary: aoex-obsv\ncommands:\n  show:\n    about: Show\n    commands:\n      trace:\n        about: One trace\n        parameters:\n          trace: {help: the id, type: string, required: true}\n  delete:\n    about: Delete\n    commands:\n      rule:\n        about: Delete a rule\n        parameters:\n          rule: {type: string, required: true}\n",
    )
    .unwrap();
    if changes {
        std::fs::write(h.join("config/aoex/mcp.env"), "AO_AOEX_MCP_CHANGES=allow\n").unwrap();
    }
    // the dispatcher's stand-in: its call and the dry-run latch
    let aoex = d.path().join("aoex");
    std::fs::write(&aoex, "#!/bin/sh\necho \"$* latch=${AO_DRY_RUN:-0}\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&aoex, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    d
}

fn start(changes: bool) -> Server {
    let d = estate(changes);
    let p = d.path();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ao-mcp"))
        .arg("serve")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("AO_HOME", p.join("home"))
        .env("AO_DATA", p.join("data"))
        .env("AO_PLUGIN_DIR", p.join("plugins"))
        .env("AO_AOEX_BIN", p.join("aoex"))
        .env("AO_SESSION_FILE", p.join("no-session"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut s = Server { child, stdin, out, _dir: d };
    s.send(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}));
    let init = s.read();
    assert_eq!(init["result"]["serverInfo"]["name"], "ao", "{init}");
    s.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    s
}

impl Server {
    fn send(&mut self, m: Value) {
        writeln!(self.stdin, "{m}").unwrap();
        self.stdin.flush().unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.out.read_line(&mut line).unwrap() > 0, "the server closed its stdout");
        serde_json::from_str(&line).unwrap()
    }
    fn ask(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let m = self.read();
            if m["id"] == json!(id) {
                return m;
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(r: &Value) -> String {
    r["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

#[test]
fn mcp_serve_over_stdio_lists_the_reads_and_runs_them() {
    let mut s = start(false);
    let list = s.ask(1, "tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["obsv_show_trace"], "the change is not offered while aoex.mcp.changes is deny");
    let tool = &list["result"]["tools"][0];
    assert_eq!(tool["inputSchema"]["required"], json!(["trace"]));
    assert_eq!(tool["annotations"]["readOnlyHint"], json!(true));
    let r = s.ask(2, "tools/call", json!({"name": "obsv_show_trace", "arguments": {"trace": "t1"}}));
    assert_eq!(text(&r).trim(), "obsv show trace --trace t1 latch=0");
    assert_eq!(r["result"]["structuredContent"]["exit"], json!(0));
    // a must left out, an unknown parameter, a change: the tool's error
    let r = s.ask(3, "tools/call", json!({"name": "obsv_show_trace", "arguments": {}}));
    assert_eq!(r["result"]["isError"], json!(true));
    assert!(text(&r).contains("missing --trace"), "{r}");
    let r = s.ask(4, "tools/call", json!({"name": "obsv_show_trace", "arguments": {"trace": "t", "nosuch": 1}}));
    assert!(text(&r).contains("unknown parameter(s): nosuch"), "{r}");
    // an approval is an id: nothing of the caller's becomes a flag
    for (i, bad) in ["--dry-run", "--trace=t2"].into_iter().enumerate() {
        let r = s.ask(6 + i as u64, "tools/call", json!({"name": "obsv_show_trace", "arguments": {"trace": "t1", "approval": bad}}));
        assert_eq!(r["result"]["isError"], json!(true), "{r}");
        assert!(text(&r).contains("approval") && !text(&r).contains("latch="), "it ran: {r}");
    }
    let r = s.ask(8, "tools/call", json!({"name": "obsv_show_trace", "arguments": {"trace": "t1", "approval": "ap-1"}}));
    assert_eq!(text(&r).trim(), "obsv show trace --trace t1 --approval=ap-1 latch=0");
    let r = s.ask(5, "tools/call", json!({"name": "obsv_delete_rule", "arguments": {"rule": "r"}}));
    assert!(text(&r).contains("aoex.mcp.changes is deny"), "{r}");
}

#[test]
fn mcp_serve_runs_a_change_only_after_its_dry_run() {
    let mut s = start(true);
    let list = s.ask(1, "tools/list", json!({}));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 2);
    let dry = s.ask(2, "tools/call", json!({"name": "obsv_delete_rule", "arguments": {"rule": "r1"}}));
    assert!(text(&dry).starts_with("DRY RUN — nothing was changed.\nobsv delete rule --rule r1 --dry-run true latch=1"), "{dry}");
    let token = dry["result"]["structuredContent"]["confirm"].as_str().unwrap().to_string();
    let real = s.ask(3, "tools/call", json!({"name": "obsv_delete_rule", "arguments": {"rule": "r1", "confirm": token}}));
    assert_eq!(text(&real).trim(), "obsv delete rule --rule r1 latch=0");
    let again = s.ask(4, "tools/call", json!({"name": "obsv_delete_rule", "arguments": {"rule": "r1", "confirm": token}}));
    assert_eq!(again["result"]["isError"], json!(true));
}

#[test]
fn mcp_serve_answers_parallel_calls_each_with_its_own_answer() {
    let mut s = start(false);
    const N: u64 = 24;
    for i in 1..=N {
        s.send(json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "obsv_show_trace", "arguments": {"trace": format!("t{i}")}}}));
    }
    let mut seen = std::collections::BTreeSet::new();
    while seen.len() < N as usize {
        let m = s.read();
        let Some(id) = m["id"].as_u64() else { continue };
        assert_eq!(text(&m).trim(), format!("obsv show trace --trace t{id} latch=0"));
        seen.insert(id);
    }
}

#[test]
fn mcp_serve_offers_no_resource_without_a_familys_file() {
    let mut s = start(false);
    let r = s.ask(1, "resources/list", json!({}));
    assert_eq!(r["result"]["resources"], json!([]));
    let r = s.ask(2, "resources/read", json!({"uri": "ao://obsv/query-language"}));
    assert!(r["error"].is_object(), "{r}");
    assert!(Path::new(env!("CARGO_BIN_EXE_ao-mcp")).is_file());
}
