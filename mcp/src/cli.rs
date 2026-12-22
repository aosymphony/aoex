//! THE COMMAND LINE (what `aoex mcp` hands on, the family word taken off):
//!
//! ```text
//! aoex mcp serve [--transport stdio|http] [--listen ADDR] [--tls-cert FILE] [--tls-key FILE]
//!                [--allowed-host HOST]… [--family FAMILY]…
//! aoex mcp list tools [--family FAMILY]… [--output text|json]
//! ```
//!
//! Exit codes: 0 done, 2 a call that is no command, 3 access refused, 1 the
//! server could not run.

use std::sync::Arc;
use std::time::Duration;

use crate::access::{self, Rights};
use crate::estate;
use crate::server::{AoMcp, Options, Shared};

pub const USAGE: &str = "\
Usage: aoex mcp serve [--transport stdio|http] [--listen ADDR] [--tls-cert FILE] [--tls-key FILE]
                      [--allowed-host HOST]... [--family FAMILY]...
       aoex mcp list tools [--family FAMILY]... [--output text|json]

The MCP server of AO: the installed families' commands as tools, as far as
the caller's rights reach. Read commands are offered; change commands only
with the setting aoex.mcp.changes = allow, and then always as a dry run first
(its answer carries a confirm token; the same call with it runs the change).

serve:
  --transport stdio|http  stdio (default): the account that starts the server;
                          http: streamable HTTP at https://ADDR/mcp — TLS only,
                          every request with Authorization: Bearer <session>
  --listen ADDR           HOST:PORT (http; default: aoex's port in the port map + 100)
  --tls-cert FILE         the certificate chain (PEM; setting aoex.mcp.tls-cert)
  --tls-key FILE          its private key (PEM; setting aoex.mcp.tls-key)
  --allowed-host HOST     a Host name requests may carry besides the loopback
                          names and the listen address (repeatable)
  --family FAMILY         offer only these families' commands (repeatable;
                          setting aoex.mcp.families; default: every installed one)
list tools:
  the tools you would see, one line each: name, class, permission, command
  --output text|json      (default text)
";

/// A parsed call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Call {
    pub command: Vec<String>,
    pub transport: Option<String>,
    pub listen: Option<String>,
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    pub allowed_hosts: Vec<String>,
    pub families: Vec<String>,
    pub output: Option<String>,
    pub help: bool,
}

/// PARSE: the command words first, then `--flag value` / `--flag=value`.
pub fn parse(args: &[String]) -> Result<Call, String> {
    let mut c = Call::default();
    let mut i = 0;
    while i < args.len() && !args[i].starts_with('-') {
        c.command.push(args[i].clone());
        i += 1;
    }
    while i < args.len() {
        let a = &args[i];
        if a == "-h" || a == "--help" {
            c.help = true;
            i += 1;
            continue;
        }
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        let value = match inline {
            Some(v) => v,
            None => {
                i += 1;
                args.get(i).filter(|v| !v.starts_with("--")).cloned().ok_or_else(|| format!("{flag} needs a value"))?
            }
        };
        match flag.as_str() {
            "--transport" => c.transport = Some(value),
            "--listen" => c.listen = Some(value),
            "--tls-cert" => c.tls_cert = Some(value),
            "--tls-key" => c.tls_key = Some(value),
            "--allowed-host" => c.allowed_hosts.push(value),
            "--family" => c.families.push(value),
            "--output" | "-o" => c.output = Some(value),
            _ => return Err(format!("unknown option {flag}")),
        }
        i += 1;
    }
    let cmd: Vec<&str> = c.command.iter().map(String::as_str).collect();
    match cmd.as_slice() {
        [] | ["help"] => c.help = true,
        ["serve"] => {
            if !matches!(c.transport.as_deref(), None | Some("stdio" | "http")) {
                return Err(format!("--transport stdio or http, not {}", c.transport.unwrap_or_default()));
            }
        }
        ["list", "tools"] | ["tools", "list"] => {
            if !matches!(c.output.as_deref(), None | Some("text" | "json")) {
                return Err("--output text or json".into());
            }
        }
        _ => return Err(format!("`aoex mcp {}` is no command — serve, list tools", c.command.join(" "))),
    }
    Ok(c)
}

fn options(call: &Call) -> Options {
    let roots = estate::roots();
    let home = roots.home().to_path_buf();
    let families = if call.families.is_empty() {
        estate::setting(&home, estate::FAMILIES_ENV).map(|v| v.split([' ', ',']).filter(|f| !f.is_empty()).map(str::to_string).collect()).unwrap_or_default()
    } else {
        call.families.clone()
    };
    let timeout = estate::setting(&home, estate::TIMEOUT_ENV).and_then(|v| v.parse::<u64>().ok()).filter(|s| *s > 0).unwrap_or(300);
    Options { changes: estate::changes_allowed(&home), ao_home: home, families, timeout: Duration::from_secs(timeout) }
}

/// RUN a call; the exit code.
pub fn main(args: &[String]) -> u8 {
    let call = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("aoex mcp: {e}\n\n{USAGE}");
            return 2;
        }
    };
    if call.help {
        print!("{USAGE}");
        return 0;
    }
    let opts = options(&call);
    let shared = Arc::new(Shared::new(opts, Rights::here(), access::default_authorizer()));
    if call.command[0] == "serve" && call.transport.as_deref() == Some("http") {
        return serve_http(shared, &call);
    }
    // stdio and `list tools`: the account that started it
    let caller = match access::stdio_caller(shared.authz.as_ref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("aoex mcp: {e}");
            return 3;
        }
    };
    if call.command[0] != "serve" {
        return list_tools(&shared, &caller.user, call.output.as_deref() == Some("json"));
    }
    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("aoex mcp: {e}");
            return 1;
        }
    };
    rt.block_on(async move {
        use rmcp::ServiceExt;
        eprintln!("aoex mcp: serving over stdio as {} ({})", caller.user, caller.via);
        match AoMcp::stdio(shared, caller).serve(rmcp::transport::stdio()).await {
            Ok(running) => match running.waiting().await {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("aoex mcp: {e}");
                    1
                }
            },
            Err(e) => {
                eprintln!("aoex mcp: {e}");
                1
            }
        }
    })
}

fn list_tools(shared: &Shared, user: &str, json: bool) -> u8 {
    let view = shared.rights.view();
    print!("{}", tools_text(&shared.visible(user, &view), json));
    0
}

/// `list tools`' answer: one line per tool (name, class, permission,
/// command), or a JSON array.
pub fn tools_text(tools: &[crate::catalog::ToolDef], json: bool) -> String {
    if json {
        let v: Vec<serde_json::Value> = tools
            .iter()
            .map(|t| serde_json::json!({"name": t.name, "class": t.class.word(), "permission": t.permission, "command": t.command(), "title": t.title, "featured": t.featured}))
            .collect();
        return serde_json::to_string_pretty(&v).unwrap_or_default() + "\n";
    }
    tools.iter().map(|t| format!("{}\t{}\t{}\t{}\n", t.name, t.class.word(), t.permission, t.command())).collect()
}

fn serve_http(shared: Arc<Shared>, call: &Call) -> u8 {
    let home = shared.opts.ao_home.clone();
    let listen = match call.listen.clone() {
        Some(l) => l,
        None => match command_spec::rest::ports::default_listen(estate::roots().data(), "aoex") {
            Ok(l) => l,
            Err(e) => {
                eprintln!("aoex mcp serve: {e}");
                return 2;
            }
        },
    };
    let addr: std::net::SocketAddr = match listen.parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("aoex mcp serve: --listen {listen}: {e}");
            return 2;
        }
    };
    let file = |flag: &Option<String>, env: &str, name: &str| flag.clone().or_else(|| estate::setting(&home, env)).ok_or(name.to_string());
    let tls = match (file(&call.tls_cert, estate::TLS_CERT_ENV, "--tls-cert (setting aoex.mcp.tls-cert)"), file(&call.tls_key, estate::TLS_KEY_ENV, "--tls-key (setting aoex.mcp.tls-key)")) {
        (Ok(cert), Ok(key)) => crate::http::Tls { cert: cert.into(), key: key.into() },
        (Err(m), _) | (_, Err(m)) => {
            eprintln!("aoex mcp serve: the HTTP listener is TLS only — {m} is needed");
            return 2;
        }
    };
    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("aoex mcp: {e}");
            return 1;
        }
    };
    match rt.block_on(crate::http::serve(shared, addr, tls, call.allowed_hosts.clone())) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("aoex mcp serve: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Result<Call, String> {
        parse(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_commands_and_their_options() {
        let c = p(&["serve", "--transport", "http", "--listen=127.0.0.1:7999", "--family", "obsv", "--family", "moni"]).unwrap();
        assert_eq!(c.command, ["serve"]);
        assert_eq!(c.transport.as_deref(), Some("http"));
        assert_eq!(c.listen.as_deref(), Some("127.0.0.1:7999"));
        assert_eq!(c.families, ["obsv", "moni"]);
        assert_eq!(p(&["list", "tools", "-o", "json"]).unwrap().output.as_deref(), Some("json"));
        assert_eq!(p(&["tools", "list"]).unwrap().command, ["tools", "list"]);
        assert!(p(&[]).unwrap().help);
        assert!(p(&["serve", "--help"]).unwrap().help);
    }

    #[test]
    fn mcp_list_tools_prints_one_line_or_a_json_array() {
        let spec = command_spec::CommandSpec::load_str("family: obsv\nbinary: aoex-obsv\ncommands:\n  show:\n    about: Show\n    commands:\n      trace:\n        about: One trace\n").unwrap();
        let tools = crate::catalog::family_tools(&spec, None, None, &|_: &[String]| None);
        assert_eq!(tools_text(&tools, false), "obsv_show_trace\tread\tread\taoex obsv show trace\n");
        let v: serde_json::Value = serde_json::from_str(&tools_text(&tools, true)).unwrap();
        assert_eq!(v[0]["name"], "obsv_show_trace");
        assert_eq!(v[0]["class"], "read");
        assert_eq!(p(&["list", "tools", "--family", "obsv"]).unwrap().families, ["obsv"]);
    }

    #[test]
    fn what_is_no_command_is_refused() {
        assert!(p(&["serve", "--transport", "sse"]).unwrap_err().contains("stdio or http"));
        assert!(p(&["start"]).unwrap_err().contains("no command"));
        assert!(p(&["serve", "--listen"]).unwrap_err().contains("needs a value"));
        assert!(p(&["serve", "--port", "1"]).unwrap_err().contains("unknown option"));
        assert!(p(&["list", "tools", "--output", "yaml"]).is_err());
    }
}
