//! `aoex --ask <family> <command> …` — THE MISSING MUSTS ASKED FOR AT THE
//! TERMINAL (user 2026-12-08: "when a command is run and parameters are not
//! filled, they should be prompted"; the GUI's Command line window opens the
//! command's own window, the terminal asks with `--ask`).
//!
//! Without `--ask` nothing changes: a missing must is the family's own clear
//! error, exit 2, nothing run — a script never waits for an answer. With it:
//!
//! * the command's surface is read from the family binary itself
//!   (`aoex-<family> gen-specs-cli --out <tmp>`, the live clap tree), the
//!   command found by its words, and the musts the line leaves out listed —
//!   a required flag without a default or an environment value that is set,
//!   a required positional;
//! * none missing → the command runs as typed;
//! * missing, and stdin and stderr are terminals → each is asked for, one by
//!   one: an enumeration shows its choices and takes only one of them, a
//!   secret (password, passphrase, secret, token in its name) is read without
//!   echo, `?` shows the parameter's help and the optional parameters with
//!   their defaults; then the whole command line is shown (a secret as dots)
//!   and run;
//! * missing, and no terminal → an error naming the missing flags, exit 2,
//!   nothing run;
//! * a family that does not describe its command line → said once, and the
//!   line runs as typed (the family's own error names what is missing).

use std::collections::HashSet;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_yaml::Value;

/// ONE PARAMETER OF THE COMMAND, as the spec gives it
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// the flag without dashes (`user`); the positional's name for a positional
    pub name: String,
    pub positional: bool,
    pub help: String,
    pub choices: Vec<String>,
    pub default: Option<String>,
    pub required: bool,
    /// `false | true`: `--flag` alone is true
    pub switch: bool,
    /// the environment variable that gives it (clap `env`)
    pub env: Option<String>,
}

impl Param {
    /// a secret is read without echo and shown as dots
    pub fn secret(&self) -> bool {
        let n = self.name.to_ascii_lowercase();
        ["password", "passwd", "passphrase", "secret", "token"].iter().any(|w| n.contains(w))
    }
    /// how it is named to a person: `--user`, `<home>`
    pub fn shown(&self) -> String {
        if self.positional {
            format!("<{}>", self.name)
        } else {
            format!("--{}", self.name)
        }
    }
}

fn s(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(t) => Some(t.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// THE COMMAND THE WORDS NAME: the deepest node of `commands:` the leading
/// words reach (flags end the path), and how many words that took.
pub fn command_of<'a>(spec: &'a Value, args: &[&str]) -> Option<(Vec<String>, &'a Value)> {
    let mut node = spec;
    let mut path = Vec::new();
    for w in args {
        if w.starts_with('-') {
            break;
        }
        match node.get("commands").and_then(|c| c.get(*w)) {
            Some(n) => {
                node = n;
                path.push(w.to_string());
            }
            None => break,
        }
    }
    (!path.is_empty()).then_some((path, node))
}

/// the parameters of a command node: its flags, then its positionals
pub fn params_of(node: &Value) -> (Vec<Param>, Vec<Param>) {
    let mut flags = Vec::new();
    if let Some(m) = node.get("parameters").and_then(|p| p.as_mapping()) {
        for (k, v) in m {
            let Some(name) = k.as_str() else { continue };
            let choices: Vec<String> =
                v.get("possible_values").and_then(|p| p.as_sequence()).map(|q| q.iter().filter_map(|x| s(Some(x))).collect()).unwrap_or_default();
            let switch = !choices.is_empty() && choices.iter().all(|c| c == "true" || c == "false");
            flags.push(Param {
                name: name.to_string(),
                positional: false,
                help: one_line(&s(v.get("help")).unwrap_or_default()),
                choices,
                default: s(v.get("default")),
                required: v.get("required").and_then(|r| r.as_bool()).unwrap_or(false),
                switch,
                env: s(v.get("env")),
            });
        }
    }
    let mut pos = Vec::new();
    if let Some(q) = node.get("positionals").and_then(|p| p.as_sequence()) {
        for v in q {
            let Some(name) = s(v.get("name")) else { continue };
            pos.push(Param {
                name,
                positional: true,
                help: one_line(&s(v.get("help")).unwrap_or_default()),
                choices: vec![],
                default: s(v.get("default")),
                required: v.get("required").and_then(|r| r.as_bool()).unwrap_or(false),
                switch: false,
                env: None,
            });
        }
    }
    (flags, pos)
}

/// WHAT THE LINE GIVES after the command's words: the flags named, and the
/// number of positionals (a flag's value is no positional; `--` ends flags)
pub fn given(rest: &[&str], flags: &[Param]) -> (HashSet<String>, usize) {
    let mut named = HashSet::new();
    let mut positionals = 0;
    let mut i = 0;
    let mut done = false;
    while i < rest.len() {
        let w = rest[i];
        if !done && w == "--" {
            done = true;
        } else if !done && w.starts_with("--") && w.len() > 2 {
            let (name, inline) = match w[2..].split_once('=') {
                Some((n, _)) => (n, true),
                None => (&w[2..], false),
            };
            named.insert(name.to_string());
            let switch = flags.iter().find(|p| p.name == name).is_some_and(|p| p.switch);
            if !inline {
                if switch {
                    if matches!(rest.get(i + 1), Some(&"true") | Some(&"false")) {
                        i += 1;
                    }
                } else if i + 1 < rest.len() {
                    i += 1;
                }
            }
        } else if !done && w.starts_with('-') && w.len() > 1 {
            // a short flag: its value follows unless it is a switch the spec does not know
            named.insert(w[1..].to_string());
        } else {
            positionals += 1;
        }
        i += 1;
    }
    (named, positionals)
}

/// THE MUSTS THE LINE LEAVES OUT, in the spec's order: a required flag not
/// named, without a default and without its environment variable set; a
/// required positional past the ones given.
pub fn missing(flags: &[Param], positionals: &[Param], named: &HashSet<String>, n_pos: usize, env: &dyn Fn(&str) -> Option<String>) -> Vec<Param> {
    let mut out = Vec::new();
    for (i, p) in positionals.iter().enumerate() {
        if p.required && i >= n_pos && p.default.as_deref().unwrap_or("").is_empty() {
            out.push(p.clone());
        }
    }
    for p in flags {
        let by_env = p.env.as_deref().and_then(env).is_some_and(|v| !v.is_empty());
        if p.required && !named.contains(&p.name) && p.default.as_deref().unwrap_or("").is_empty() && !by_env {
            out.push(p.clone());
        }
    }
    out
}

/// a word as the shell takes it back
pub fn shell_word(w: &str) -> String {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c)) {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

/// THE ARGUMENTS WITH THE ANSWERS: the positionals at the end of the
/// positionals given (before a `--`'s tail they stand after it, as typed),
/// each flag as `--flag value`
pub fn completed(rest: &[&str], answers: &[(Param, String)]) -> Vec<String> {
    let mut out: Vec<String> = rest.iter().map(|x| x.to_string()).collect();
    for (p, v) in answers.iter().filter(|(p, _)| !p.positional) {
        out.push(format!("--{}", p.name));
        out.push(v.clone());
    }
    let pos: Vec<&(Param, String)> = answers.iter().filter(|(p, _)| p.positional).collect();
    if !pos.is_empty() {
        if !out.iter().any(|x| x == "--") && pos.iter().any(|(_, v)| v.starts_with('-')) {
            out.push("--".into());
        }
        out.extend(pos.iter().map(|(_, v)| v.clone()));
    }
    out
}

/// the line shown before it runs: a secret's value as dots
pub fn shown_line(family: &str, args: &[String], secrets: &HashSet<String>) -> String {
    let mut out = vec!["aoex".to_string(), family.to_string()];
    let mut hide_next = false;
    for a in args {
        if hide_next {
            out.push("••••".into());
            hide_next = false;
            continue;
        }
        if let Some(f) = a.strip_prefix("--") {
            if let Some((n, _)) = f.split_once('=') {
                if secrets.contains(n) {
                    out.push(format!("--{n}=••••"));
                    continue;
                }
            } else if secrets.contains(f) {
                hide_next = true;
            }
        }
        out.push(shell_word(a));
    }
    out.join(" ")
}

/// THE FAMILY'S SURFACE, from the binary itself (its hidden gen-specs-cli)
pub fn spec_of(bin: &Path) -> Option<Value> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let out = std::env::temp_dir().join(format!("aoex-ask-{}-{nanos}.yaml", std::process::id()));
    let ok = Command::new(bin)
        .arg("gen-specs-cli")
        .arg("--out")
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let text = std::fs::read_to_string(&out).ok();
    let _ = std::fs::remove_file(&out);
    if !ok {
        return None;
    }
    serde_yaml::from_str(&text?).ok()
}

/// READ ONE LINE without echo where `quiet` (termios ECHO off on stdin)
fn read_line(quiet: bool) -> Option<String> {
    #[cfg(unix)]
    let saved = if quiet {
        // SAFETY: tcgetattr/tcsetattr on fd 0, a terminal (checked by the caller)
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) == 0 {
                let old = t;
                t.c_lflag &= !libc::ECHO;
                libc::tcsetattr(0, libc::TCSANOW, &t);
                Some(old)
            } else {
                None
            }
        }
    } else {
        None
    };
    #[cfg(not(unix))]
    let _ = quiet;
    let mut line = String::new();
    let n = std::io::stdin().lock().read_line(&mut line).ok();
    #[cfg(unix)]
    if let Some(old) = saved {
        // SAFETY: restores the attributes read above
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &old);
        }
        eprintln!();
    }
    match n {
        Some(0) | None => None,
        Some(_) => Some(line.trim_end_matches(['\n', '\r']).to_string()),
    }
}

/// what `?` shows: the parameter's help and the optional parameters with their defaults
fn help_text(p: &Param, flags: &[Param]) -> String {
    let mut t = format!("  {}: {}\n", p.shown(), if p.help.is_empty() { "(no help)" } else { p.help.as_str() });
    let opt: Vec<&Param> = flags.iter().filter(|f| !f.required).collect();
    if !opt.is_empty() {
        t.push_str("  the optional parameters (left out = their default; give them on the command line):\n");
        for f in opt {
            let d = f.default.clone().unwrap_or_default();
            t.push_str(&format!("    --{:<22} {}\n", f.name, if d.is_empty() { "(empty)".to_string() } else { d }));
        }
    }
    t
}

/// ASK FOR EACH MISSING MUST at the terminal; None = the person ended it (EOF)
fn ask_all(head: &str, want: &[Param], flags: &[Param]) -> Option<Vec<(Param, String)>> {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{head}: {} must{} missing — enter {}; ? = its help and the optional parameters; Ctrl-D = run nothing",
        want.len(), if want.len() == 1 { "" } else { "s" }, if want.len() == 1 { "it" } else { "each" });
    let mut out = Vec::new();
    for p in want {
        loop {
            let choices = if p.choices.is_empty() { String::new() } else { format!(" ({})", p.choices.join(" | ")) };
            let what = if p.help.is_empty() { String::new() } else { format!(" — {}", p.help) };
            let _ = write!(err, "{}{choices}{what}\n  {}{}: ", p.shown(), p.shown(), if p.secret() { " (not shown)" } else { "" });
            let _ = err.flush();
            let v = read_line(p.secret())?;
            let v = if p.secret() { v } else { v.trim().to_string() };
            if v == "?" {
                let _ = write!(err, "{}", help_text(p, flags));
                continue;
            }
            if v.is_empty() {
                let _ = writeln!(err, "  {} is a must — a value, or Ctrl-D to run nothing", p.shown());
                continue;
            }
            if !p.choices.is_empty() && !p.choices.contains(&v) {
                let _ = writeln!(err, "  {v}: not one of {}", p.choices.join(" | "));
                continue;
            }
            out.push((p.clone(), v));
            break;
        }
    }
    Some(out)
}

/// THE OUTCOME for the dispatcher: the arguments to run with, or the exit code to end with
pub enum Asked {
    Run(Vec<String>),
    Stop(u8),
}

/// `--ask`: the arguments of `aoex <family> <args…>` completed, or why not
pub fn complete(bin: &Path, family: &str, args: &[&str]) -> Asked {
    let as_is = || Asked::Run(args.iter().map(|x| x.to_string()).collect());
    let Some(spec) = spec_of(bin) else {
        eprintln!("aoex --ask: aoex-{family} does not describe its command line (gen-specs-cli) — the line runs as typed");
        return as_is();
    };
    let Some((path, node)) = command_of(&spec, args) else { return as_is() };
    let rest = &args[path.len()..];
    let (flags, positionals) = params_of(node);
    let (named, n_pos) = given(rest, &flags);
    let want = missing(&flags, &positionals, &named, n_pos, &|k| std::env::var(k).ok());
    if want.is_empty() {
        return as_is();
    }
    let head = format!("aoex {family} {}", path.join(" "));
    let names: Vec<String> = want.iter().map(Param::shown).collect();
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        eprintln!("{head}: --ask needs a terminal (stdin and stderr) to ask — the missing musts: {}; nothing was run", names.join(", "));
        return Asked::Stop(2);
    }
    let Some(answers) = ask_all(&head, &want, &flags) else {
        eprintln!("{head}: nothing was run");
        return Asked::Stop(2);
    };
    let mut out: Vec<String> = path.clone();
    out.extend(completed(rest, &answers));
    let secrets: HashSet<String> = flags.iter().filter(|p| p.secret()).map(|p| p.name.clone()).collect();
    eprintln!("{}", shown_line(family, &out, &secrets));
    Asked::Run(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &str = r#"
family: user
commands:
  add:
    commands:
      global-account:
        parameters:
          user: {help: "The login name", type: string, value: USER, required: true}
          email: {help: "The e-mail", type: string, value: EMAIL, default: ''}
          second-factor: {type: enum, value: SECOND_FACTOR, default: totp, possible_values: [totp, webauthn, either]}
          dry-run: {type: enum, value: DRY_RUN, default: 'false', possible_values: ['true', 'false']}
          kind: {type: enum, required: true, possible_values: [person, robot]}
          session: {type: string, required: true, env: AO_SESSION}
          password: {type: string, required: true}
  smb:
    positionals:
    - {name: home, required: true}
    - {name: share, required: true}
    parameters:
      user: {required: true, type: string}
"#;
    fn spec() -> Value {
        serde_yaml::from_str(SPEC).unwrap()
    }
    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn the_command_is_found_by_its_words() {
        let sp = spec();
        let (p, _) = command_of(&sp, &["add", "global-account", "--user", "x"]).unwrap();
        assert_eq!(p, ["add", "global-account"]);
        assert!(command_of(&sp, &["frobnicate"]).is_none());
        let (p, _) = command_of(&sp, &["add", "--x"]).unwrap();
        assert_eq!(p, ["add"]);
    }

    #[test]
    fn the_musts_left_out_are_named() {
        let sp = spec();
        let (_, node) = command_of(&sp, &["add", "global-account"]).unwrap();
        let (flags, pos) = params_of(node);
        let rest = ["--email", "a@b.c", "--dry-run", "--kind=robot"];
        let (named, n) = given(&rest, &flags);
        assert_eq!(n, 0, "a switch alone and --flag=value take no positional");
        let m: Vec<String> = missing(&flags, &pos, &named, n, &no_env).iter().map(Param::shown).collect();
        assert_eq!(m, ["--user", "--session", "--password"]);
        // the environment gives one
        let m: Vec<String> = missing(&flags, &pos, &named, n, &|k| (k == "AO_SESSION").then(|| "tok".into())).iter().map(Param::shown).collect();
        assert_eq!(m, ["--user", "--password"]);
        // all given: none
        let rest = ["--user", "x", "--kind", "person", "--session", "s", "--password", "p"];
        let (named, n) = given(&rest, &flags);
        assert!(missing(&flags, &pos, &named, n, &no_env).is_empty());
    }

    #[test]
    fn positionals_are_counted_past_the_flag_values() {
        let sp = spec();
        let (_, node) = command_of(&sp, &["smb"]).unwrap();
        let (flags, pos) = params_of(node);
        let (named, n) = given(&["--user", "u", "/h"], &flags);
        assert_eq!(n, 1);
        let m: Vec<String> = missing(&flags, &pos, &named, n, &no_env).iter().map(Param::shown).collect();
        assert_eq!(m, ["<share>"]);
        let (_, n) = given(&["--", "--odd", "s"], &flags);
        assert_eq!(n, 2);
    }

    #[test]
    fn the_kinds_of_a_parameter() {
        let sp = spec();
        let (_, node) = command_of(&sp, &["add", "global-account"]).unwrap();
        let (flags, _) = params_of(node);
        let by = |n: &str| flags.iter().find(|p| p.name == n).unwrap().clone();
        assert!(by("dry-run").switch);
        assert_eq!(by("kind").choices, ["person", "robot"]);
        assert!(by("password").secret() && !by("user").secret());
        assert_eq!(by("session").env.as_deref(), Some("AO_SESSION"));
    }

    #[test]
    fn the_answers_join_the_line() {
        let p = |name: &str, positional: bool| Param { name: name.into(), positional, help: String::new(), choices: vec![], default: None, required: true, switch: false, env: None };
        let out = completed(&["--email", "a@b.c"], &[(p("user", false), "x".into()), (p("share", true), "-s".into())]);
        assert_eq!(out, ["--email", "a@b.c", "--user", "x", "--", "-s"]);
        let secrets: HashSet<String> = ["password".to_string()].into();
        let args: Vec<String> = ["add", "global-account", "--user", "anna k", "--password", "pw", "--password=pw2"].iter().map(|x| x.to_string()).collect();
        assert_eq!(shown_line("usrm", &args, &secrets), "aoex usrm add global-account --user 'anna k' --password •••• --password=••••");
    }
}
