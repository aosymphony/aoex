//! `aoex` dispatcher binary.
//!
//! See crate docs in `lib.rs` for the design model.

use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use aoex::{list_plugins, resolve, Env, Source, WELL_KNOWN_PLUGINS};

#[path = "aoex/child.rs"]
mod child;
#[path = "aoex/ask.rs"]
mod ask;
#[path = "aoex/complete.rs"]
mod complete;
#[path = "aoex/suggest.rs"]
mod suggest;
#[path = "aoex/integrity.rs"]
mod integrity;
#[path = "aoex/context.rs"]
mod context;
#[path = "aoex/alias.rs"]
mod alias;
#[path = "aoex/notice.rs"]
mod notice;
#[path = "aoex/catalogue.rs"]
mod catalogue;
#[path = "aoex/query.rs"]
mod query;

/// `--ask` (a leading global flag): a family command's missing musts are
/// asked for at the terminal before it runs (`ask.rs`)
static ASK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `--query <expression>` (a leading global flag): the family's JSON output
/// filtered by the expression (`query.rs`)
static QUERY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// an alias expanded in this call: no alias in an alias (`alias.rs`)
static ALIASED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const EXIT_PLUGIN_NOT_FOUND: u8 = 127;
const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    // Hand-parsed instead of using clap's subcommand machinery —
    // kubectl-style dispatch needs `aoex <plugin> <args...>` to
    // pass every arg after <plugin> through verbatim, including
    // flags that would otherwise be consumed by clap. Clap's
    // `allow_external_subcommands` works but mixes uncomfortably
    // with a real `list plugins` command of our own. Doing it by
    // hand keeps the two modes cleanly separated.
    let argv: Vec<String> = std::env::args().collect();
    let elapsed_start = Instant::now();
    drop_layered();
    apply_context();
    load_estate_config();
    load_session();
    check_suite_mark();

    // argv[0] is our own name; drop it.
    let args: Vec<&str> = argv.iter().skip(1).map(String::as_str).collect();

    // Extract global --elapsed/-e if present anywhere before the
    // plugin name. kubectl convention is that the dispatcher's
    // flags come first, before the subcommand. We only look at
    // leading args; once we hit a non-flag, everything else is
    // plugin-bound.
    let (elapsed, ask, rest) = extract_leading(&args);
    ASK.store(ask, std::sync::atomic::Ordering::Relaxed);

    let result = run(&rest, elapsed, elapsed_start);
    if rest.first() != Some(&"__complete") {
        say_notice();
    }
    ExitCode::from(result)
}

/// the estate's data directory and this call's account, where both are known
fn prefs_owner() -> Option<(std::path::PathBuf, String)> {
    let env = |k: &str| std::env::var(k).ok();
    let home = fndn_prim::place::home_given(&env)?;
    let data = std::path::PathBuf::from(env("AO_DATA").filter(|d| !d.trim().is_empty())?);
    let user = account(&home, &data)?;
    Some((data, user))
}

/// the aliases of this call's account (none without an estate)
fn account_aliases() -> Vec<(String, String)> {
    prefs_owner().map(|(data, user)| alias::of(&cfgs_lib::stores::load_prefs(&data, &user))).unwrap_or_default()
}

/// `aoex alias list | set <name> --command "<line>" | delete <name>` (a change
/// with `--dry-run true`)
fn alias_command(args: &[&str]) -> u8 {
    let usage = "aoex alias: usage: aoex alias list | set <name> --command \"<family> <command> …\" | delete <name> — a change with --dry-run true";
    let Some((data, user)) = prefs_owner() else {
        eprintln!("aoex alias: the aliases are the account's preferences — AO_HOME and AO_DATA must name the estate");
        return EXIT_USAGE;
    };
    let mut words: Vec<&str> = Vec::new();
    let mut command: Option<String> = None;
    let mut dry = false;
    let mut i = 0;
    while i < args.len() {
        let (f, glued) = match args[i].split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (args[i], None),
        };
        if !f.starts_with("--") {
            words.push(args[i]);
            i += 1;
            continue;
        }
        let v = match glued {
            Some(v) => Some(v),
            None => {
                i += 1;
                args.get(i).copied()
            }
        };
        match (f, v) {
            ("--command", Some(v)) => command = Some(v.to_string()),
            ("--dry-run", Some(v @ ("true" | "false"))) => dry = v == "true",
            _ => {
                eprintln!("{usage}");
                return EXIT_USAGE;
            }
        }
        i += 1;
    }
    let prefs = cfgs_lib::stores::load_prefs(&data, &user);
    let have = alias::of(&prefs);
    match words.as_slice() {
        [] | ["list"] => {
            for (n, c) in have {
                println!("{n}\t{c}");
            }
            0
        }
        ["set", name] => {
            let Some(c) = command else {
                eprintln!("aoex alias set: --command \"<family> <command> …\" is required");
                return EXIT_USAGE;
            };
            if !alias::valid_name(name) {
                eprintln!("aoex alias set: `{name}` is no alias name (lower-case letters, digits, - and _)");
                return EXIT_USAGE;
            }
            if let Some(why) = alias_shadows(name) {
                eprintln!("aoex alias set: {name} would shadow {why} — an alias never does; choose another name");
                return EXIT_USAGE;
            }
            match alias::split(&c) {
                Ok(w) if !w.is_empty() => {}
                Ok(_) => {
                    eprintln!("aoex alias set: --command is empty");
                    return EXIT_USAGE;
                }
                Err(m) => {
                    eprintln!("aoex alias set: --command: {m}");
                    return EXIT_USAGE;
                }
            }
            if dry {
                println!("DRY RUN — aoex alias set: {name} would be `aoex {c}` for the account {user}");
                return 0;
            }
            match cfgs_lib::stores::set_pref(&data, &user, alias::KEY, Some(alias::with(&prefs, name, Some(&c)))) {
                Ok(()) => {
                    println!("alias {name} = aoex {c} (account {user})");
                    0
                }
                Err(e) => {
                    eprintln!("aoex alias set: {e}");
                    1
                }
            }
        }
        ["delete", name] => {
            if !have.iter().any(|(n, _)| n == name) {
                eprintln!("aoex alias delete: the account {user} has no alias {name}");
                return EXIT_USAGE;
            }
            if dry {
                println!("DRY RUN — aoex alias delete: {name} would be removed for the account {user}");
                return 0;
            }
            match cfgs_lib::stores::set_pref(&data, &user, alias::KEY, Some(alias::with(&prefs, name, None))) {
                Ok(()) => {
                    println!("alias {name} deleted (account {user})");
                    0
                }
                Err(e) => {
                    eprintln!("aoex alias delete: {e}");
                    1
                }
            }
        }
        _ => {
            eprintln!("{usage}");
            EXIT_USAGE
        }
    }
}

/// what an alias of this name would shadow: aoex's own command, a family
/// the dispatcher resolves or knows, a family of the registry
fn alias_shadows(name: &str) -> Option<String> {
    let env = Env::from_process();
    if complete::OWN_WORDS.contains(&name) || ESTATE_VERBS.contains(&name) || INSTALL_WORDS.contains(&name) || ["alias", "aliases", "context", "contexts", "plugins", "prvd", AO_TRANSLATE].contains(&name) {
        return Some(format!("aoex's own command {name}"));
    }
    if resolve(&env, name).is_some() || WELL_KNOWN_PLUGINS.iter().any(|p| p.short == name) {
        return Some(format!("the family {name}"));
    }
    for (base, fleet) in registry_bases() {
        let repos = family_dir(&base, fleet, "ao").join(REGISTRY_FILE);
        if repos.is_file() && (known_families(&repos).iter().any(|f| f == name) || name == "ao") {
            return Some(format!("the registry's family {name}"));
        }
    }
    None
}

/// `aoex families search <word>… [--class <class>] [--output text|json]`
fn families_search(args: &[&str]) -> u8 {
    let mut words: Vec<&str> = Vec::new();
    let mut class: Option<String> = None;
    let mut json = json_output();
    let mut i = 0;
    while i < args.len() {
        let (f, glued) = match args[i].split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (args[i], None),
        };
        if !f.starts_with("--") {
            words.push(args[i]);
            i += 1;
            continue;
        }
        let v = glued.or_else(|| {
            i += 1;
            args.get(i).copied()
        });
        match (f, v) {
            ("--class", Some(v)) => class = Some(v.to_string()),
            ("--output", Some("json")) => json = true,
            ("--output", Some("text")) => json = false,
            _ => {
                eprintln!("aoex families search: usage: aoex families search <word>… [--class suite|product|substrate|utility] [--output text|json]");
                return EXIT_USAGE;
            }
        }
        i += 1;
    }
    let reg = registry_bases().into_iter().map(|(b, fleet)| family_dir(&b, fleet, "ao").join(REGISTRY_FILE)).find(|p| p.is_file());
    let Some(reg) = reg.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| fndn_prim::fleet::Registry::parse(&t).ok()) else {
        eprintln!("aoex families search: the fleet registry (ao's REPOS.toml) is not found — install the platform family first");
        return 1;
    };
    let env = Env::from_process();
    let hits = catalogue::search(&reg, &words, class.as_deref(), &|f| resolve(&env, f).is_some());
    if json {
        println!("{}", serde_json::to_string(&hits).unwrap_or_else(|_| "[]".into()));
    } else {
        for h in &hits {
            println!("{}\t{}\t{}\t{}\t{}\t{}", h.family, h.class, h.edition, if h.suite.is_empty() { "-" } else { &h.suite }, if h.installed { "installed" } else { "-" }, h.what);
        }
        if hits.is_empty() {
            eprintln!("aoex families search: no installable family holds {}", words.join(" "));
        }
    }
    0
}

/// stdout is JSON (agent mode or AO_OUTPUT=json)
fn json_output() -> bool {
    let mode = base_cli_common::agent_mode::AgentMode::detect_from(&base_cli_common::agent_mode::EnvProbe::real());
    matches!(mode.output, base_cli_common::agent_mode::OutputFormat::Json)
}

/// THE NOTICE OF A NEWER RELEASE (gaps A7, A20, `notice.rs`): after the
/// command, once a day, only at a terminal and never in agent mode
fn say_notice() {
    use std::io::IsTerminal;
    if !std::io::stderr().is_terminal() || base_cli_common::agent_mode::AgentMode::detect_from(&base_cli_common::agent_mode::EnvProbe::real()).is_agent() {
        return;
    }
    let env = |k: &str| std::env::var(k).ok();
    let home = fndn_prim::place::home_given(&env);
    if !notice::enabled(home.as_deref()) {
        return;
    }
    let Some(src) = notice::source(home.as_deref()) else { return };
    let stamp = env("AO_NOTICE_STAMP")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| env("HOME").filter(|h| !h.is_empty()).map(|h| std::path::PathBuf::from(h).join(".ao").join("notice-day")));
    let Some(stamp) = stamp else { return };
    if let Some(l) = notice::due(env!("AO_RELEASE"), &src, &stamp, notice::today()) {
        eprintln!("{l}");
    }
}

/// THE CURRENT NAMED CONTEXT (gap A16, `context.rs`): its AO_HOME, AO_DATA,
/// AO_SESSION_FILE and AO_FLEET_ROOT where the environment carries none —
/// before the estate's config is read, so that estate's ao.env applies.
fn apply_context() {
    match context::to_apply(&|k| std::env::var(k).ok()) {
        Ok(keys) => {
            for (k, v) in keys {
                std::env::set_var(k, v);
            }
        }
        Err(m) => eprintln!("aoex: {m}"),
    }
}

/// `aoex context list | show [<name>] | use <name>|none | add <name> --home …
/// | delete <name>`, every change with `--dry-run true`
fn context_command(args: &[&str]) -> u8 {
    let env = |k: &str| std::env::var(k).ok();
    let Some(dir) = context::dir(&env) else {
        eprintln!("aoex context: neither AO_CONTEXTS_DIR nor HOME is set");
        return EXIT_USAGE;
    };
    // the words, then the flags (`--name value` or `--name=value`)
    let words: Vec<&str> = args.iter().copied().take_while(|a| !a.starts_with("--")).collect();
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut rest = args[words.len()..].iter();
    while let Some(a) = rest.next() {
        let Some(f) = a.strip_prefix("--") else {
            eprintln!("aoex context: `{a}` after the flags — the name comes before them");
            return EXIT_USAGE;
        };
        let (f, v) = match f.split_once('=') {
            Some((f, v)) => (f.to_string(), v.to_string()),
            None => match rest.next() {
                Some(v) => (f.to_string(), v.to_string()),
                None => {
                    eprintln!("aoex context: --{f} needs a value");
                    return EXIT_USAGE;
                }
            },
        };
        flags.push((f, v));
    }
    let flag = |n: &str| flags.iter().rev().find(|(f, _)| f == n).map(|(_, v)| v.clone());
    let dry = match flag("dry-run").as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(v) => {
            eprintln!("aoex context: --dry-run takes true or false, not {v}");
            return EXIT_USAGE;
        }
    };
    let allowed: &[&str] = match words.first().copied() {
        Some("add") => &["home", "data", "session-file", "fleet-root", "dry-run"],
        Some("use" | "remove") => &["dry-run"],
        _ => &[],
    };
    if let Some((f, _)) = flags.iter().find(|(f, _)| !allowed.contains(&f.as_str())) {
        eprintln!("aoex context: --{f} is no parameter of `aoex context {}`", words.join(" "));
        return EXIT_USAGE;
    }
    let cur = context::current(&dir, &env);
    match words.as_slice() {
        [] | ["list"] => {
            for n in context::names(&dir) {
                let keys = context::read(&dir, &n).unwrap_or_default();
                let get = |k: &str| keys.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or_default();
                println!("{}\t{n}\t{}\t{}", if cur.as_deref() == Some(n.as_str()) { "*" } else { "" }, get("AO_HOME"), get("AO_DATA"));
            }
            0
        }
        ["show"] | ["show", _] => {
            let Some(name) = words.get(1).map(|s| s.to_string()).or(cur.clone()) else {
                println!("no current context (the environment and the estate's ao.env decide)");
                return 0;
            };
            match context::read(&dir, &name) {
                Some(keys) => {
                    println!("context {name}{}", if cur.as_deref() == Some(name.as_str()) { " (current)" } else { "" });
                    for (k, v) in keys {
                        let over = std::env::var(&k).ok().filter(|e| !e.is_empty() && *e != v);
                        println!("  {k}={v}{}", over.map(|e| format!("   (the environment says {e} and wins)")).unwrap_or_default());
                    }
                    0
                }
                None => {
                    eprintln!("aoex context show: no context {name} in {}", dir.display());
                    EXIT_USAGE
                }
            }
        }
        ["use", name] => {
            if *name != "none" && context::read(&dir, name).is_none() {
                eprintln!("aoex context use: no context {name} in {} — `aoex context add {name} --home <dir>`", dir.display());
                if let Some(l) = suggest::line("aoex context use ", &suggest::near(name, &context::names(&dir))) {
                    eprintln!("aoex: {l}");
                }
                return EXIT_USAGE;
            }
            if dry {
                println!("DRY RUN — aoex context use: the current context would be {name}");
                return 0;
            }
            let r = if *name == "none" {
                std::fs::remove_file(dir.join("current")).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
            } else {
                context::write_private(&dir.join("current"), &format!("{name}\n"))
            };
            match r {
                Ok(()) => {
                    println!("current context: {name}");
                    0
                }
                Err(e) => {
                    eprintln!("aoex context use: {}: {e}", dir.display());
                    1
                }
            }
        }
        ["add", name] => {
            if !context::valid_name(name) {
                eprintln!("aoex context add: `{name}` is no context name (letters, digits, . _ -; not none)");
                return EXIT_USAGE;
            }
            let Some(home) = flag("home") else {
                eprintln!("aoex context add: --home <dir> is required (the estate's AO_HOME)");
                return EXIT_USAGE;
            };
            let mut keys = vec![("AO_HOME".to_string(), home)];
            for (f, k) in [("data", "AO_DATA"), ("session-file", "AO_SESSION_FILE"), ("fleet-root", "AO_FLEET_ROOT")] {
                if let Some(v) = flag(f) {
                    keys.push((k.to_string(), v));
                }
            }
            let file = dir.join(format!("{name}.env"));
            let verb = if file.exists() { "replaced" } else { "added" };
            if dry {
                println!("DRY RUN — aoex context add: {} would be {verb}:\n{}", file.display(), context::render(&keys));
                return 0;
            }
            match context::write_private(&file, &context::render(&keys)) {
                Ok(()) => {
                    println!("context {name} {verb} ({}) — `aoex context use {name}`", file.display());
                    0
                }
                Err(e) => {
                    eprintln!("aoex context add: {}: {e}", file.display());
                    1
                }
            }
        }
        ["remove", name] => {
            let file = dir.join(format!("{name}.env"));
            if !context::valid_name(name) || !file.is_file() {
                eprintln!("aoex context remove: no context {name} in {}", dir.display());
                return EXIT_USAGE;
            }
            let was_current = std::fs::read_to_string(dir.join("current")).is_ok_and(|c| c.trim() == *name);
            if dry {
                println!("DRY RUN — aoex context remove: {} would be removed{}", file.display(), if was_current { ", and no context would be current" } else { "" });
                return 0;
            }
            let r = std::fs::remove_file(&file).and_then(|_| if was_current { std::fs::remove_file(dir.join("current")) } else { Ok(()) });
            match r {
                Ok(()) => {
                    println!("context {name} removed{}", if was_current { " (no context is current now)" } else { "" });
                    0
                }
                Err(e) => {
                    eprintln!("aoex context remove: {e}");
                    1
                }
            }
        }
        _ => {
            eprintln!("aoex context: usage: aoex context list | show [<name>] | use <name>|none | add <name> --home <dir> [--data <dir>] [--session-file <file>] [--fleet-root <dir>] | delete <name> — a change with --dry-run true");
            EXIT_USAGE
        }
    }
}

/// THE ESTATE'S ROOTS FROM ITS CONFIG (user-ruled 2026-09-27: "AO_DATA has
/// to be defined during installation of ao and stored in the configs").
/// The installation records AO_HOME and AO_DATA in `$AO_HOME/config/ao.env`;
/// the dispatcher reads it — at `$AO_HOME`, else at a directory above this
/// binary (it lives in `$AO_HOME/bin`, or `$AO_HOME/aoex/bin` resolved) — and
/// sets each key the environment does not already carry, so every plugin
/// it starts sees the estate's own roots. A value in the environment wins.
/// The benchmarks' settings are never ao.env's ([`from_estate_config`]).
fn load_estate_config() {
    use std::path::PathBuf;
    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(h) = fndn_prim::place::home_given(&|k| std::env::var(k).ok()) {
        homes.push(PathBuf::from(h));
    }
    if let Ok(exe) = std::env::current_exe() {
        homes.extend(exe.ancestors().skip(1).map(PathBuf::from));
    }
    let Some(text) = homes
        .iter()
        .map(|h| h.join("config").join("ao.env"))
        .find(|f| f.is_file())
        .and_then(|f| std::fs::read_to_string(f).ok())
    else {
        return;
    };
    // the fleet's one env dialect (fndn_prim::read::EnvMap: the last
    // assignment wins, matched quotes only, `export `, an inline ` #` comment)
    for (k, v) in fndn_prim::read::EnvMap::parse(&text).iter() {
        if from_estate_config(k) && std::env::var_os(k).is_none_or(|x| x.is_empty()) {
            std::env::set_var(k, v);
        }
    }
}

/// WHAT A DISPATCHER ABOVE THIS ONE SET FROM THE LAYERS of the environment
/// settings was for ITS family (`cfgs_lib::envlayers`): taken out before
/// the estate's configuration is read, so this call's family gets its own.
/// A variable changed since is the caller's and stays.
fn drop_layered() {
    let env = |k: &str| std::env::var(k).ok();
    for k in cfgs_lib::envlayers::inherited(&env) {
        std::env::remove_var(k);
    }
    std::env::remove_var(cfgs_lib::envlayers::MARK);
}

/// THE ENVIRONMENT SETTINGS A FAMILY'S COMMAND GETS over the host's lines:
/// the family's own value, the running product's, the account's — and the
/// mark naming them. Nothing where no layer holds a value.
fn layered_env(family: &str) -> Vec<(String, String)> {
    let env = |k: &str| std::env::var(k).ok();
    let (Some(home), Some(data)) = (fndn_prim::place::home_given(&env), env("AO_DATA").filter(|d| !d.trim().is_empty())) else {
        return Vec::new();
    };
    let data = std::path::PathBuf::from(data);
    let (caller, suite) = (cfgs_lib::layers::run_caller(), fndn_prim::suite::marked(&env));
    let run = cfgs_lib::layers::Run { suite: suite.as_deref(), caller: caller.as_deref() };
    let set = cfgs_lib::envlayers::project(&home, &data, family, run, &|| account(&home, &data), &env);
    if set.is_empty() {
        return Vec::new();
    }
    let mark = serde_json::to_string(&set).unwrap_or_default();
    set.into_iter().chain([(cfgs_lib::envlayers::MARK.to_string(), mark)]).collect()
}

/// THE SUITE A CALL WAS STARTED THROUGH ([`fndn_prim::suite::RUN_ENV`]): its settings are the defaults of
/// everything that runs under it. The outermost suite stays; one that is not installed here gives none.
fn mark_suite(suite: &str) {
    let env = |k: &str| std::env::var(k).ok();
    if fndn_prim::suite::marked(&env).is_none() && fndn_prim::place::home_given(&env).is_some_and(|h| h.join(suite).is_dir()) {
        std::env::set_var(fndn_prim::suite::RUN_ENV, suite);
    }
}

/// A mark that names no suite, or none installed here, is left out for the whole call, and said.
fn check_suite_mark() {
    let env = |k: &str| std::env::var(k).ok();
    if fndn_prim::suite::marked(&env).is_none() {
        return;
    }
    let home = fndn_prim::place::home_given(&env).unwrap_or_default();
    if let Err(why) = cfgs_lib::layers::run_suite(&home, &cfgs_lib::layers::Deps::installed(&home)) {
        eprintln!("aoex: warning: {why}");
        std::env::remove_var(fndn_prim::suite::RUN_ENV);
    }
}

/// The account of this call: the session's, or the operating-system user on
/// an estate without accounts.
fn account(home: &std::path::Path, data: &std::path::Path) -> Option<String> {
    let users = usrl_lib::users_file_in(data);
    if users.is_file() {
        let roles = std::env::var("AO_ROLES_FILE").ok().filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| home.join("config").join("roles.yaml"));
        let auth = usrl_lib::Auth::with_paths(users, roles);
        if auth.enrolled() {
            return usrl_lib::current_session().and_then(|t| auth.session(&t)).map(|i| i.user);
        }
    }
    Some(cfgs_lib::stores::local_user())
}

/// IS A KEY OF `config/ao.env` SET FOR THE PLUGINS: an `AO_` key — not one
/// of the benchmarks' settings (`AO_BENCH_*`: the family bnch's
/// `config/bnch/bench.env` and the families' own bench files; the bench
/// store's `AO_BENCH_STORE` line in ao.env, its former place, is not read).
fn from_estate_config(key: &str) -> bool {
    key.starts_with("AO_") && !key.starts_with("AO_BENCH_")
}

/// THE CALLER'S COMMAND-LINE SESSION. `aoex usrm login` keeps the session
/// in ao-user's session file — `AO_SESSION_FILE`, else
/// `~/.ao/session` (per person), mode 0600; the location, and the
/// one-time move of a session an older release kept in
/// `~/.config/ao/session`, are ao-user's (`usrl_lib::read_session_file`).
/// When the environment carries no AO_SESSION, the dispatcher hands the
/// file's session to the plugin as AO_SESSION, so every command — and every
/// run a workflow engine starts for it — knows who is asking. A file others
/// may read is ignored (the session is a credential); AO_SESSION in the
/// environment wins.
fn load_session() {
    if std::env::var_os("AO_SESSION").is_some_and(|s| !s.is_empty()) {
        return;
    }
    if let Some(t) = session_from_file() {
        std::env::set_var("AO_SESSION", t);
    }
}

fn session_from_file() -> Option<String> {
    match usrl_lib::read_session_file() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("aoex: {e} — ignored (`aoex usrm login` again)");
            None
        }
    }
}

#[cfg(test)]
mod session_tests {
    // the dispatcher picks the session file up; AO_SESSION wins; a file
    // others may read is ignored
    #[test]
    fn the_session_file_becomes_ao_session() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("session");
        std::fs::write(&f, "tok-file\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        std::env::set_var("AO_SESSION_FILE", &f);
        std::env::remove_var("AO_SESSION");
        super::load_session();
        assert_eq!(std::env::var("AO_SESSION").unwrap(), "tok-file");
        std::env::set_var("AO_SESSION", "tok-env");
        super::load_session();
        assert_eq!(std::env::var("AO_SESSION").unwrap(), "tok-env");
        std::env::remove_var("AO_SESSION");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(super::session_from_file(), None);
        }
        std::env::remove_var("AO_SESSION_FILE");
    }
}

/// Extract the dispatcher's own flags from the leading args — `--elapsed`
/// / `-e` and `--ask`, in any order before the plugin name. Returns
/// `(elapsed, ask, remaining_args)`; a flag after the plugin name is the
/// plugin's.
fn extract_leading<'a>(args: &[&'a str]) -> (bool, bool, Vec<&'a str>) {
    let (mut elapsed, mut ask) = (false, false);
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--elapsed" | "-e" => elapsed = true,
            "--ask" => ask = true,
            "--query" if i + 1 < args.len() => {
                let _ = QUERY.set(args[i + 1].to_string());
                i += 1;
            }
            q if q.starts_with("--query=") => {
                let _ = QUERY.set(q["--query=".len()..].to_string());
            }
            _ => break,
        }
        i += 1;
    }
    (elapsed, ask, args[i..].to_vec())
}

#[cfg(test)]
mod leading_tests {
    #[test]
    fn the_dispatchers_flags_lead_in_any_order() {
        assert_eq!(super::extract_leading(&["--ask", "-e", "user", "add"]), (true, true, vec!["user", "add"]));
        assert_eq!(super::extract_leading(&["user", "--ask"]), (false, false, vec!["user", "--ask"]));
        assert_eq!(super::extract_leading(&["--elapsed", "user"]), (true, false, vec!["user"]));
        assert_eq!(super::extract_leading(&["--query", "a.b", "-e", "user"]), (true, false, vec!["user"]), "--query takes its value");
    }
}

fn run(args: &[&str], elapsed: bool, started: Instant) -> u8 {
    // A FAMILY RENAMED WITH AN ALIAS: the old name still works for one
    // release, says the new name on stderr, and runs as the new one.
    // While only the OLD program is there (a node before its upgrade, a
    // tree before the rename's sweep), the old name runs as itself.
    if let Some(new) = aliased_family(args).filter(|new| !old_program_only(args[0], new)) {
        eprintln!("aoex {}: the family {} is now {new} — `aoex {new} {}` (the old name goes after one release)", args[0], args[0], args[1..].join(" "));
        let mut a: Vec<&str> = vec![new];
        a.extend_from_slice(&args[1..]);
        return run(&a, elapsed, started);
    }
    // Bare `aoex` or `aoex --help`: print help.
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        print_help();
        return 0;
    }

    // SHELL COMPLETION (gap A11): `aoex completion <shell>` writes the
    // script; the hidden `aoex __complete <words…>` answers it (complete.rs)
    // USER ALIASES (gap A14): `aoex alias …` (alias.rs)
    if args[0] == "alias" || args[0] == "aliases" {
        return alias_command(&args[1..]);
    }
    // NAMED CONTEXTS (gap A16): `aoex context …` (context.rs)
    if args[0] == "context" || args[0] == "contexts" {
        return context_command(&args[1..]);
    }
    if args[0] == "completion" {
        return completion_command(&args[1..]);
    }
    if args[0] == "__complete" {
        return complete_words(&args[1..]);
    }

    // `aoex --version` / `-V`.
    // the release it was built from (build.rs: the checkout's cohort tag)
    if args[0] == "--version" || args[0] == "-V" {
        println!("aoex {}", env!("AO_RELEASE"));
        return 0;
    }

    // `aoex list plugins` / `aoex plugin path <n>` — and `aoex plugin
    // list`, the other order of `list plugins` (the object in either
    // number: `list plugin`, `plugins list`)
    if args[0] == "list" || args[0] == "plugin" || args[0] == "plugins" {
        return plugin_subcommand(args, elapsed, started);
    }

    // THE MCP SERVER (MAIN ruling 2026-12-22, obsv gap analysis 4.2.6: ONE
    // server in the shared router for every family): `aoex mcp …` is aoex's
    // own command, run by its binary ao-mcp, installed beside aoex — never
    // a family, never installed on demand (no family may be named mcp).
    if args[0] == MCP_WORD {
        return mcp_word(&args[1..], elapsed, started);
    }

    // The GENERAL commands (user-ruled 2026-08-07/08): functionality
    // aoex implements FOR every package, callable BOTH ways —
    // the general form `aoex <general-cmd> --package <family> [args…]`
    // handled here (the ONLY form before the family is installed —
    // the installation-time spelling), and the family-scoped form
    // `aoex <family> <general-cmd> [args…]`, which is plain plugin
    // dispatch reaching the same hidden verb once installed. The families do not
    // own these commands; aoex does, and it drives each family
    // binary's internal introspection seam (a hidden verb of the same
    // name) to do the work — delegation keeps the dispatcher
    // dependency-free. Run from the package checkout: outputs land at
    // the conventional relative paths (specs/run/cli/cli.yaml, cli/man).
    if args[0] == "gen-specs-cli" || args[0] == "gen-man" || args[0] == "keygen" {
        return general_command(args[0], &args[1..], elapsed, started);
    }

    // THE ESTATE VERBS (user-ruled 2026-10-20: "no aoex install --family <family>;
    // for example aoex install --family prot; aoex install|uninstall|... ao is
    // invalid. aoex.sh install <family> (including ao) is valid"):
    // `aoex install|uninstall|update|verify|rebuild|build --family <family>
    // [--category <category>]` runs the sdlc family's card of that name with
    // FAMILY=<family>, through the workflow engine — the card is the
    // implementation.
    if ESTATE_VERBS.contains(&args[0]) {
        return estate_verb(args[0], &args[1..], None, elapsed, started);
    }
    // THE FAMILY FORM of the estate verbs: `aoex <family> install --category
    // <category>` is `aoex install --family <family> --category <category>`
    // (the family binary has no such verb)
    if let Some(a) = family_estate_form(args) {
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        return estate_verb(a[0], &a[1..], Some(args[0]), elapsed, started);
    }

    // THE INSTALL MODULE'S OWN WORDS (2026-10-31): `aoex families …` (what
    // can be installed, by class and purpose; what is installed) and `aoex
    // licence …` (the edition's licence) are the install module's commands —
    // the sdlc family's (`aoex-sdlc families|licence …`).
    // THE CATALOGUE SEARCH (gap A5): `aoex families search …` is aoex's own
    // reading of the registry; the other `families` words are the module's
    if args[0] == "families" && args.get(1) == Some(&"search") {
        return families_search(&args[2..]);
    }
    if INSTALL_WORDS.contains(&args[0]) {
        return install_module_word(args[0], &args[1..], elapsed, started);
    }

    // A RENAMED FAMILY is refused by its old name, with the new one.
    if let Some(refusal) = renamed_family(args) {
        eprintln!("{refusal}");
        return 2;
    }

    // THE TRANSLATE COMMAND of the platform family (user 2026-10-26: "put
    // all translation work into a translate command of ao which could be
    // run on demand for different languages and options"): ao's verbs are
    // top-level, so it is `aoex translate …` — the ao driver's verb
    // (`scripts/aoex.sh ao translate …`), which runs a real run (`--yes`)
    // through the workflow engine with the card ao/translate.
    if args[0] == AO_TRANSLATE {
        return translate_verb(&args[1..], elapsed, started);
    }

    // D17 — BOTH PROVIDER FORMS (user-ruled 2026-10-19: "aoex prvd <family>
    // or aoex <family> prvd should both be supported"): `aoex <family> prvd
    // …` is `aoex prvd <family> …` — one rule here, no `prvd` subcommand in
    // each family CLI, and it works for a family installed later.
    let rewritten = match prvd_form(args) {
        Some(Ok(a)) => Some(a),
        Some(Err(m)) => {
            eprintln!("aoex: {m}");
            return EXIT_USAGE;
        }
        None => None,
    };
    let args: Vec<&str> = match &rewritten {
        Some(a) => a.iter().map(String::as_str).collect(),
        None => args.to_vec(),
    };

    // A SUITE: its products' commands, merged (see `suite_dispatch`)
    match suite_dispatch(&Env::from_process(), &args) {
        // the member's call — a family like any other, and maybe a suite itself
        Ok(Some(member)) => {
            let member: Vec<&str> = member.iter().map(String::as_str).collect();
            return run(&member, elapsed, started);
        }
        Ok(None) => {}
        Err(code) => return code,
    }

    // Everything else: dispatch to a plugin.
    let plugin_name = args[0];
    let plugin_args = &args[1..];

    let env = Env::from_process();
    // A USER ALIAS (gap A14): only a name no family resolves to; expanded once
    if resolve(&env, plugin_name).is_none() && !ALIASED.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(command) = account_aliases().into_iter().find(|(n, _)| n == plugin_name).map(|(_, c)| c) {
            return match alias::expand(&command, plugin_args) {
                Ok(words) => {
                    ALIASED.store(true, std::sync::atomic::Ordering::Relaxed);
                    let w: Vec<&str> = words.iter().map(String::as_str).collect();
                    run(&w, elapsed, started)
                }
                Err(m) => {
                    eprintln!("aoex: the alias {plugin_name} (`{command}`): {m} — `aoex alias set {plugin_name} --command …`");
                    EXIT_USAGE
                }
            };
        }
    }
    // ON-DEMAND INSTALL (user-ruled 2026-10-31: "if, for example, prot is
    // selected and a command is run, then an installation can take place"):
    // a family not installed is handed to the install module, which installs
    // it and its closure when the edition, the licence and the setting
    // ao.install.on-demand allow — then the call goes on unchanged.
    let resolved = match resolve(&env, plugin_name) {
        Some(r) => r,
        None => match on_demand(&env, plugin_name) {
            OnDemand::Installed => match resolve(&Env::from_process(), plugin_name) {
                Some(r) => r,
                None => {
                    eprintln!("aoex: {plugin_name} was installed, but aoex-{plugin_name} is still not found");
                    return EXIT_PLUGIN_NOT_FOUND;
                }
            },
            OnDemand::Stop(code) => return code,
            OnDemand::NotAFamily => {
                eprintln!(
                    "aoex: plugin not found: aoex-{plugin_name}\n\
                     searched: ${envvar} (unset or no match), {install}, $PATH",
                    envvar = aoex::AO_PLUGIN_DIR_ENV,
                    install = env.effective_install_dir().display(),
                );
                // DID YOU MEAN (gap A21): the nearest families and own commands
                if let Some(l) = suggest::line("aoex ", &suggest::near(plugin_name, &suggestion_names(&env))) {
                    eprintln!("aoex: {l}");
                }
                return EXIT_PLUGIN_NOT_FOUND;
            }
        },
    };

    // PLUGIN INTEGRITY AT DISPATCH (gap A8; the setting aoex.plugins.verify =
    // dispatch, off by default): a binary that is not the one recorded is refused
    if let Some(home) = fndn_prim::place::home_given(&|k| std::env::var(k).ok()) {
        if integrity::at_dispatch(Some(&home)) {
            if let Err(m) = integrity::check_dispatch(&home, plugin_name, &resolved.path) {
                eprintln!("aoex: {m}");
                return 126;
            }
        }
    }

    // `--ask`: the missing musts asked for at the terminal (ask.rs); without
    // a terminal an error naming them — never a wait
    let asked: Vec<String> = if ASK.load(std::sync::atomic::Ordering::Relaxed) {
        match ask::complete(&resolved.path, plugin_name, plugin_args) {
            ask::Asked::Run(a) => a,
            ask::Asked::Stop(code) => return code,
        }
    } else {
        plugin_args.iter().map(|x| x.to_string()).collect()
    };

    // `--query` (gap A13): the expression is checked before the command runs;
    // the family is asked for JSON, its stdout read into a file of its own
    let query: Option<(query::Node, std::path::PathBuf)> = match QUERY.get() {
        None => None,
        Some(e) => match query::parse(e) {
            Ok(n) => {
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                Some((n, std::env::temp_dir().join(format!("aoex-query-{}-{nanos}.out", std::process::id()))))
            }
            Err(m) => {
                eprintln!("aoex --query: `{e}`: {m}");
                return EXIT_USAGE;
            }
        },
    };
    let stdout = match &query {
        None => Stdio::inherit(),
        Some((_, f)) => match std::fs::File::create(f) {
            Ok(file) => Stdio::from(file),
            Err(e) => {
                eprintln!("aoex --query: {}: {e}", f.display());
                return 1;
            }
        },
    };
    let mut cmd = Command::new(&resolved.path);
    cmd.args(&asked).envs(layered_env(plugin_name)).stdin(Stdio::inherit()).stdout(stdout).stderr(Stdio::inherit());
    if query.is_some() {
        cmd.env("AO_OUTPUT", "json");
    }
    let status = child::status(&mut cmd);
    if let Some((node, file)) = &query {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let _ = std::fs::remove_file(file);
        let ok = status.as_ref().is_ok_and(|s| s.success());
        if !ok {
            print!("{text}");
        } else {
            match query::read_output(&text).and_then(|v| query::eval(node, &v)) {
                Ok(v) => println!("{}", serde_json::to_string(&v).unwrap_or_default()),
                Err(m) => {
                    eprintln!("aoex --query: aoex {plugin_name}: {m}");
                    return 1;
                }
            }
        }
    }

    let code = match status {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!(
                "aoex: failed to exec {}: {}",
                resolved.path.display(),
                e
            );
            return 1;
        }
    };

    // DID YOU MEAN, inside a family (gap A21): a usage error (2) whose line
    // has a command word the family's command tree does not know
    if code == EXIT_USAGE && !json_errors() {
        let home = fndn_prim::place::home_given(&|k| std::env::var(k).ok());
        // a call that asks for help changes nothing, a mistyped one too: the
        // cached spec is read, none is written
        let read = |b: &std::path::Path| ask::spec_of(b);
        let spec = if asks_help(&asked) {
            complete::spec_unwritten(home.as_deref(), plugin_name, &resolved.path, &read)
        } else {
            complete::spec_cached(home.as_deref(), plugin_name, &resolved.path, &read)
        };
        if let Some(spec) = spec {
            let words: Vec<&str> = asked.iter().map(String::as_str).collect();
            if let Some((path, typed, names)) = suggest::unknown_word(&spec, &words) {
                let prefix = format!("aoex {plugin_name} {}", path.iter().map(|w| format!("{w} ")).collect::<String>());
                if let Some(l) = suggest::line(&prefix, &names) {
                    eprintln!("aoex: `{typed}` is no command of aoex {plugin_name} {} — {l}", path.join(" ").trim());
                }
            }
        }
    }

    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
}

/// the errors are JSON (agent mode): no prose line is added to them
fn json_errors() -> bool {
    let mode = base_cli_common::agent_mode::AgentMode::detect_from(&base_cli_common::agent_mode::EnvProbe::real());
    matches!(mode.errors, base_cli_common::agent_mode::ErrorFormat::Json)
}

/// does the call ask for help (`-h`, `--help` before a `--`)?
fn asks_help(argv: &[String]) -> bool {
    argv.iter().take_while(|a| *a != "--").any(|a| a == "-h" || a == "--help")
}

/// the names a mistyped first word is compared with: the families and aoex's own commands
fn suggestion_names(env: &Env) -> Vec<String> {
    let mut v = completion_families(env);
    v.extend(complete::OWN_WORDS.iter().filter(|w| !w.starts_with('-')).map(|w| w.to_string()));
    v
}

/// THE FAMILY THAT OWNS INSTALLING — its command `aoex-<owner>` carries the
/// install module (ao-sdlc lib/install, crate sdlc-install): the gate,
/// on-demand install, `families` and `licence`. The sdlc family since the
/// rename round, phase R3 (2026-10-31; the platform family's before).
const INSTALL_OWNER: &str = "sdlc";

/// The platform family: installed from its checkout (`scripts/aoex.sh
/// install ao`), never on demand.
const PLATFORM: &str = "ao";

/// FAMILIES RENAMED: `aoex <old> …` is refused by name, pointing at the new
/// one (no alias — a family has one name).
const RENAMED_FAMILIES: &[(&str, &str)] = &[
    ("dvop", "sdlc"),
    // user 2026-12-08: the family user is split into usrl (the user library,
    // no commands) and usrm (user management, every command of user's); its
    // one release as an alias is over
    ("user", "usrm"),
    // user 2026-12-22 and 2026-12-23: the GUI family is guip (the gui product), the family of
    // packages is pkgm, the one of package containers is pkct; their one release as an alias is over
    ("fgui", "guip"), // RENAME-KEEP
    ("pkmg", "pkgm"), // RENAME-KEEP
    ("ctnr", "pkct"), // RENAME-KEEP
    // user 2026-12-23: the suites uars and idas are iams, Identity and Access Management; their one release as an alias is over
    ("uars", "iams"), // RENAME-KEEP
    ("idas", "iams"), // RENAME-KEEP
];

/// FAMILIES RENAMED WITH AN ALIAS for one release: `aoex <old> …` runs as
/// `aoex <new> …` and says the new name (the suite obss is mobs, user
/// 2026-12-05: "keeps working as an alias for one release").
const ALIASED_FAMILIES: &[(&str, &str)] = &[
    ("obss", "mobs"),
    // the suite idau was uars (user 2026-12-13), and is iams with it (user 2026-12-23)
    ("idau", "iams"),
    // user 2026-12-05: idnt is idpr (the identity provider interface), iris is idra (identity provider Rauthy)
    ("idnt", "idpr"),
    ("iris", "idra"),
    // user 2026-12-16: the parts of the suite icts have new names; the old ones run as the new ones for one release
    ("icas", "asim"), // RENAME-KEEP (icas was icam until 2026-12-20: the name of today)
    ("icsv", "icsm"), // RENAME-KEEP
    ("ifas", "asfm"), // RENAME-KEEP (ifas was icaf until 2026-12-20)
    ("ifsv", "icsf"), // RENAME-KEEP
    ("iclc", "iclm"), // RENAME-KEEP
    // user 2026-12-20: the asset families and the estate inventory have new names; the old ones run as the new ones for one release
    ("pasm", "aspm"), // RENAME-KEEP
    ("uasm", "asum"), // RENAME-KEEP
    ("icam", "asim"), // RENAME-KEEP
    ("icaf", "asfm"), // RENAME-KEEP
    ("sprm", "asrm"), // RENAME-KEEP
    ("invt", "estm"), // RENAME-KEEP
];

/// The new name of an aliased old family name, or None.
fn aliased_family(args: &[&str]) -> Option<&'static str> {
    ALIASED_FAMILIES.iter().find(|(o, _)| Some(o) == args.first()).map(|(_, n)| *n)
}

/// The old name's program is reachable and the new name's is not: the
/// rename has not reached this installation yet, so the old name is no alias
/// here (it runs its own program, unchanged).
fn old_program_only(old: &str, new: &str) -> bool {
    let env = Env::from_process();
    resolve(&env, new).is_none() && resolve(&env, old).is_some()
}

/// `--family OLD` / `--package OLD` of an aliased family: the new name, with
/// the notice — but only where the new family is known and the old one is
/// not (before the rename reaches a tree or a node, the old name is itself).
fn aliased_known(word: &str, known: &[String]) -> Option<&'static str> {
    if known.iter().any(|k| k == word) {
        return None;
    }
    let new = aliased_family(&[word])?;
    known.iter().any(|k| k == new).then_some(new)
}

/// The new name of a refused old family name, or None.
fn renamed_to(word: &str) -> Option<&'static str> {
    RENAMED_FAMILIES.iter().find(|(o, _)| *o == word).map(|(_, n)| *n)
}

/// The refusal of a renamed family's old name: the new command, or None for
/// a name that is not an old one.
fn renamed_family(args: &[&str]) -> Option<String> {
    let old = args.first()?;
    let new = renamed_to(old)?;
    Some(format!("aoex {old}: the family {old} was renamed to {new} — `aoex {new} {}`", args[1..].join(" ")))
}

#[cfg(test)]
mod renamed_tests {
    use super::*;

    #[test]
    fn an_old_family_name_is_refused_and_names_the_new_one() {
        let m = renamed_family(&["dvop", "gate", "list", "--output", "json"]).unwrap(); // old name
        assert!(m.contains("renamed to sdlc") && m.contains("`aoex sdlc gate list --output json`"), "{m}");
        assert!(renamed_family(&["sdlc", "gate", "list"]).is_none());
        assert!(renamed_family(&[]).is_none());
        let u = renamed_family(&["user", "list", "local-accounts"]).unwrap(); // the split family
        assert!(u.contains("renamed to usrm") && u.contains("`aoex usrm list local-accounts`"), "{u}");
        assert!(aliased_family(&["user", "list", "local-accounts"]).is_none(), "user is no alias any more");
        for (old, new) in [("fgui", "guip"), ("pkmg", "pkgm"), ("ctnr", "pkct"), ("uars", "iams"), ("idas", "iams")] { // RENAME-KEEP
            let m = renamed_family(&[old, "show", "config"]).unwrap();
            assert!(m.contains(&format!("the family {old} was renamed to {new} — `aoex {new} show config`")), "{m}");
            assert!(aliased_family(&[old, "show", "config"]).is_none(), "{old} is no alias any more");
        }
    }

    /// No table may send a live name anywhere (a loop, or a refusal of the
    /// live family).
    #[test]
    fn a_live_name_is_never_an_old_one() {
        for (_, new) in RENAMED_FAMILIES {
            assert!(renamed_family(&[new]).is_none(), "{new} is refused");
        }
    }

    #[test]
    fn an_aliased_name_runs_as_the_new_one() {
        assert_eq!(aliased_family(&["obss", "check"]), Some("mobs"));
        assert_eq!(aliased_family(&["mobs", "check"]), None);
        assert_eq!(aliased_family(&["idau", "list", "accounts"]), Some("iams"));
        assert_eq!(aliased_family(&["iams"]), None);
        assert_eq!(aliased_family(&["idnt", "show", "config"]), Some("idpr"));
        assert_eq!(aliased_family(&["iris", "show", "baseline"]), Some("idra"));
        for (old, new) in [("icas", "asim"), ("icsv", "icsm"), ("ifas", "asfm"), ("ifsv", "icsf"), ("iclc", "iclm")] { // RENAME-KEEP
            assert_eq!(aliased_family(&[old, "list", "assets"]), Some(new));
            assert_eq!(aliased_family(&[new, "list", "assets"]), None);
        }
        for (old, new) in [("pasm", "aspm"), ("uasm", "asum"), ("icam", "asim"), ("icaf", "asfm"), ("sprm", "asrm"), ("invt", "estm")] { // RENAME-KEEP
            assert_eq!(aliased_family(&[old, "list", "assets"]), Some(new));
            assert_eq!(aliased_family(&[new, "list", "assets"]), None);
        }
        for (old, new) in ALIASED_FAMILIES {
            assert!(aliased_family(&[new]).is_none(), "{new} is an alias of itself");
            assert!(!RENAMED_FAMILIES.iter().any(|(o, _)| o == old), "{old} is refused and aliased");
        }
    }

    #[test]
    fn an_old_name_is_listed_once() {
        for (i, (old, _)) in RENAMED_FAMILIES.iter().enumerate() {
            assert!(!RENAMED_FAMILIES[i + 1..].iter().any(|(o, _)| o == old), "{old} is listed twice");
        }
    }
}

/// THE MCP SERVER's word: `aoex mcp serve|list tools …`.
const MCP_WORD: &str = "mcp";

/// The MCP server's binary: `ao-mcp`, not `aoex-mcp` — a `$AO_HOME/bin/aoex-<x>`
/// makes `<x>` an installed family (`fndn_prim::place`).
const MCP_BIN: &str = "ao-mcp";

/// WHERE THE MCP SERVER IS: `AO_MCP_BIN`, beside this binary (its real
/// place, `$AO_HOME/aoex/bin`), the install dir, then `$PATH`.
fn mcp_binary(env: &Env) -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("AO_MCP_BIN").filter(|p| !p.is_empty()) {
        return Some(std::path::PathBuf::from(p));
    }
    let name = format!("{MCP_BIN}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(&name)));
    let install = Some(env.effective_install_dir().join(&name));
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(&name)).collect::<Vec<_>>()).unwrap_or_default();
    beside.into_iter().chain(install).chain(path).find(|p| p.is_file())
}

/// `aoex mcp …` → `ao-mcp …`: the MCP server, beside the dispatcher
/// (the dispatcher itself carries no async runtime).
fn mcp_word(args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let env = Env::from_process();
    let Some(m) = mcp_binary(&env) else {
        eprintln!("aoex mcp: the MCP server ({MCP_BIN}) is not installed — it ships with aoex: `scripts/aoex.sh update aoex`");
        return EXIT_PLUGIN_NOT_FOUND;
    };
    let code = match child::status(Command::new(&m).args(args)) {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("aoex mcp: failed to exec {}: {e}", m.display());
            1
        }
    };
    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
}

/// The install module's top-level words (no family may be named like one).
const INSTALL_WORDS: &[&str] = &["families", "licence"];

/// Exit code of a refused install (the module's).
const EXIT_REFUSED: u8 = 3;

/// The install module: aoex-sdlc, found like any family command.
fn install_module(env: &Env) -> Option<aoex::Resolved> {
    resolve(env, INSTALL_OWNER)
}

/// `aoex families|licence …` → `aoex-<owner> families|licence …`.
fn install_module_word(word: &str, args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let env = Env::from_process();
    let Some(m) = install_module(&env) else {
        eprintln!("aoex {word}: the install module (aoex-{INSTALL_OWNER}) is not installed — the platform family is incomplete: `scripts/aoex.sh update ao` (its closure brings {INSTALL_OWNER})");
        return EXIT_PLUGIN_NOT_FOUND;
    };
    let code = match child::status(Command::new(&m.path).arg(word).args(args)) {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("aoex {word}: failed to exec {}: {e}", m.path.display());
            1
        }
    };
    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
}

/// The gate of `aoex install`: 0 admitted, else the module's code.
fn admit(families: &[String]) -> u8 {
    let env = Env::from_process();
    let Some(m) = install_module(&env) else {
        eprintln!("aoex install: the install gate (aoex-{INSTALL_OWNER}) is not installed — the platform family is incomplete: `scripts/aoex.sh update ao` (its closure brings {INSTALL_OWNER})");
        return EXIT_REFUSED;
    };
    // `check admission`: 0 admitted, 3 refused. Any other answer is asked again
    // by the command's earlier name — an install module installed before it
    // had this one knows only that
    // the current form: `--quiet true`, each family by its flag (the bare
    // switch and the positional families are old forms, refused)
    let ask = |words: [&str; 2]| child::status(Command::new(&m.path).args(words).args(["--quiet", "true"]).args(families.iter().flat_map(|f| ["--family", f.as_str()])));
    let said = match ask(["check", "admission"]) {
        Ok(s) if !matches!(s.code(), Some(0 | 3)) => ask(["install", "admit"]),
        r => r,
    };
    match said {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("aoex install: failed to exec {}: {e}", m.path.display());
            EXIT_REFUSED
        }
    }
}

enum OnDemand {
    Installed,
    Stop(u8),
    NotAFamily,
}

/// A word that could name a family (lower-case letters and digits).
fn family_like(name: &str) -> bool {
    !name.is_empty() && name.len() <= 16 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// `aoex <family> …` with no `aoex-<family>`: ask the install module
/// (`aoex-<owner> install on-demand --family <family>`). Its exit: 0 installed, 127
/// not a family (the classic not-found), anything else stops the call with
/// that code (3: refused or declined — it said why).
fn on_demand(env: &Env, name: &str) -> OnDemand {
    if !family_like(name) || name == PLATFORM || std::env::var_os("AO_ON_DEMAND_ACTIVE").is_some() {
        return OnDemand::NotAFamily;
    }
    let Some(m) = install_module(env) else { return OnDemand::NotAFamily };
    match child::status(Command::new(&m.path).args(["install", "on-demand", "--family", name]).env("AO_ON_DEMAND_ACTIVE", name)) {
        Ok(s) => match s.code().unwrap_or(1) {
            0 => OnDemand::Installed,
            127 => OnDemand::NotAFamily,
            c => OnDemand::Stop(c.clamp(1, 255) as u8),
        },
        Err(_) => OnDemand::NotAFamily,
    }
}

/// THE ESTATE VERBS — aoex's own top-level words for the sdlc family's estate
/// cards (`specs/run/wf/base/<verb>.yaml` of ao-sdlc; ao-ao's before the rename round, phase R3). The word after `aoex`
/// is a family id or one of these, so no family may be named like one.
/// (rebuild and build, user 2026-12-04: "build or rebuild or update must be
/// shown; every update can be a partial build" — the family compiled anew
/// and installed, or compiled only, from its checkout or install source)
const ESTATE_VERBS: &[&str] = &["install", "uninstall", "update", "verify", "rebuild", "build"];

/// The estate verbs a family may also be named before: no family binary has
/// an `install` or `uninstall` of its own but the install module's owner
/// (`aoex sdlc install on-demand|licence`) and prvd's removal of a provider
/// (`aoex prvd uninstall`). `update`, `verify`, `rebuild` and `build` stay
/// the families' own verbs (prot verify, vvft update, dmsp rebuild, vcft build …).
///
/// BOTH ORDERS: for these commands `aoex <verb> <family>` is `aoex <family>
/// <verb>` ([`both_orders`]), a full form like `--family <family>`.
const FAMILY_FORM_VERBS: &[&str] = &["install", "uninstall"];

/// `aoex <family> install|uninstall [args…]` → `[verb, --family, family, args…]`;
/// None when the call is not that form (the owner of installing, a flag or an
/// aoex word first).
fn family_estate_form(args: &[&str]) -> Option<Vec<String>> {
    if args.len() < 2 || !FAMILY_FORM_VERBS.contains(&args[1]) {
        return None;
    }
    let first = args[0];
    let fam = first.strip_prefix("ao-").unwrap_or(first);
    if first.starts_with('-') || fam == INSTALL_OWNER || ESTATE_VERBS.contains(&fam) || INSTALL_WORDS.contains(&fam)
        || matches!(fam, "list" | "plugin" | "plugins" | "help" | "prvd" | "gen-specs-cli" | "gen-man" | "keygen" | AO_TRANSLATE)
    {
        return None;
    }
    let mut out = vec![args[1].to_string(), "--family".to_string(), first.to_string()];
    out.extend(args[2..].iter().map(|a| a.to_string()));
    Some(out)
}

/// Is `aoex <verb> <family>` the same command as `aoex <family> <verb>`? Only
/// where the family form is the estate command: asked of the family form's own
/// rule, so the two orders can never mean two different things.
fn both_orders(verb: &str, family: &str) -> bool {
    family_estate_form(&[family, verb]).is_some()
}

#[cfg(test)]
mod family_estate_form_tests {
    use super::{both_orders, family_estate_form, ESTATE_VERBS};

    /// The second order is taken exactly where the first one is the estate
    /// command: install and uninstall, but for the families whose own command
    /// has that name; the other four are commands of families themselves.
    #[test]
    fn both_orders_only_where_the_family_form_is_the_estate_verb() {
        for verb in ESTATE_VERBS {
            let two = matches!(*verb, "install" | "uninstall");
            for fam in ["prot", "ao-prot", "bnch"] {
                assert_eq!(both_orders(verb, fam), two, "{verb} {fam}");
            }
            for own in ["sdlc", "ao-sdlc", "prvd"] {
                assert!(!both_orders(verb, own), "{verb} {own}: a command of the family itself");
            }
        }
    }

    /// THE GATE: a family with an `install` or `uninstall` of its own (its
    /// command line says so) would be two commands in two orders — only the
    /// families named here have one, and for them the second order is refused.
    #[test]
    fn no_family_has_an_install_of_its_own_unknown_to_the_router() {
        let fleet = super::fleet_root(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        for (fam, dir) in super::fleet_checkouts(&fleet).into_iter().filter(|(f, _)| f != "aoex") {
            let Ok(t) = std::fs::read_to_string(dir.join("specs/run/cli/cli.yaml")) else { continue };
            let spec: serde_yaml::Value = serde_yaml::from_str(&t).unwrap_or_default();
            for verb in super::FAMILY_FORM_VERBS {
                if spec.get("commands").and_then(|c| c.get(*verb)).is_some() {
                    assert!(!both_orders(verb, &fam), "{fam} has its own command {verb}: name it in family_estate_form");
                }
            }
        }
    }

    #[test]
    fn the_family_form_is_the_estate_verb() {
        let ok = |a: &[&str]| family_estate_form(a).unwrap();
        assert_eq!(ok(&["bnch", "install", "--category", "host", "--component", "bench"]), ["install", "--family", "bnch", "--category", "host", "--component", "bench"]);
        assert_eq!(ok(&["bnch", "install", "host", "bench"]), ["install", "--family", "bnch", "host", "bench"]);
        assert_eq!(ok(&["ao-prot", "uninstall", "host"]), ["uninstall", "--family", "ao-prot", "host"]);
        assert_eq!(ok(&["pkgm", "install"]), ["install", "--family", "pkgm"]);
        assert_eq!(ok(&["vvft", "install", "--dry-run", "true", "host", "bench"]), ["install", "--family", "vvft", "--dry-run", "true", "host", "bench"]);
        // not the form: the install module's own verbs, the families' update/verify, aoex's words
        assert!(family_estate_form(&["sdlc", "install", "on-demand", "prot"]).is_none());
        assert!(family_estate_form(&["prot", "verify", "x"]).is_none());
        assert!(family_estate_form(&["vvft", "update", "vm"]).is_none());
        assert!(family_estate_form(&["install", "install"]).is_none());
        assert!(family_estate_form(&["--elapsed", "install"]).is_none());
        assert!(family_estate_form(&["bnch"]).is_none());
        assert!(family_estate_form(&["bnch", "run", "install"]).is_none());
    }
}

/// `aoex <verb> --family <family> [--category <category>] [--component
/// <component>]…` — the estate card `<verb>` of the sdlc family run by the
/// workflow engine (`aoex wfen workflow run --file <card>`, recorded like
/// every run) with FAMILY=<family> and the category, its components and the
/// driver's options as DEPLOY_CATEGORY (default `host`). `family_form`: the
/// family word of `aoex <family> <verb> …`, as typed. For install and uninstall
/// one family may also stand after the command without its flag (`aoex install
/// <family>`, [`both_orders`]): the three forms are one call, and everything
/// after this function — the install gate, the engine, the purge and its
/// approval — is handed the same words. The former form (several families or
/// the category as positional words) and the bare switches are refused since
/// [`FORMER_UNTIL`] ([`former_notes`]). The platform family itself is refused:
/// it is installed from its checkout (`scripts/aoex.sh <verb> ao`), and the
/// dispatcher is part of it.
///
/// SEVERAL FAMILIES IN ONE CALL (user 2026-10-25: "remove inst and add
/// multi-family install to aoex install" — what `aoex inst` offered):
/// `--family` is repeated; `--all true` takes every installable family. They run
/// one card each, in dependency order (family-deps.yaml `require-all`:
/// what a family needs first — reversed for uninstall), and stop at the
/// first failure unless `--keep-going true`. Each family's own closure is still
/// the driver's (`--install-deps`, default true).
fn estate_verb(verb: &str, args: &[&str], family_form: Option<&str>, elapsed: bool, started: Instant) -> u8 {
    let Some(&first) = args.first() else {
        if FAMILY_FORM_VERBS.contains(&verb) {
            eprintln!("aoex {verb}: which family? — `aoex <family> {verb} [--category <category>]`, the same as `aoex {verb} <family>` and `aoex {verb} --family <family>` (e.g. `aoex prot {verb} --category host`; several: `aoex {verb} --family pkgm --family prot`; every one: `aoex {verb} --all true`)");
        } else {
            eprintln!("aoex {verb}: which family? — `aoex {verb} --family <family> [--category <category>]` (e.g. `aoex {verb} --family prot --category host`, `aoex {verb} --family pkgm --family prot`, `aoex {verb} --all true`)");
        }
        return EXIT_USAGE;
    };
    if args.iter().any(|a| matches!(*a, "-h" | "--help")) || first == "help" {
        print_estate_help(verb);
        return 0;
    }
    let ao = match ao_plane(verb) {
        Ok(a) => a,
        Err(m) => {
            eprintln!("aoex {verb}: {m}");
            return EXIT_USAGE;
        }
    };
    let known = known_families(&ao.repos);
    let packaged = verb == "update" && from_packages(&ao.repos);
    if packaged && names_platform(args) {
        eprintln!("aoex update: this installation came from packages: the platform and every family go to a release together — `aoex update --all true --release <tag>`");
        return EXIT_USAGE;
    }
    // the call as it was typed, for the note on a former form
    let typed = match family_form {
        Some(f) => format!("aoex {f} {verb} {}", args.get(2..).unwrap_or_default().join(" ")),
        None => format!("aoex {verb} {}", args.join(" ")),
    };
    let typed = typed.trim_end();
    let as_of = former_as_of();
    if purge_asked(args) {
        let (purge, approval) = match purge_call(verb, args, &known) {
            Ok(p) => p,
            Err(m) => {
                eprintln!("aoex {verb}: {m}");
                return EXIT_USAGE;
            }
        };
        if purge.purge {
            if let Err(m) = former_notes(verb, typed, family_form, &purge, approval.as_deref(), &as_of) {
                eprintln!("error: {m}");
                return EXIT_USAGE;
            }
            let deps = std::fs::read_to_string(ao.family_deps()).map(|t| parse_require_all(&t)).unwrap_or_default();
            return purge_families(&dependency_order(&purge.families, &deps, true), purge.dry_run, approval.as_deref());
        }
    }
    // `--purge false` is no purge: the call without it
    let plain: Vec<&str> = if purge_asked(args) { without_purge(args) } else { args.to_vec() };
    let sel = match select_families(verb, &plain, &known) {
        Ok(s) => s,
        Err(m) => {
            eprintln!("aoex {verb}: {m}");
            return EXIT_USAGE;
        }
    };
    if let Err(m) = former_notes(verb, typed, family_form, &sel, None, &as_of) {
        eprintln!("error: {m}");
        return EXIT_USAGE;
    }
    // AN INSTALLATION FROM PACKAGES moves as a whole: the platform too, one backup before it
    let whole = if packaged && sel.all && !other_way(&sel.driver) {
        match installation_call(&sel) {
            Ok(c) => Some(c),
            Err(m) => {
                eprintln!("aoex update: {m}");
                return EXIT_USAGE;
            }
        }
    } else {
        None
    };
    let deps = std::fs::read_to_string(ao.family_deps()).map(|t| parse_require_all(&t)).unwrap_or_default();
    let families = dependency_order(&sel.families, &deps, verb == "uninstall");
    // THE INSTALL GATE (2026-10-31): an install goes ahead only for what the
    // edition and the licence allow — the install module says, by name, what
    // is refused and how to obtain it.
    if verb == "install" {
        let code = admit(&families);
        if code != 0 {
            return code;
        }
    }
    let env = Env::from_process();
    let Some(wfen) = resolve(&env, "wfen") else {
        eprintln!(
            "aoex {verb}: the workflow engine is not installed (aoex-wfen) — the {verb} card runs on it\n\
             searched: ${envvar} (unset or no match), {install}, $PATH",
            envvar = aoex::AO_PLUGIN_DIR_ENV,
            install = env.effective_install_dir().display(),
        );
        return EXIT_PLUGIN_NOT_FOUND;
    };
    if let Some((release, options)) = whole {
        let card = ao.card.with_file_name(INSTALLATION_CARD);
        if !card.is_file() {
            eprintln!("aoex update: the card {} is not installed — the platform family is incomplete", card.display());
            return EXIT_USAGE;
        }
        let mut engine = Command::new(&wfen.path);
        if sel.dry_run {
            println!("DRY RUN — aoex update: the whole installation to {release}, from packages");
            engine.env("AO_DRY_RUN", "1");
        }
        engine.args(["workflow", "run", "--file"]).arg(&card).args(["--param", &format!("RELEASE={release}"), "--param", &format!("OPTIONS={options}")]);
        let code = match child::status(&mut engine) {
            Ok(s) => s.code().unwrap_or(1) as u8,
            Err(e) => {
                eprintln!("aoex update: failed to exec {}: {e}", wfen.path.display());
                1
            }
        };
        if elapsed {
            eprintln!("aoex: elapsed {:.3?}", started.elapsed());
        }
        return code;
    }
    let category = if sel.category.is_empty() { "host".to_string() } else { sel.category.join(" ") };
    // A DRY RUN: the families in their order (the closure the call makes),
    // then each family's card previewed by the engine — nothing installed
    if sel.dry_run {
        println!(
            "DRY RUN — aoex {verb}: {} famil{} in {} order: {} (category {category})",
            families.len(),
            if families.len() == 1 { "y" } else { "ies" },
            if verb == "uninstall" { "reverse dependency" } else { "dependency" },
            families.join(" ")
        );
    }
    let many = families.len() > 1;
    let (mut ok, mut failed, mut first_code): (Vec<String>, Vec<String>, u8) = (Vec::new(), Vec::new(), 0);
    for (i, family) in families.iter().enumerate() {
        if many {
            eprintln!("aoex {verb}: [{}/{}] {family}", i + 1, families.len());
        }
        let mut engine = Command::new(&wfen.path);
        if sel.dry_run {
            engine.env("AO_DRY_RUN", "1");
        }
        let status = child::status(
            engine
                .args(estate_engine_args(&ao.card, family, &category))
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit()),
        );
        let code = match status {
            Ok(s) => s.code().unwrap_or(1) as u8,
            Err(e) => {
                eprintln!("aoex {verb}: failed to exec {}: {}", wfen.path.display(), e);
                1
            }
        };
        if code == 0 {
            ok.push(family.clone());
        } else {
            failed.push(family.clone());
            if first_code == 0 {
                first_code = code;
            }
            if !sel.keep_going {
                break;
            }
        }
    }
    if many {
        let not_run: Vec<&String> = families.iter().filter(|f| !ok.contains(f) && !failed.contains(f)).collect();
        eprintln!(
            "aoex {verb}: {} famil{} — ok: {}{}{}",
            families.len(),
            if families.len() == 1 { "y" } else { "ies" },
            if ok.is_empty() { "none".to_string() } else { ok.join(" ") },
            if failed.is_empty() { String::new() } else { format!("; failed: {}", failed.join(" ")) },
            if not_run.is_empty() {
                String::new()
            } else {
                format!("; not run: {} (--keep-going runs them)", not_run.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" "))
            }
        );
    }
    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    first_code
}

/// Does the call say `--purge` (bare, with a value, or `--purge=…`)?
fn purge_asked(args: &[&str]) -> bool {
    args.iter().any(|a| *a == "--purge" || a.starts_with("--purge="))
}

/// The call without `--purge` and its value.
fn without_purge<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut words = args.iter().copied().peekable();
    while let Some(a) = words.next() {
        if a == "--purge" {
            if matches!(words.peek().copied(), Some("true" | "false")) {
                words.next();
            }
        } else if !a.starts_with("--purge=") {
            out.push(a);
        }
    }
    out
}

/// `aoex uninstall --family <family>… --purge true [--dry-run true|false]`:
/// the families and the dry run, which is true unless `--dry-run false` is
/// said. It takes whole families, named one by one: no category, no `--all`.
/// `--approval <id>` is handed on to the command that asks for it, `aoex ao
/// purge`; an approval is of one command, so of one family.
/// `--purge false` is no purge (`purge` of the selection says which).
fn purge_call(verb: &str, args: &[&str], known: &[String]) -> Result<(Selection, Option<String>), String> {
    let said = args.iter().any(|a| *a == "--dry-run" || a.starts_with("--dry-run="));
    let mut approval = None;
    let (mut purge, mut bare) = (false, false);
    let mut rest: Vec<&str> = Vec::new();
    let mut words = args.iter().copied().peekable();
    while let Some(a) = words.next() {
        match a {
            "--purge" => match words.peek().copied() {
                Some(v @ ("true" | "false")) => {
                    purge = v == "true";
                    words.next();
                }
                _ => (purge, bare) = (true, true),
            },
            "--purge=true" => purge = true,
            "--purge=false" => purge = false,
            _ if a.starts_with("--purge=") => return Err("--purge takes true or false".into()),
            "--approval" => approval = Some(words.next().ok_or("--approval needs the approval's id")?.to_string()),
            _ => match a.strip_prefix("--approval=") {
                Some(id) => approval = Some(id.to_string()),
                None => rest.push(a),
            },
        }
    }
    if !purge {
        return Ok((Selection::default(), None));
    }
    if verb != "uninstall" {
        return Err("--purge is an option of uninstall".into());
    }
    if rest.iter().any(|a| *a == "--all" || a.starts_with("--all=")) {
        return Err("--purge deletes a family's data for good: name the families, --all is not taken".into());
    }
    let mut sel = select_families(verb, &rest, known)?;
    sel.purge = true;
    if bare {
        sel.bare.push("--purge");
    }
    // the category named is the first word of the list
    sel.cat = sel.cat.take().filter(|c| c != "host");
    sel.category = sel.cat.iter().chain(&sel.components).chain(&sel.driver).cloned().collect();
    if !sel.category.is_empty() || sel.keep_going {
        return Err(format!("--purge true takes families and --dry-run only, not `{}`", if sel.keep_going { "--keep-going".into() } else { sel.category.join(" ") }));
    }
    if approval.is_some() && sel.families.len() > 1 {
        return Err("an approval is of one command: purge the families one by one".into());
    }
    sel.dry_run = sel.dry_run || !said;
    sel.dry_said = Some(sel.dry_run).filter(|_| said);
    Ok((sel, approval))
}

/// Each family by `aoex ao purge`, which uninstalls it, deletes what
/// it leaves behind and asks for the second pair of eyes on a production
/// estate; the first that fails ends the call.
fn purge_families(families: &[String], dry_run: bool, approval: Option<&str>) -> u8 {
    let Some(ao) = resolve(&Env::from_process(), "ao") else {
        eprintln!("aoex uninstall: --purge needs aoex-ao, which is not installed");
        return EXIT_PLUGIN_NOT_FOUND;
    };
    for f in families {
        let said = if dry_run { "true" } else { "false" };
        let mut call = Command::new(&ao.path);
        call.args(["purge", "--family", f, "--dry-run", said]);
        if let Some(id) = approval {
            call.args(["--approval", id]);
        }
        match child::status(&mut call) {
            Ok(s) if s.success() => {}
            Ok(s) => return s.code().unwrap_or(1) as u8,
            Err(e) => {
                eprintln!("aoex uninstall: failed to exec {}: {e}", ao.path.display());
                return 1;
            }
        }
    }
    0
}

/// What an estate call names: its families, the category (with its
/// components and any driver options), whether to go on after a failure —
/// and how it was typed, for the note on a former form.
#[derive(Debug, Default, PartialEq)]
struct Selection {
    families: Vec<String>,
    /// DEPLOY_CATEGORY's words: the category, its components, the driver's options
    category: Vec<String>,
    keep_going: bool,
    /// `--dry-run true`: the families in their order and each one's card
    /// previewed by the engine (`AO_DRY_RUN=1`) — nothing installed
    dry_run: bool,
    /// `--all true`: every installable family
    all: bool,
    /// `--purge true` (uninstall)
    purge: bool,
    /// the category and its components, as named or as positional words
    cat: Option<String>,
    components: Vec<String>,
    /// the driver's options, handed on as they are
    driver: Vec<String>,
    /// `--dry-run` as said (none: not said)
    dry_said: Option<bool>,
    /// A FORMER FORM was typed: a family or the category as a positional word
    /// (but for the one family of [`both_orders`])
    positional: bool,
    /// … or a switch without its value
    bare: Vec<&'static str>,
}

/// THE WORDS OF AN ESTATE CALL. Today's form: `--family <family>` (repeated
/// for more; an `ao-` prefix is allowed), `--category <category>`,
/// `--component <component>` (repeated), `--all true`, `--keep-going true`,
/// `--dry-run true|false`; the first word that is none of these starts the
/// driver's options, which are handed on. ONE family may stand without its flag
/// where both orders are one command (`aoex install prot --category host`,
/// [`both_orders`]). The former form is still read, to name it: leading words that name a known family are families, a switch without a
/// value is true, the first other word is the category and the words after
/// it its components. `ao` is refused (it installs from its checkout), an
/// unknown family too.
fn select_families(verb: &str, args: &[&str], known: &[String]) -> Result<Selection, String> {
    let mut sel = Selection::default();
    let family = |sel: &mut Selection, word: &str, named: bool| -> Result<bool, String> {
        let mut f = word.strip_prefix("ao-").unwrap_or(word);
        if let Some(new) = aliased_known(f, known) {
            eprintln!("aoex {verb}: the family {f} is now {new} — `--family {new}` (the old name goes after one release)");
            f = new;
        }
        if f == "ao" {
            return Err(ao_refusal(verb));
        }
        if !known.iter().any(|k| k == f) {
            // a renamed family's old name, its one release over: refused, with the new one
            if let Some(new) = renamed_to(f).filter(|_| named || sel.families.is_empty()) {
                return Err(format!("the family {f} was renamed to {new} — `aoex {verb} --family {new}`"));
            }
            return if named { Err(no_family(verb, word, known)) } else { Ok(false) };
        }
        if !sel.families.iter().any(|x| x == f) {
            sel.families.push(f.to_string());
        }
        Ok(true)
    };
    // `--category "host bench"` is the category and a component
    let category = |sel: &mut Selection, value: &str| -> Result<(), String> {
        let mut words = value.split_whitespace();
        let Some(first) = words.next() else { return Err("--category needs a category (host, docker, podman, k8s, helm, operator, systemd)".into()) };
        if sel.cat.is_some() {
            return Err("--category is said twice: one category, its components by --component".into());
        }
        sel.cat = Some(first.to_string());
        sel.components.extend(words.map(str::to_string));
        Ok(())
    };
    // the families named by a word alone, and by --family
    let (mut worded, mut flagged) = (0, 0);
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        let (flag, glued) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (a, None),
        };
        match flag {
            "--all" | "--keep-going" | "--dry-run" => {
                let name: &'static str = match flag {
                    "--all" => "--all",
                    "--keep-going" => "--keep-going",
                    _ => "--dry-run",
                };
                let on = match (glued, args.get(i + 1).copied()) {
                    (Some("true"), _) => true,
                    (Some("false"), _) => false,
                    (Some(_), _) => return Err(format!("{name} takes true or false")),
                    (None, Some(v @ ("true" | "false"))) => {
                        i += 1;
                        v == "true"
                    }
                    // the switch without its value: a former form
                    (None, _) => {
                        sel.bare.push(name);
                        true
                    }
                };
                match name {
                    "--all" => sel.all = on,
                    "--keep-going" => sel.keep_going = on,
                    _ => (sel.dry_run, sel.dry_said) = (on, Some(on)),
                }
            }
            "--family" | "--category" | "--component" => {
                let value = match glued {
                    Some(v) => v,
                    None => {
                        i += 1;
                        args.get(i).copied().filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{flag} needs a value"))?
                    }
                };
                match flag {
                    "--family" => {
                        family(&mut sel, value, true)?;
                        flagged += 1;
                    }
                    "--category" => category(&mut sel, value)?,
                    _ => sel.components.push(value.to_string()),
                }
            }
            _ if a.starts_with('-') => break,
            // a family as a word alone
            _ => {
                if !family(&mut sel, a, false)? {
                    break;
                }
                worded += 1;
            }
        }
        i += 1;
    }
    // the former form's category: the words up to the first option — the
    // category, then its components
    let rest = &args[i..];
    let words = rest.iter().take_while(|a| !a.starts_with('-')).count();
    // ONE family, named by its word alone, where both orders are one command, is a
    // full form; more words than that are the former form
    sel.positional = worded > 0 && !(worded == 1 && flagged == 0 && both_orders(verb, &sel.families[0]));
    if words > 0 {
        // no family anywhere in the call: the first word was meant as one
        if sel.families.is_empty() && !sel.all && !rest.iter().any(|a| *a == "--family" || a.starts_with("--family=")) {
            return Err(no_family(verb, rest[0], known));
        }
        if sel.cat.is_some() || !sel.components.is_empty() {
            return Err(format!("`{}` stands alone: the category is --category <category>, a component --component <component>", rest[0]));
        }
        sel.cat = Some(rest[0].to_string());
        sel.components.extend(rest[1..words].iter().map(|s| s.to_string()));
        sel.positional = true;
    }
    // what follows is the driver's — but for the family, the category and a
    // component named after one of its options
    let mut tail = rest[words..].iter().copied();
    while let Some(a) = tail.next() {
        let (flag, glued) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (a, None),
        };
        if !matches!(flag, "--family" | "--category" | "--component") {
            sel.driver.push(a.to_string());
            continue;
        }
        let value = match glued {
            Some(v) => v,
            None => tail.next().filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{flag} needs a value"))?,
        };
        match flag {
            "--family" => {
                family(&mut sel, value, true)?;
                // a family by its word and another by the flag: two spellings in one call
                sel.positional |= worded > 0;
            }
            "--category" => category(&mut sel, value)?,
            _ => sel.components.push(value.to_string()),
        }
    }
    sel.category = sel.cat.iter().chain(&sel.components).chain(&sel.driver).cloned().collect();
    if sel.all {
        if !sel.families.is_empty() {
            return Err("--all true takes every family — name families or --all true, not both".into());
        }
        sel.families = known.to_vec();
    }
    if sel.families.is_empty() {
        return Err(match &sel.cat {
            // the former form's first word: no family of the fleet
            Some(first) if sel.positional => no_family(verb, first, known),
            _ => format!("which family? — --family <family> (repeated for more) or --all true; the families: {}", known.join(", ")),
        });
    }
    Ok(sel)
}

/// A word that names no family: the families there are, and the nearest ones.
fn no_family(verb: &str, word: &str, known: &[String]) -> String {
    let near = suggest::near(word.strip_prefix("ao-").unwrap_or(word), known);
    let hint = suggest::line(&format!("aoex {verb} --family "), &near).map(|l| format!(" — {l}")).unwrap_or_default();
    format!("`{word}` is not a family of this fleet; the families: {}{hint}", known.join(", "))
}

/// The release that refuses the former forms of the dispatcher's own
/// commands (the families' is their table's, `specs/run/cli/former.yaml`).
const FORMER_UNTIL: &str = "v1.1.71";

/// The release the former forms are judged against: `AO_FORMER_AS_OF`, else
/// this binary's own — the families' rule (`command_spec::former::as_of`),
/// said here because the dispatcher carries no command layer.
fn former_as_of() -> String {
    std::env::var("AO_FORMER_AS_OF").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| env!("AO_RELEASE").to_string())
}

/// Is the release `as_of` (`1.1.71`, `1.1.68-3-g1a2b3c4`) [`FORMER_UNTIL`] or
/// a later one? A release that cannot be read is not.
fn former_expired(as_of: &str) -> bool {
    let version = |s: &str| -> Option<(u32, u32, u32)> {
        let lead: String = s.trim().trim_start_matches('v').chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let mut p = lead.split('.').map(|n| n.parse::<u32>().ok());
        Some((p.next()??, p.next()??, p.next()??))
    };
    // a build PAST a tag (`1.1.70-3-g1a2b3c4`) is judged as the release it is on the way to — the
    // families' rule (command_spec::former): a gate before the tag refuses what the release refuses
    let judged = |s: &str| -> Option<(u32, u32, u32)> {
        let (a, b, c) = version(s)?;
        let s = s.trim().trim_start_matches('v');
        let rest = &s[s.find(|ch: char| !(ch.is_ascii_digit() || ch == '.')).unwrap_or(s.len())..];
        let mut parts = rest.trim_start_matches('-').split('-');
        let past = parts.next().is_some_and(|n| !n.is_empty() && n.chars().all(|ch| ch.is_ascii_digit()) && n != "0") && parts.next().is_some_and(|g| g.starts_with('g'));
        Some(if past { (a, b, c + 1) } else { (a, b, c) })
    };
    matches!((version(FORMER_UNTIL), judged(as_of)), (Some(u), Some(r)) if r >= u)
}

/// The warning line of a former form — the families' wording.
fn former_warning(old: &str, new: &str) -> String {
    format!("warning: {old} is an old form — write {new} (the old one is refused from {FORMER_UNTIL})")
}

/// TODAY'S FORM of an estate call, as a command line.
fn todays_form(verb: &str, family_form: Option<&str>, sel: &Selection, approval: Option<&str>) -> String {
    // the family form names one family: with more, every family by its flag
    let family_form = family_form.filter(|_| sel.families.len() < 2);
    let mut w: Vec<String> = match family_form {
        Some(f) => vec!["aoex".into(), f.into(), verb.into()],
        None => vec!["aoex".into(), verb.into()],
    };
    if sel.all {
        w.extend(["--all".into(), "true".into()]);
    } else if family_form.is_none() {
        w.extend(sel.families.iter().flat_map(|f| ["--family".to_string(), f.clone()]));
    }
    if let Some(c) = &sel.cat {
        w.extend(["--category".into(), c.clone()]);
    }
    w.extend(sel.components.iter().flat_map(|c| ["--component".to_string(), c.clone()]));
    w.extend(sel.driver.iter().cloned());
    if sel.keep_going {
        w.extend(["--keep-going".into(), "true".into()]);
    }
    if sel.purge {
        w.extend(["--purge".into(), "true".into()]);
    }
    if let Some(d) = sel.dry_said {
        w.extend(["--dry-run".into(), d.to_string()]);
    }
    if let Some(id) = approval {
        w.extend(["--approval".into(), id.into()]);
    }
    w.join(" ")
}

/// THE NOTE ON A FORMER FORM: several families or the category typed as positional
/// words (one family too, where its word before the command is another command) is one warning that says the whole call in today's form; a switch
/// without its value is a warning of its own. From [`FORMER_UNTIL`] on the
/// former form is refused (Err: the message, exit 2) and nothing runs.
fn former_notes(verb: &str, typed: &str, family_form: Option<&str>, sel: &Selection, approval: Option<&str>, as_of: &str) -> Result<(), String> {
    for line in former_lines(verb, typed, family_form, sel, approval, as_of)? {
        eprintln!("{line}");
    }
    Ok(())
}

/// The warning lines of [`former_notes`].
fn former_lines(verb: &str, typed: &str, family_form: Option<&str>, sel: &Selection, approval: Option<&str>, as_of: &str) -> Result<Vec<String>, String> {
    let mut notes: Vec<(String, String)> = Vec::new();
    if sel.positional {
        notes.push((typed.to_string(), todays_form(verb, family_form, sel, approval)));
    } else {
        notes.extend(sel.bare.iter().map(|b| (format!("{b} without a value"), format!("{b} true"))));
    }
    if let Some((old, new)) = notes.first().filter(|_| former_expired(as_of)) {
        return Err(format!("{old} is an old form, refused since {FORMER_UNTIL} — write {new}"));
    }
    Ok(notes.iter().map(|(old, new)| former_warning(old, new)).collect())
}

/// family-deps.yaml's `require-all` per family — the shared schema
/// (`fndn_prim::fleet::FamilyDeps`, owner sdlc): an engine choice `a|b` at
/// its first option, block lists read.
fn parse_require_all(text: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    fndn_prim::fleet::FamilyDeps::parse(text).map(|d| d.require_all()).unwrap_or_default()
}

/// The selected families in dependency order — a family after every
/// selected family it requires (ties keep the caller's order); reversed for
/// uninstall. Families the file does not know keep their place.
fn dependency_order(sel: &[String], deps: &std::collections::BTreeMap<String, Vec<String>>, reverse: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    fn visit(f: &str, sel: &[String], deps: &std::collections::BTreeMap<String, Vec<String>>, out: &mut Vec<String>, stack: &mut Vec<String>) {
        if out.iter().any(|x| x == f) || stack.iter().any(|x| x == f) {
            return;
        }
        stack.push(f.to_string());
        for d in deps.get(f).into_iter().flatten() {
            if d != f && sel.iter().any(|s| s == d) {
                visit(d, sel, deps, out, stack);
            }
        }
        stack.pop();
        out.push(f.to_string());
    }
    let mut stack = Vec::new();
    for f in sel {
        visit(f, sel, deps, &mut out, &mut stack);
    }
    if reverse {
        out.reverse();
    }
    out
}

/// The ao family's translate command word.
const AO_TRANSLATE: &str = "translate";

/// `aoex translate [options]` → the ao plane's driver `scripts/aoex.sh ao
/// translate [options]` (the plane: `$AO_HOME/ao`, an `ao/` above this
/// binary, or the ao checkout of `$AO_FLEET_ROOT` — the first that carries
/// the card `translate`).
fn translate_verb(args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let ao = match ao_plane(AO_TRANSLATE) {
        Ok(a) => a,
        Err(m) => {
            eprintln!("aoex translate: {m}");
            return EXIT_USAGE;
        }
    };
    let (driver_args, notes) = translate_driver_args(args);
    if let Some(bare) = notes.first().filter(|_| former_expired(&former_as_of())) {
        eprintln!("error: {bare} without a value is an old form, refused since {FORMER_UNTIL} — write {bare} true");
        return EXIT_USAGE;
    }
    for bare in &notes {
        eprintln!("{}", former_warning(&format!("{bare} without a value"), &format!("{bare} true")));
    }
    let driver = translate_driver(&ao);
    if !driver.is_file() {
        eprintln!("aoex translate: the ao driver {} is missing — reinstall the platform family", driver.display());
        return EXIT_USAGE;
    }
    // the driver acts for the ao repo it lives in, wherever the caller stands
    let repo = driver.parent().and_then(|d| d.parent()).map(|d| d.to_path_buf()).unwrap_or_default();
    let status = child::status(
        Command::new("bash")
            .arg(&driver)
            .args(driver_args)
            .env("AO_REPO_ROOT", &repo)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit()),
    );
    let code = match status {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("aoex translate: failed to exec {}: {e}", driver.display());
            1
        }
    };
    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
}

/// The ao driver beside the plane's registry: `<ao>/scripts/aoex.sh`.
fn translate_driver(ao: &AoPlane) -> std::path::PathBuf {
    ao.repos.with_file_name("scripts").join("aoex.sh")
}

/// The switches of `aoex translate`: each takes true or false.
const TRANSLATE_SWITCHES: &[&str] = &["--estimate", "--dry-run", "--yes", "--rules", "--status", "--review"];

/// The driver's command line: `ao translate <the caller's options>` — and
/// the switches that were typed without their value (a former form). The
/// driver takes a switch by its presence: `--estimate true` is handed on as
/// `--estimate`, `--estimate false` is left out.
fn translate_driver_args(args: &[&str]) -> (Vec<String>, Vec<&'static str>) {
    let mut v = vec!["ao".to_string(), AO_TRANSLATE.to_string()];
    let mut bare = Vec::new();
    let mut words = args.iter().copied().peekable();
    while let Some(a) = words.next() {
        let (flag, glued) = match a.split_once('=') {
            Some((f, g @ ("true" | "false"))) => (f, Some(g)),
            _ => (a, None),
        };
        let Some(switch) = TRANSLATE_SWITCHES.iter().copied().find(|s| *s == flag) else {
            v.push(a.to_string());
            continue;
        };
        let on = match glued.or_else(|| words.next_if(|w| matches!(*w, "true" | "false"))) {
            Some(value) => value == "true",
            None => {
                bare.push(switch);
                true
            }
        };
        if on {
            v.push(switch.to_string());
        }
    }
    (v, bare)
}

/// The refusal of `aoex <verb> ao`.
fn ao_refusal(verb: &str) -> String {
    format!(
        "the platform family is installed from its checkout: `scripts/aoex.sh {verb} ao` \
         (`aoex {verb} --family <family>` is for the other families; aoex itself is part of ao)"
    )
}

/// The card of `aoex update --all true` on an installation from packages, beside the estate cards.
const INSTALLATION_CARD: &str = "update.installation.yaml";

/// The options of `deploy/host/packages.py update` itself; every other driver option goes to
/// the installer it calls, behind `--`.
const PACKAGES_OPTIONS: &[&str] = &["--upgrade-backup", "--repository", "--repository-user", "--token-file", "--ca-file", "--key-sha256", "--trust", "--by"];

/// Did AO come from packages here? The stamp of the platform family beside its registry says so (`from=package`).
fn from_packages(repos: &std::path::Path) -> bool {
    std::fs::read_to_string(repos.with_file_name(".install-stamp")).is_ok_and(|t| t.lines().any(|l| l == "from=package"))
}

/// Does the call name the platform family?
fn names_platform(args: &[&str]) -> bool {
    let ao = |w: &str| matches!(w, "ao" | "ao-ao");
    args.first().is_some_and(|a| ao(a)) || args.windows(2).any(|w| w[0] == "--family" && ao(w[1])) || args.iter().any(|a| a.strip_prefix("--family=").is_some_and(ao))
}

/// The driver's options as (name, value) pairs; a word without a value stands alone.
fn option_pairs(driver: &[String]) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for w in driver {
        match w.split_once('=') {
            Some((f, v)) if f.starts_with("--") => out.push((f.to_string(), Some(v.to_string()))),
            _ if w.starts_with("--") => out.push((w.clone(), None)),
            _ => match out.last_mut() {
                Some((_, v @ None)) => *v = Some(w.clone()),
                _ => out.push((w.clone(), None)),
            },
        }
    }
    out
}

/// `--install-from github`: the call leaves the packages, so the driver of each family has it.
fn other_way(driver: &[String]) -> bool {
    option_pairs(driver).iter().any(|(f, v)| f == "--install-from" && v.as_deref() != Some("package"))
}

/// The release and the options of `aoex update --all true --release <tag>` for the card: the options of
/// packages.py first, those of the installer behind `--`. The card's command line is read by a shell, so a
/// word it would read as more than a word is refused.
fn installation_call(sel: &Selection) -> Result<(String, String), String> {
    if sel.cat.as_deref().is_some_and(|c| c != "host") || !sel.components.is_empty() {
        return Err("an installation from packages is updated as a whole: no --category but host, no --component".into());
    }
    if sel.keep_going {
        return Err("an installation from packages stops at the first failure, and the same call goes on from there: no --keep-going".into());
    }
    let (mut release, mut own, mut rest) = (None, Vec::new(), Vec::new());
    for (f, v) in option_pairs(&sel.driver) {
        let plain = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "._/:@,+=-".contains(c));
        if !plain(&f) || v.as_deref().is_some_and(|v| !plain(v)) {
            return Err(format!("`{f}{}` holds a character that is not taken here (letters, digits and . _ / : @ , + = -)", v.map(|v| format!(" {v}")).unwrap_or_default()));
        }
        match f.as_str() {
            "--release" => release = Some(v.ok_or("--release needs a release, for example v1.1.90")?),
            "--install-from" => {}
            _ => {
                let to = if PACKAGES_OPTIONS.contains(&f.as_str()) { &mut own } else { &mut rest };
                to.push(f);
                to.extend(v);
            }
        }
    }
    let release = release.ok_or("this installation came from packages: --release <tag> names the release to go to")?;
    if !rest.is_empty() {
        own.push("--".into());
        own.extend(rest);
    }
    Ok((release, own.join(" ")))
}

/// The engine's command line for an estate card.
fn estate_engine_args(card: &std::path::Path, family: &str, category: &str) -> Vec<String> {
    vec![
        "workflow".into(),
        "run".into(),
        "--file".into(),
        card.display().to_string(),
        "--param".into(),
        format!("FAMILY={family}"),
        "--param".into(),
        format!("DEPLOY_CATEGORY={category}"),
    ]
}

/// The ao family's plane: its fleet registry and the card (an estate verb's
/// is the sdlc family's).
struct AoPlane {
    repos: std::path::PathBuf,
    card: std::path::PathBuf,
}

impl AoPlane {
    /// family-deps.yaml beside the registry (`<ao>/specs/deploy/`).
    fn family_deps(&self) -> std::path::PathBuf {
        fndn_prim::fleet::FamilyDeps::beside(&self.repos)
    }
}

/// The family whose card `verb` is: the ESTATE VERBS' cards are the sdlc
/// family's (sdlc's `specs/run/wf/base/<verb>.yaml`); every other card is
/// ao's.
fn card_owners(verb: &str) -> &'static [&'static str] {
    if ESTATE_VERBS.contains(&verb) {
        &["sdlc"]
    } else {
        &["ao"]
    }
}

/// WHERE THE AO FAMILY IS: its installed subtree (`$AO_HOME/ao`, else an
/// `ao/` beside a directory above this binary — it lives in `$AO_HOME/bin`
/// or `$AO_HOME/aoex/bin`), else the fleet checkout (`$AO_FLEET_ROOT`'s ao
/// checkout, `op/ao`). The first that carries REPOS.toml and, beside it, the
/// card (sdlc's for an estate verb, else ao's — `card_owners`) wins.
fn ao_plane(verb: &str) -> Result<AoPlane, String> {
    let bases = registry_bases();
    let mut searched: Vec<String> = Vec::new();
    for (base, fleet) in &bases {
        let repos = family_dir(base, *fleet, "ao").join(REGISTRY_FILE);
        for owner in card_owners(verb) {
            let card = family_dir(base, *fleet, owner).join("specs").join("run").join("wf").join("base").join(format!("{verb}.yaml"));
            if repos.is_file() && card.is_file() {
                return Ok(AoPlane { repos, card });
            }
            searched.push(family_dir(base, *fleet, owner).display().to_string());
        }
    }
    Err(format!(
        "the `{verb}` card ({}) is not found (searched {}) — install the platform family first, \
         from its checkout: `scripts/aoex.sh install ao` (its closure brings sdlc)",
        card_owners(verb).join(" or "),
        searched.join(", ")
    ))
}

/// THE FLEET'S FAMILIES, from the fleet registry (ao-ao/REPOS.toml, which
/// the ao install ships as `$AO_HOME/ao/REPOS.toml`): every `[repo.<id>]` (or older `[repo.ao-<id>]`)
/// that is neither retired nor embedded (commons, compiled
/// into others, is never installed) nor fleet tooling (`fleet-tooling =
/// true`, 2026-10-31: ghub-mirr, the GitHub mirror — outside the classes, no
/// family), and not ao itself (the platform family, installed from its
/// checkout).
fn known_families(repos: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(repos).unwrap_or_default();
    parse_families(&text)
}

/// The registry's file name (`fndn_prim::fleet::Registry`).
const REGISTRY_FILE: &str = fndn_prim::fleet::Registry::FILE;

/// The installable families of a registry text (not retired, not embedded,
/// not fleet tooling; `ao` left out) — the shared schema, real TOML.
fn parse_families(text: &str) -> Vec<String> {
    fndn_prim::fleet::Registry::parse(text).map(|r| r.installable().into_iter().filter(|f| f != "ao").collect()).unwrap_or_default()
}

fn print_estate_help(verb: &str) {
    let both = FAMILY_FORM_VERBS.contains(&verb);
    if both {
        println!("usage: aoex <family> {verb}   |   aoex {verb} <family>   |   aoex {verb} --family <family> [--family <family>]… | --all true");
    } else {
        println!("usage: aoex {verb} --family <family> [--family <family>]… | --all true");
    }
    println!("       [--category <category>] [--component <component>]… [--keep-going true] [--dry-run true]{}", if verb == "uninstall" { " [--purge true]" } else { "" });
    if both {
        println!("  one family:       aoex <family> {verb}  (the same call: aoex {verb} <family>, aoex {verb} --family <family>)");
        println!("  several families: aoex {verb} --family <family> --family <family>");
        println!("  every family:     aoex {verb} --all true");
        println!();
    }
    println!("  --family <family>: the family (repeated for more)");
    println!("  --all true: every installable family");
    println!("  --category <category>: the deploy category (host, docker, podman, k8s, helm, operator, systemd); default host");
    println!("  --component <component>: a component of the category (repeated for more); none = the family's own set");
    println!("  --keep-going true: go on with the next family after a failure");
    println!("  --dry-run true: the families in their order, and each one's card previewed by the workflow engine — nothing installed");
    println!();
    println!("  Runs the sdlc family's `{verb}` card (specs/run/wf/base/{verb}.yaml) through the");
    println!("  workflow engine with FAMILY=<family>: the card calls the family's deploy driver");
    println!("  (`scripts/aoex.sh <family> {verb} <category> <component>…`). The driver's own options");
    println!("  (--release <tag>, --engine-restart idle, …) come last and are handed on. The run is");
    println!("  recorded like every engine run.");
    println!();
    println!("  Several families run one card each, in dependency order (family-deps.yaml;");
    println!("  reversed for uninstall), and stop at the first failure unless --keep-going true.");
    println!("  Each family still brings its own closure (the driver's --install-deps, default true).");
    println!();
    if verb == "update" {
        println!("  An installation from packages goes to a release as a whole: `aoex update --all true --release <tag>` fetches and checks");
        println!("  every package, makes one backup, then brings the platform and every installed family; the same call goes on after a stop.");
        println!();
    }
    if verb == "uninstall" {
        println!("  --purge true: also the family's data, configuration and account. It names what it would");
        println!("  delete; --dry-run false deletes it for good (four eyes on a production estate).");
    }
    if both {
        println!("  The three forms for one family are one call, with the same options: `aoex bnch {verb} --category host --component bench`");
        println!("  = `aoex {verb} bnch --category host --component bench` = `aoex {verb} --family bnch --category host --component bench`.");
        println!("  The families sdlc and prvd are named by --family only: the words before and after the command are read there as a command of the family itself.");
        println!("  A category and a component always have their parameter, a second family too; a switch always has its value.");
    } else {
        println!("  The family, the category and a component always have their parameter, a switch its value: `aoex <family> {verb}` may be");
        println!("  a command of the family itself.");
    }
    println!("  `aoex {verb} --family ao` is refused: {}", ao_refusal(verb));
}

#[cfg(test)]
mod estate_tests {
    use super::{dependency_order, estate_engine_args, former_lines, installation_call, other_way, parse_families, parse_require_all, purge_call, select_families, todays_form, ESTATE_VERBS, INSTALL_WORDS};

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn leading_families_then_the_category() {
        let known = v(&["pkgm", "prot", "wfen"]);
        let s = select_families("install", &["prot", "ao-pkgm", "host", "all"], &known).unwrap();
        assert_eq!((s.families, s.category, s.keep_going), (v(&["prot", "pkgm"]), v(&["host", "all"]), false));
        let s = select_families("install", &["prot", "host"], &known).unwrap();
        assert_eq!((s.families, s.category), (v(&["prot"]), v(&["host"])), "one family as before");
        let s = select_families("install", &["--all", "--keep-going"], &known).unwrap();
        assert_eq!((s.families, s.keep_going), (known.clone(), true));
        assert!(select_families("install", &["--all", "prot"], &known).is_err());
        assert!(select_families("install", &["ao"], &known).unwrap_err().contains("checkout"));
        assert!(select_families("install", &["nosuch"], &known).unwrap_err().contains("not a family"));
        // the dry run's switch, every form, among the leading words
        let s = select_families("install", &["--dry-run", "prot", "host"], &known).unwrap();
        assert_eq!((s.families, s.category, s.dry_run), (v(&["prot"]), v(&["host"]), true));
        let s = select_families("uninstall", &["--dry-run", "true", "prot"], &known).unwrap();
        assert!(s.dry_run && s.families == v(&["prot"]));
        let s = select_families("update", &["--dry-run=false", "prot"], &known).unwrap();
        assert!(!s.dry_run);
    }

    /// A RENAMED FAMILY'S OLD NAME (an alias for one release) selects the new
    /// family where the fleet knows the new one — and is itself where the
    /// fleet still knows only the old one (before the rename reaches it).
    #[test]
    fn an_aliased_family_name_selects_the_new_family() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let after = v(&["estm", "prot"]);
        for args in [&["--family", "invt"][..], &["--family=ao-invt"], &["invt", "host"]] { // RENAME-KEEP
            assert_eq!(select_families("update", args, &after).unwrap().families, v(&["estm"]), "{args:?}");
        }
        let before = v(&["invt", "prot"]); // RENAME-KEEP
        assert_eq!(select_families("update", &["--family", "invt"], &before).unwrap().families, before[..1].to_vec()); // RENAME-KEEP
        assert!(select_families("update", &["--family", "invt"], &v(&["prot"])).unwrap_err().contains("not a family")); // RENAME-KEEP
    }

    /// A REFUSED OLD NAME selects nothing, in every form, and the refusal
    /// names the new family.
    #[test]
    fn a_refused_family_name_selects_nothing_and_names_the_new_family() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let known = v(&["guip", "iams", "pkct", "pkgm", "prot"]);
        for (old, new) in [("fgui", "guip"), ("pkmg", "pkgm"), ("ctnr", "pkct"), ("uars", "iams"), ("idas", "iams")] { // RENAME-KEEP
            for args in [&["--family", old][..], &[&format!("--family=ao-{old}")], &[old, "host"], &["--family", "prot", "--family", old]] {
                let e = select_families("update", args, &known).unwrap_err();
                assert!(e.contains(&format!("the family {old} was renamed to {new} — `aoex update --family {new}`")), "{args:?}: {e}");
            }
        }
    }

    #[test]
    fn an_installation_from_packages_is_one_call() {
        let known: Vec<String> = vec!["prot".into(), "wfen".into()];
        let call = |a: &[&str]| installation_call(&select_families("update", a, &known).unwrap());
        assert_eq!(call(&["--all", "true", "--release", "v1.1.91"]).unwrap(), ("v1.1.91".into(), String::new()));
        assert_eq!(
            call(&["--all", "true", "--release=v1.1.91", "--no-start", "--upgrade-backup", "false", "--engine-restart=idle"]).unwrap(),
            ("v1.1.91".into(), "--upgrade-backup false -- --no-start --engine-restart idle".into())
        );
        for (bad, says) in [
            (&["--all", "true"][..], "--release <tag>"),
            (&["--all", "true", "--release"], "needs a release"),
            (&["--all", "true", "--category", "podman", "--release", "v1"], "as a whole"),
            (&["--all", "true", "--keep-going", "true", "--release", "v1"], "no --keep-going"),
            (&["--all", "true", "--release", "v1;id"], "not taken here"),
            (&["--all", "true", "--release", "v1", "--token-file", "$(id)"], "not taken here"),
        ] {
            assert!(call(bad).unwrap_err().contains(says), "{bad:?}: {:?}", call(bad));
        }
        let w = |a: &[&str]| other_way(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(w(&["--release", "v1", "--install-from", "github"]) && !w(&["--install-from=package"]) && !w(&["--release", "v1"]));
    }

    /// TODAY'S FORM of each of the six estate commands: the family, the
    /// category and its components by their flags, the switches with their value.
    #[test]
    fn todays_form_names_the_family_and_the_category() {
        let known = v(&["pkgm", "prot", "wfen"]);
        for verb in ESTATE_VERBS {
            let s = select_families(verb, &["--family", "prot", "--category", "host"], &known).unwrap();
            assert_eq!((&s.families, &s.category, s.positional, s.bare.is_empty()), (&v(&["prot"]), &v(&["host"]), false, true), "{verb}");
            assert!(former_lines(verb, "", None, &s, None, "1.1.68").unwrap().is_empty(), "{verb}: today's form has no note");
            assert!(former_lines(verb, "", None, &s, None, "1.1.71").unwrap().is_empty(), "{verb}: and is never refused");
            // the family alone: the category is the default
            let s = select_families(verb, &["--family=ao-prot"], &known).unwrap();
            assert_eq!((s.families, s.category.is_empty(), s.positional), (v(&["prot"]), true, false), "{verb}");
            // several families, the flags in any order, the components, the switches
            let s = select_families(verb, &["--category", "host", "--family", "prot", "--component", "bench", "--family", "pkgm", "--component=all", "--keep-going", "true", "--dry-run", "true"], &known).unwrap();
            assert_eq!((&s.families, &s.category, s.keep_going, s.dry_run), (&v(&["prot", "pkgm"]), &v(&["host", "bench", "all"]), true, true), "{verb}");
            assert!(!s.positional && s.bare.is_empty(), "{verb}");
            // a category with its component in one value
            assert_eq!(select_families(verb, &["--family", "prot", "--category", "host bench"], &known).unwrap().category, v(&["host", "bench"]), "{verb}");
            // every family; false is not said
            let s = select_families(verb, &["--all", "true", "--keep-going", "false", "--dry-run=false"], &known).unwrap();
            assert_eq!((&s.families, s.keep_going, s.dry_run, s.bare.is_empty()), (&known, false, false, true), "{verb}");
            assert_eq!(select_families(verb, &["--all=false", "--family", "prot"], &known).unwrap().families, v(&["prot"]), "{verb}");
            // the driver's options come last and are handed on as they are
            let s = select_families(verb, &["--family", "prot", "--category", "host", "--release", "v1.1.65", "--prebuilt", "true"], &known).unwrap();
            assert_eq!((&s.category, s.positional), (&v(&["host", "--release", "v1.1.65", "--prebuilt", "true"]), false), "{verb}");
            // … and the category named after one of them is still the category
            let s = select_families(verb, &["--family", "prot", "--engine-restart", "idle", "--category", "host"], &known).unwrap();
            assert_eq!(s.category, v(&["host", "--engine-restart", "idle"]), "{verb}");
            // refused
            assert_eq!(select_families(verb, &["--family", "ao"], &known).unwrap_err(), super::ao_refusal(verb), "{verb}");
            assert!(select_families(verb, &["--family", "nosuch"], &known).unwrap_err().contains("`nosuch` is not a family of this fleet; the families: pkgm, prot, wfen"), "{verb}");
            assert!(select_families(verb, &["--family"], &known).unwrap_err().contains("--family needs a value"), "{verb}");
            assert!(select_families(verb, &["--family", "--category", "host"], &known).unwrap_err().contains("--family needs a value"), "{verb}");
            assert!(select_families(verb, &["--category", "host"], &known).unwrap_err().contains("which family? — --family <family>"), "{verb}");
            assert!(select_families(verb, &["--all", "true", "--family", "prot"], &known).unwrap_err().contains("not both"), "{verb}");
            assert!(select_families(verb, &["--family", "prot", "--category", "host", "--category", "docker"], &known).unwrap_err().contains("--category is said twice"), "{verb}");
            assert!(select_families(verb, &["--family", "prot", "--category", "host", "bench"], &known).unwrap_err().contains("`bench` stands alone"), "{verb}");
            assert!(select_families(verb, &["--family", "prot", "--dry-run=maybe"], &known).unwrap_err().contains("--dry-run takes true or false"), "{verb}");
        }
    }

    /// THE FORMER FORM of each of the six estate commands still selects what
    /// it selected, and is named with today's form; from v1.1.71 it is refused.
    #[test]
    fn the_former_form_runs_as_before_and_is_named() {
        let known = v(&["pkgm", "prot", "wfen"]);
        let note = |verb: &str, typed: &[&str], as_of: &str| -> Result<Vec<String>, String> {
            let s = select_families(verb, typed, &known).unwrap();
            former_lines(verb, &format!("aoex {verb} {}", typed.join(" ")), None, &s, None, as_of)
        };
        for verb in ESTATE_VERBS {
            // the family and the category as positional words: the same selection as today's form
            let old = select_families(verb, &["prot", "host"], &known).unwrap();
            let new = select_families(verb, &["--family", "prot", "--category", "host"], &known).unwrap();
            assert_eq!((&old.families, &old.category, old.keep_going, old.dry_run), (&new.families, &new.category, new.keep_going, new.dry_run), "{verb}");
            assert!(old.positional && !new.positional, "{verb}");
            assert_eq!(
                note(verb, &["prot", "host"], "1.1.68").unwrap(),
                [format!("warning: aoex {verb} prot host is an old form — write aoex {verb} --family prot --category host (the old one is refused from v1.1.71)")],
                "{verb}"
            );
            // one family alone: a full form of install and uninstall, a former form of the other four
            if super::FAMILY_FORM_VERBS.contains(verb) {
                assert!(note(verb, &["prot"], "1.1.68").unwrap().is_empty() && note(verb, &["prot"], "1.1.81").unwrap().is_empty(), "{verb}");
            } else {
                assert_eq!(note(verb, &["prot"], "1.1.68").unwrap(), [format!("warning: aoex {verb} prot is an old form — write aoex {verb} --family prot (the old one is refused from v1.1.71)")], "{verb}");
            }
            // several families, a component, a driver option, bare switches: one line says the whole call
            let old = select_families(verb, &["--dry-run", "prot", "ao-pkgm", "--keep-going", "host", "bench", "--release", "v1.1.65"], &known).unwrap();
            assert_eq!((&old.families, &old.category, old.keep_going, old.dry_run), (&v(&["prot", "pkgm"]), &v(&["host", "bench", "--release", "v1.1.65"]), true, true), "{verb}");
            assert_eq!(
                note(verb, &["--dry-run", "prot", "ao-pkgm", "--keep-going", "host", "bench", "--release", "v1.1.65"], "1.1.68").unwrap(),
                [format!(
                    "warning: aoex {verb} --dry-run prot ao-pkgm --keep-going host bench --release v1.1.65 is an old form — write aoex {verb} --family prot --family pkgm --category host --component bench --release v1.1.65 --keep-going true --dry-run true (the old one is refused from v1.1.71)"
                )],
                "{verb}"
            );
            // a switch without its value beside today's flags: its own line
            assert_eq!(
                note(verb, &["--all", "--keep-going"], "1.1.68").unwrap(),
                ["warning: --all without a value is an old form — write --all true (the old one is refused from v1.1.71)", "warning: --keep-going without a value is an old form — write --keep-going true (the old one is refused from v1.1.71)"],
                "{verb}"
            );
            assert_eq!(note(verb, &["--family", "prot", "--dry-run"], "1.1.68-3-g1a2b3c4").unwrap().len(), 1, "{verb}");
            // from the release that refuses the former forms on
            assert_eq!(note(verb, &["prot", "host"], "1.1.71").unwrap_err(), format!("aoex {verb} prot host is an old form, refused since v1.1.71 — write aoex {verb} --family prot --category host"), "{verb}");
            assert!(note(verb, &["prot", "host"], "1.1.70-4-g1a2b3c4").is_err() && note(verb, &["prot", "host"], "1.1.70-dirty").is_ok() && note(verb, &["prot", "host"], "1.1.69-4-g1a2b3c4").is_ok(), "a build past v1.1.70 is on the way to v1.1.71");
            assert_eq!(note(verb, &["--all"], "v1.1.71").unwrap_err(), "--all without a value is an old form, refused since v1.1.71 — write --all true", "{verb}");
            assert!(note(verb, &["--all", "true"], "1.1.71").unwrap().is_empty(), "{verb}");
        }
        // the family form names the family by its place: only the category is a former form there
        let s = select_families("install", &["--family", "bnch", "host", "bench"], &v(&["bnch"])).unwrap();
        assert_eq!(todays_form("install", Some("bnch"), &s, None), "aoex bnch install --category host --component bench");
        assert_eq!(
            former_lines("install", "aoex bnch install host bench", Some("bnch"), &s, None, "1.1.68").unwrap(),
            ["warning: aoex bnch install host bench is an old form — write aoex bnch install --category host --component bench (the old one is refused from v1.1.71)"]
        );
        let s = select_families("uninstall", &["--family", "bnch"], &v(&["bnch"])).unwrap();
        assert!(former_lines("uninstall", "aoex bnch uninstall", Some("bnch"), &s, None, "1.1.71").unwrap().is_empty());
        // the release is read as the families read it
        assert!(super::former_expired("1.1.71") && super::former_expired("v1.2.0") && super::former_expired("1.1.71-2-gabc"));
        assert!(!super::former_expired("1.1.68") && !super::former_expired("1.1.68-41-g0aa9da7d-dirty") && !super::former_expired("unknown"));
    }

    /// BOTH ORDERS: `aoex install prot` selects exactly what `--family prot` and
    /// the family form select, without a note in any release, wherever the word
    /// stands among the options.
    #[test]
    fn one_family_by_its_word_is_the_same_call() {
        let known = v(&["pkgm", "prot", "prvd", "sdlc"]);
        for verb in super::FAMILY_FORM_VERBS {
            for (word, flag) in [
                (&["prot"][..], &["--family", "prot"][..]),
                (&["ao-prot"], &["--family", "ao-prot"]),
                (&["prot", "--category", "host", "--component", "bench"], &["--family", "prot", "--category", "host", "--component", "bench"]),
                (&["--dry-run", "true", "prot"], &["--dry-run", "true", "--family", "prot"]),
                (&["prot", "--dry-run", "true", "--release", "v1.1.65"], &["--family", "prot", "--dry-run", "true", "--release", "v1.1.65"]),
            ] {
                let a = select_families(verb, word, &known).unwrap();
                assert_eq!(a, select_families(verb, flag, &known).unwrap(), "{verb} {word:?}");
                let before = super::family_estate_form(&[&[word.iter().find(|w| w.ends_with("prot")).unwrap(), *verb][..], &word.iter().filter(|w| !w.ends_with("prot")).copied().collect::<Vec<_>>()].concat()).unwrap();
                assert_eq!(a, select_families(verb, &before[1..].iter().map(String::as_str).collect::<Vec<_>>(), &known).unwrap(), "{verb} {word:?}: the family form");
                assert!(!a.positional && former_lines(verb, "", None, &a, None, "9.9.9").unwrap().is_empty(), "{verb} {word:?}");
            }
            let refused = |typed: &[&str], family_form: Option<&str>| {
                let s = select_families(verb, typed, &known).unwrap();
                former_lines(verb, "TYPED", family_form, &s, None, "9.9.9").unwrap_err()
            };
            // more words than the one family: refused, with the whole call
            assert!(refused(&["prot", "pkgm"], None).ends_with(&format!("write aoex {verb} --family prot --family pkgm")));
            assert!(refused(&["prot", "host", "bench"], None).ends_with(&format!("write aoex {verb} --family prot --category host --component bench")));
            assert!(refused(&["prot", "--family", "pkgm"], None).ends_with("--family prot --family pkgm"));
            assert!(refused(&["prot", "--release", "v1", "--family", "pkgm"], None).contains("--family prot --family pkgm"));
            assert!(refused(&["--family", "prot", "pkgm"], Some("prot")).ends_with(&format!("write aoex {verb} --family prot --family pkgm")), "a second family is not lost");
            // a bare switch keeps its own message
            assert!(refused(&["prot", "--dry-run"], None).starts_with("--dry-run without a value is an old form"));
            // the families whose own command has that name: by the flag only
            for own in ["sdlc", "prvd"] {
                assert!(refused(&[own], None).ends_with(&format!("write aoex {verb} --family {own}")));
                assert!(!select_families(verb, &["--family", own], &known).unwrap().positional);
            }
        }
        for verb in ["update", "verify", "rebuild", "build"] {
            assert!(select_families(verb, &["prot"], &known).unwrap().positional, "{verb}: may be the family's own command in the other order");
        }
    }

    /// A word that is no family: the families, and the nearest one.
    #[test]
    fn a_mistyped_family_is_answered_with_the_nearest() {
        let known = v(&["pkgm", "prot", "wfen"]);
        for args in [&["prto"][..], &["--family", "prto"], &["ao-prto", "--category", "host"]] {
            let e = select_families("install", args, &known).unwrap_err();
            assert!(e.contains("is not a family of this fleet; the families: pkgm, prot, wfen — did you mean `aoex install --family prot`?"), "{args:?}: {e}");
        }
        assert!(!select_families("install", &["zzzzzz"], &known).unwrap_err().contains("did you mean"));
    }

    /// uninstall --purge true: today's form, the bare switch, and no purge.
    #[test]
    fn a_purge_takes_its_value() {
        let known = v(&["pkgm", "prot"]);
        let (s, approval) = purge_call("uninstall", &["--family", "prot", "--purge", "true", "--dry-run", "false", "--approval", "ap-1"], &known).unwrap();
        assert_eq!((s.families.clone(), s.purge, s.dry_run, s.positional, s.bare.is_empty(), approval.as_deref()), (v(&["prot"]), true, false, false, true, Some("ap-1")));
        assert_eq!(todays_form("uninstall", None, &s, approval.as_deref()), "aoex uninstall --family prot --purge true --dry-run false --approval ap-1");
        let (s, _) = purge_call("uninstall", &["--purge=true", "--family", "prot", "--category", "host"], &known).unwrap();
        assert!(s.purge && s.dry_run && s.category.is_empty(), "the category host is the whole family");
        // the bare switch is the former form
        let (s, _) = purge_call("uninstall", &["prot", "--purge"], &known).unwrap();
        assert_eq!((s.purge, s.positional, s.bare.clone()), (true, false, vec!["--purge"]));
        assert_eq!(
            former_lines("uninstall", "aoex uninstall prot --purge", None, &s, None, "1.1.68").unwrap(), // former-form: keep
            ["warning: --purge without a value is an old form — write --purge true (the old one is refused from v1.1.71)"]
        );
        // the family by its word, by the flag and before the command: one purge
        let calls = [&["prot", "--purge", "true", "--dry-run", "false", "--approval", "ap-1"][..], &["--family", "prot", "--purge", "true", "--dry-run", "false", "--approval", "ap-1"]];
        let [a, b] = calls.map(|c| purge_call("uninstall", c, &known).unwrap());
        assert_eq!(a, b);
        let (s, _) = purge_call("uninstall", &["--family", "prot", "--purge"], &known).unwrap();
        assert_eq!(former_lines("uninstall", "", None, &s, None, "1.1.68").unwrap(), ["warning: --purge without a value is an old form — write --purge true (the old one is refused from v1.1.71)"]);
        // --purge false is no purge
        assert!(!purge_call("uninstall", &["--family", "prot", "--purge", "false"], &known).unwrap().0.purge);
        assert_eq!(super::without_purge(&["--family", "prot", "--purge", "false", "--dry-run", "true"]), ["--family", "prot", "--dry-run", "true"]);
        assert_eq!(super::without_purge(&["--purge=false", "prot"]), ["prot"]);
        assert!(super::purge_asked(&["prot", "--purge=true"]) && super::purge_asked(&["--purge"]) && !super::purge_asked(&["prot", "--purged"]));
        assert!(purge_call("uninstall", &["--family", "prot", "--purge=perhaps"], &known).unwrap_err().contains("--purge takes true or false"));
        assert!(purge_call("uninstall", &["--all", "true", "--purge", "true"], &known).unwrap_err().contains("--all is not taken"));
        assert!(purge_call("update", &["--family", "prot", "--purge", "true"], &known).unwrap_err().contains("--purge is an option of uninstall"));
    }

    #[test]
    fn a_purge_is_a_dry_run_unless_told_and_names_its_families() {
        let known = v(&["pkgm", "prot"]);
        for args in [&["prot", "--purge"][..], &["--purge", "prot"], &["prot", "host", "--purge"], &["--dry-run", "prot", "--purge"]] {
            let (s, _) = purge_call("uninstall", args, &known).unwrap();
            assert_eq!((s.families, s.dry_run), (v(&["prot"]), true), "{args:?}");
        }
        for args in [&["prot", "--purge", "--dry-run", "false"][..], &["pkgm", "prot", "--dry-run=false", "--purge"]] {
            assert!(!purge_call("uninstall", args, &known).unwrap().0.dry_run, "{args:?}");
        }
        assert_eq!(purge_call("uninstall", &["prot", "--purge", "--dry-run", "false", "--approval", "ap-1"], &known).unwrap().1.as_deref(), Some("ap-1"));
        assert!(purge_call("uninstall", &["prot", "pkgm", "--purge", "--approval", "ap-1"], &known).is_err());
        for (verb, args) in [("update", &["prot", "--purge"][..]), ("uninstall", &["--all", "--purge"]), ("uninstall", &["prot", "bin", "--purge"]), ("uninstall", &["prot", "--keep-going", "--purge"]), ("uninstall", &["ao", "--purge"])] {
            assert!(purge_call(verb, args, &known).is_err(), "{verb} {args:?}");
        }
    }

    #[test]
    fn update_takes_families_a_category_and_the_dry_run_switch() {
        let known = v(&["pkgm", "prot"]);
        let s = select_families("update", &["prot", "ao-pkgm", "host", "all"], &known).unwrap();
        assert_eq!((s.families, s.category, s.dry_run), (v(&["prot", "pkgm"]), v(&["host", "all"]), false));
        let s = select_families("update", &["--all", "--dry-run", "true"], &known).unwrap();
        assert_eq!((s.families, s.dry_run), (known.clone(), true));
        assert_eq!(select_families("update", &["ao"], &known).unwrap_err(), super::ao_refusal("update"));
        assert!(super::ao_refusal("update").contains("`scripts/aoex.sh update ao`"));
        assert_eq!(super::card_owners("update"), ["sdlc"], "the update card is sdlc's");
        let args = estate_engine_args(std::path::Path::new("/h/sdlc/specs/run/wf/base/update.yaml"), "prot", "host");
        assert_eq!(args[3], "/h/sdlc/specs/run/wf/base/update.yaml");
    }

    #[test]
    fn verify_takes_families_keeps_going_and_refuses_ao() {
        let known = v(&["pkgm", "prot"]);
        let s = select_families("verify", &["--keep-going", "prot", "pkgm"], &known).unwrap();
        assert_eq!((s.families, s.keep_going, s.category.is_empty()), (v(&["prot", "pkgm"]), true, true));
        // a family named twice is verified once
        assert_eq!(select_families("verify", &["prot", "ao-prot"], &known).unwrap().families, v(&["prot"]));
        assert!(select_families("verify", &["ao", "host"], &known).unwrap_err().contains("`scripts/aoex.sh verify ao`"));
        assert!(select_families("verify", &["nosuch"], &known).unwrap_err().contains("`nosuch` is not a family of this fleet; the families: pkgm, prot"));
        assert_eq!(super::card_owners("verify"), ["sdlc"], "the verify card is sdlc's");
        // BUILD AND REBUILD (user 2026-12-04) are estate verbs of sdlc's too
        for verb in ["rebuild", "build"] {
            assert!(ESTATE_VERBS.contains(&verb));
            assert_eq!(super::card_owners(verb), ["sdlc"], "the {verb} card is sdlc's");
            let s = select_families(verb, &["prot", "host"], &known).unwrap();
            assert_eq!((s.families, s.category), (v(&["prot"]), v(&["host"])));
            assert!(select_families(verb, &["ao"], &known).unwrap_err().contains(&format!("`scripts/aoex.sh {verb} ao`")));
        }
        // verify is the same order as install: dependencies first
        let deps = parse_require_all("families:\n- family: prot\n  require-all: [ao, pkgm, prot]\n");
        assert_eq!(dependency_order(&v(&["prot", "pkgm"]), &deps, false), v(&["pkgm", "prot"]));
    }

    // tests: rebuild, build
    #[test]
    fn rebuild_and_build_run_sdlcs_card_of_that_name() {
        let known = v(&["pkgm", "prot"]);
        for verb in ["rebuild", "build"] {
            let s = select_families(verb, &["ao-prot", "pkgm", "host", "all"], &known).unwrap();
            assert_eq!((s.families, s.category, s.dry_run), (v(&["prot", "pkgm"]), v(&["host", "all"]), false));
            let s = select_families(verb, &["--dry-run", "prot"], &known).unwrap();
            assert!(s.dry_run && s.families == v(&["prot"]) && s.category.is_empty());
            assert!(select_families(verb, &["nosuch"], &known).unwrap_err().contains("is not a family of this fleet"));
            assert_eq!(select_families(verb, &["ao"], &known).unwrap_err(), super::ao_refusal(verb));
            let card = format!("/h/sdlc/specs/run/wf/base/{verb}.yaml");
            let args = estate_engine_args(std::path::Path::new(&card), "prot", "host");
            assert_eq!(args[..4], ["workflow", "run", "--file", card.as_str()]);
            assert!(args.contains(&"FAMILY=prot".to_string()) && args.contains(&"DEPLOY_CATEGORY=host".to_string()));
        }
    }

    #[test]
    fn keygen_needs_a_package_and_refuses_before_any_plugin_runs() {
        let now = std::time::Instant::now;
        assert_eq!(super::general_command("keygen", &["--algorithm", "ed25519"], false, now()), super::EXIT_USAGE);
        assert_eq!(super::general_command("keygen", &["--package"], false, now()), super::EXIT_USAGE, "--package without a value");
        assert_eq!(super::general_command("keygen", &["-p"], false, now()), super::EXIT_USAGE);
    }

    #[test]
    fn dependencies_first_and_reversed_for_uninstall() {
        let deps = parse_require_all("families:\n- family: prot\n  require-all: [ao, pkgm, prot, wfen]\n- family: pkgm\n  require-all: [ao, pkgm, wfen]\n- family: wfen\n  require-all: [ao, wfen]\n");
        assert_eq!(deps["prot"], v(&["ao", "pkgm", "prot", "wfen"]));
        let sel = v(&["prot", "pkgm", "wfen"]);
        assert_eq!(dependency_order(&sel, &deps, false), v(&["wfen", "pkgm", "prot"]));
        assert_eq!(dependency_order(&sel, &deps, true), v(&["prot", "pkgm", "wfen"]));
        assert_eq!(dependency_order(&v(&["prot", "x"]), &deps, false), v(&["prot", "x"]), "unknown keeps its place");
    }

    #[test]
    fn the_registry_names_the_installable_families() {
        let t = "# head\n[repo.ao-base]\noffering = \"commons\"\nposition = [\"embedded\"]\n\n[repo.ao-gone]\nretired = true\n\
                 [repo.ao-ao]\noffering = \"product\"\n[repo.ao-prot]\noffering = \"product\" # x\n\
                 [repo.ao-pkgm]\nposition = [\"product\"]\n[other]\nretired = true\n\
                 [repo.ao-ghub-mirr]\nfleet-tooling = true\n[repo.ao-parq]\noffering = \"utility\"\n\
                 [repo.ao]\noffering = \"product\"\n[repo.snap]\noffering = \"product\"\n";
        // fleet tooling is no family; a utility is installable like any other;
        // a bare key (`[repo.snap]`) reads like the `ao-` one
        assert_eq!(parse_families(t), ["parq", "pkgm", "prot", "snap"]);
    }

    #[test]
    fn translate_goes_to_the_ao_driver() {
        let ao = super::AoPlane { repos: "/a/ao/REPOS.toml".into(), card: "/a/ao/specs/run/wf/base/translate.yaml".into() };
        assert_eq!(super::translate_driver(&ao), std::path::PathBuf::from("/a/ao/scripts/aoex.sh"));
        // a switch takes true or false; the driver is handed the switch alone
        let (words, bare) = super::translate_driver_args(&["--estimate", "true", "--set", "all", "--yes", "false", "--status=true", "--review=false", "--rule", "true"]);
        assert_eq!(words, ["ao", "translate", "--estimate", "--set", "all", "--status", "--rule", "true"]);
        assert!(bare.is_empty());
        // the former form: the switch without its value, read as true and named
        let (words, bare) = super::translate_driver_args(&["--estimate", "--set", "all", "--dry-run"]);
        assert_eq!(words, ["ao", "translate", "--estimate", "--set", "all", "--dry-run"]);
        assert_eq!(bare, ["--estimate", "--dry-run"]);
        // no family may be named like the ao command word
        for p in aoex::WELL_KNOWN_PLUGINS {
            assert_ne!(p.short, super::AO_TRANSLATE, "family {} equals ao's translate command", p.short);
        }
    }

    #[test]
    fn the_engine_runs_the_card_with_the_family() {
        let a = estate_engine_args(std::path::Path::new("/a/ao/specs/run/wf/base/install.yaml"), "prot", "host all");
        assert_eq!(
            a,
            ["workflow", "run", "--file", "/a/ao/specs/run/wf/base/install.yaml", "--param", "FAMILY=prot", "--param", "DEPLOY_CATEGORY=host all"]
        );
    }

    #[test]
    fn no_well_known_family_is_named_like_an_estate_verb() {
        for p in aoex::WELL_KNOWN_PLUGINS {
            assert!(!ESTATE_VERBS.contains(&p.short), "family {} equals an estate verb", p.short);
        }
    }

    /// THE GATE (like the prvd one): no fleet family — no `<id>` checkout
    /// beside this repo, no `[repo.<id>]` in the fleet registry — may be
    /// named install | uninstall | update | verify: `aoex install …` could
    /// no longer reach it.
    #[test]
    fn no_family_is_named_like_an_install_word() {
        let fleet = super::fleet_root(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        if let Ok(t) = std::fs::read_to_string(super::checkout_dir(&fleet, "ao").join(super::REGISTRY_FILE)) {
            for fam in fndn_prim::fleet::Registry::parse(&t).unwrap().families() {
                assert!(!INSTALL_WORDS.contains(&fam), "REPOS.toml: family {fam} equals an install word");
            }
        }
        assert!(super::family_like("prot") && !super::family_like("Prot") && !super::family_like("a-b") && !super::family_like(""));
    }

    #[test]
    fn no_fleet_family_is_named_like_an_estate_verb() {
        let fleet = super::fleet_root(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        for (fam, dir) in super::fleet_checkouts(&fleet) {
            if dir.join("Cargo.toml").is_file() || dir.join("scripts/aoex.sh").is_file() {
                assert!(!ESTATE_VERBS.contains(&fam.as_str()), "repository {}: the family id equals an estate verb", dir.display());
            }
        }
        if let Ok(t) = std::fs::read_to_string(super::checkout_dir(&fleet, "ao").join(super::REGISTRY_FILE)) {
            for fam in fndn_prim::fleet::Registry::parse(&t).unwrap().families() {
                assert!(!ESTATE_VERBS.contains(&fam), "REPOS.toml: family {fam} equals an estate verb");
            }
        }
    }
}

/// The verbs of `aoex prvd` (ao-prvd's `prvd_manifest::PRVD_VERBS`, kept
/// equal by hand: the dispatcher depends on no family). The first word after
/// `prvd` is a family id or one of these, so no family may be named like one.
const PRVD_VERBS: &[&str] = &[
    "help", "list", "show", "check", "connections", "points", "catalogue", "share", "unshare", "install",
    "uninstall", "describe", "invoke", "status", "cancel", "logs", "secret",
];

/// D17: `aoex <family> prvd [args…]` → `aoex prvd <family> [args…]`
/// (`ao-<family>` accepted). None = not this form; Err = a family id that
/// equals a prvd verb (`aoex list prvd …` could not be told apart).
fn prvd_form(args: &[&str]) -> Option<Result<Vec<String>, String>> {
    if args.len() < 2 || args[1] != "prvd" || args[0] == "prvd" || args[0].starts_with('-') {
        return None;
    }
    let family = args[0].strip_prefix("ao-").unwrap_or(args[0]);
    if PRVD_VERBS.contains(&family) {
        return Some(Err(format!(
            "`{family}` is a prvd verb, not a family — no family may be named like one; \
             did you mean `aoex prvd {family} …`?"
        )));
    }
    let mut out = vec!["prvd".to_string(), family.to_string()];
    out.extend(args[2..].iter().map(|a| a.to_string()));
    Some(Ok(out))
}

#[cfg(test)]
mod prvd_tests {
    use super::{prvd_form, PRVD_VERBS};

    #[test]
    fn the_family_form_is_the_prvd_form() {
        let ok = |a: &[&str]| prvd_form(a).unwrap().unwrap();
        assert_eq!(ok(&["wfen", "prvd", "list", "--point", "wfen.runner"]), ["prvd", "wfen", "list", "--point", "wfen.runner"]);
        assert_eq!(ok(&["ao-snap", "prvd"]), ["prvd", "snap"]);
        assert_eq!(ok(&["sapi", "prvd", "show", "sap"]), ["prvd", "sapi", "show", "sap"]);
        // not the form: plain dispatch, prvd itself, a family verb
        assert!(prvd_form(&["prvd", "wfen", "list"]).is_none());
        assert!(prvd_form(&["prvd", "prvd"]).is_none());
        assert!(prvd_form(&["wfen", "run", "prvd"]).is_none());
        assert!(prvd_form(&["wfen"]).is_none());
    }

    #[test]
    fn a_family_named_like_a_prvd_verb_is_refused() {
        let e = prvd_form(&["list", "prvd"]).unwrap().unwrap_err();
        assert!(e.contains("is a prvd verb"), "{e}");
        assert!(prvd_form(&["ao-check", "prvd"]).unwrap().is_err());
    }

    #[test]
    fn no_well_known_family_is_named_like_a_prvd_verb() {
        for p in aoex::WELL_KNOWN_PLUGINS {
            assert!(!PRVD_VERBS.contains(&p.short), "family {} equals a prvd verb", p.short);
        }
    }

    /// The fleet checkout beside this repo, when there is one: no
    /// `aoex-<family>` package is named like a prvd verb.
    #[test]
    fn no_fleet_family_is_named_like_a_prvd_verb() {
        let fleet = super::fleet_root(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        for (fam, dir) in super::fleet_checkouts(&fleet) {
            if dir.join("Cargo.toml").is_file() || dir.join("scripts/aoex.sh").is_file() {
                assert!(!PRVD_VERBS.contains(&fam.as_str()), "repository {}: the family id equals a prvd verb", dir.display());
            }
        }
    }
}

/// One of aoex's own GENERAL commands (`gen-specs-cli`, `gen-man`, `keygen`):
/// parse `--package <family>` (accepts `ao-<family>` too), resolve the
/// family binary, and drive its internal introspection seam — the
/// hidden verb of the same name. The family does not own the command;
/// aoex implements it for all families by delegation.
fn general_command(verb: &str, args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let mut package: Option<&str> = None;
    let mut passthrough: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--package" | "-p" => {
                if i + 1 >= args.len() {
                    eprintln!("aoex {verb}: --package needs a value");
                    return EXIT_USAGE;
                }
                package = Some(args[i + 1]);
                i += 2;
            }
            other => {
                passthrough.push(other);
                i += 1;
            }
        }
    }
    // The dispatcher's OWN page: `--package aoex` names it, and the
    // bare fleet-driver spelling `aoex gen-man --out <dir>` (no
    // package — how drive-generate invokes every binary) means it too;
    // there is no aoex-aoex plugin to delegate to.
    if verb == "gen-man"
        && (package.map(|p| p.strip_prefix("ao-").unwrap_or(p)) == Some("aoex")
            || (package.is_none() && passthrough.contains(&"--out")))
    {
        return gen_own_man(&passthrough);
    }
    let Some(package) = package else {
        eprintln!(
            "aoex {verb}: --package <family> is required in this general \
             form (e.g. `aoex {verb} --package pkgm`) — or name the \
             family as the command word: `aoex pkgm {verb} …`"
        );
        return EXIT_USAGE;
    };
    // Accept the repo spelling (`ao-pkgm`) as well as the family code.
    let mut family = package.strip_prefix("ao-").unwrap_or(package);
    // a renamed family's old name (an alias for one release): the new one,
    // with the notice — while the old program alone is there, the old name
    if let Some(new) = aliased_family(&[family]).filter(|new| !old_program_only(family, new)) {
        eprintln!("aoex {verb}: the family {family} is now {new} — `--package {new}` (the old name goes after one release)");
        family = new;
    }
    // its one release over: refused, with the new one
    if let Some(new) = renamed_to(family) {
        eprintln!("aoex {verb}: the family {family} was renamed to {new} — `--package {new}`");
        return EXIT_USAGE;
    }

    let env = Env::from_process();
    let Some(resolved) = resolve(&env, family) else {
        eprintln!(
            "aoex {verb}: plugin not found: aoex-{family}\n\
             searched: ${envvar} (unset or no match), {install}, $PATH",
            envvar = aoex::AO_PLUGIN_DIR_ENV,
            install = env.effective_install_dir().display(),
        );
        return EXIT_PLUGIN_NOT_FOUND;
    };

    let status = child::status(
        Command::new(&resolved.path)
            .arg(verb)
            .args(&passthrough)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit()),
    );
    let code = match status {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("aoex {verb}: failed to exec {}: {}", resolved.path.display(), e);
            return 1;
        }
    };
    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
}

fn plugin_subcommand(args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let env = Env::from_process();

    // the command's words in the canonical order: `list plugins`, `plugin path`
    let words: Vec<&str> = match args {
        ["list", "plugins" | "plugin", ..] | ["plugin" | "plugins", "list", ..] | ["plugin" | "plugins"] => vec!["list"],
        ["plugin" | "plugins", rest @ ..] => rest.to_vec(),
        _ => vec![args.get(1).copied().unwrap_or("")],
    };
    match words.first().copied() {
        None => unreachable!("the words of a plugin call"),
        Some("list") => {
            for p in list_plugins(&env) {
                let source_label = match p.source {
                    Source::Env => "env",
                    Source::Install => "install",
                    Source::SelfDir => "self",
                    Source::Path => "path",
                };
                println!("{}\t{}\t{}", p.name, source_label, p.path.display());
            }
            if elapsed {
                eprintln!("aoex: elapsed {:.3?}", started.elapsed());
            }
            0
        }
        Some("path") => {
            let Some(name) = words.get(1) else {
                eprintln!("aoex: usage: aoex plugin path <n>");
                return EXIT_USAGE;
            };
            match resolve(&env, name) {
                Some(r) => {
                    println!("{}", r.path.display());
                    0
                }
                None => {
                    eprintln!("aoex: plugin not found: aoex-{name}");
                    EXIT_PLUGIN_NOT_FOUND
                }
            }
        }
        Some(w @ ("verify" | "record")) => plugin_integrity(w, &words[1..], &env),
        Some(other) => {
            eprintln!(
                "aoex: unknown command: {} {other}\n\
                 usage: aoex list plugins | aoex plugin path <n> | aoex plugin verify|record [--family <f>]…",
                args[0]
            );
            EXIT_USAGE
        }
    }
}

/// `aoex completion bash|zsh|fish|powershell`: the shell's script on stdout
fn completion_command(args: &[&str]) -> u8 {
    match args {
        [shell] => match complete::script(shell) {
            Some(s) => {
                print!("{s}");
                0
            }
            None => {
                eprintln!("aoex completion: no script for the shell {shell} — one of {}", complete::SHELLS.join(", "));
                EXIT_USAGE
            }
        },
        _ => {
            eprintln!("aoex completion: which shell? — `aoex completion <shell>` ({})", complete::SHELLS.join(" | "));
            EXIT_USAGE
        }
    }
}

/// the families completion offers: every resolvable plugin and the shipped
/// well-known names
fn completion_families(env: &Env) -> Vec<String> {
    let mut v: Vec<String> = list_plugins(env).into_iter().map(|p| p.name).collect();
    v.extend(WELL_KNOWN_PLUGINS.iter().filter(|p| p.maturity == aoex::PluginMaturity::Shipped).map(|p| p.short.to_string()));
    v.sort();
    v.dedup();
    v
}

/// the hidden `aoex __complete <words…>`: one candidate per line, never an error
fn complete_words(words: &[&str]) -> u8 {
    let env = Env::from_process();
    let families = completion_families(&env);
    let home = fndn_prim::place::home_given(&|k| std::env::var(k).ok());
    let spec_of = |fam: &str| {
        let r = resolve(&env, fam)?;
        complete::spec_cached(home.as_deref(), fam, &r.path, &|b| ask::spec_of(b))
    };
    for c in complete::candidates(words, &families, &spec_of) {
        println!("{c}");
    }
    0
}

/// `aoex plugin verify|record [--family <f>]… [--strict true] [--dry-run true]`
/// (gap A8, `integrity.rs`)
fn plugin_integrity(word: &str, args: &[&str], env: &Env) -> u8 {
    let mut families: Vec<String> = Vec::new();
    let mut dry = false;
    let mut strict = false;
    let mut i = 0;
    while i < args.len() {
        let (flag, glued) = match args[i].split_once('=') {
            Some((f, v)) => (f, Some(v)),
            None => (args[i], None),
        };
        let value = match glued {
            Some(v) => Some(v),
            None => {
                i += 1;
                args.get(i).copied()
            }
        };
        match (flag, value) {
            ("--family", Some(v)) => families.push(v.to_string()),
            ("--dry-run", Some(v @ ("true" | "false"))) if word == "record" => dry = v == "true",
            ("--strict", Some(v @ ("true" | "false"))) if word == "verify" => strict = v == "true",
            _ => {
                eprintln!("aoex plugin {word}: unknown or incomplete argument `{}` — `aoex plugin {word} [--family <family>]… {}`", args[i.min(args.len() - 1)], if word == "record" { "[--dry-run true]" } else { "[--strict true]" });
                return EXIT_USAGE;
            }
        }
        i += 1;
    }
    let Some(home) = fndn_prim::place::home_given(&|k| std::env::var(k).ok()) else {
        eprintln!("aoex plugin {word}: AO_HOME is not set — the manifest lives in $AO_HOME/config/aoex/plugins.sha256");
        return EXIT_USAGE;
    };
    let manifest = integrity::manifest_path(&home);
    let mut recorded = std::fs::read_to_string(&manifest).map(|t| integrity::parse(&t)).unwrap_or_default();
    let found: Vec<(String, Option<std::path::PathBuf>)> = if families.is_empty() {
        let mut v: Vec<(String, Option<std::path::PathBuf>)> = list_plugins(env).into_iter().map(|p| (p.name, Some(p.path))).collect();
        if word == "verify" {
            for f in recorded.keys() {
                if !v.iter().any(|(n, _)| n == f) {
                    v.push((f.clone(), None));
                }
            }
        }
        v
    } else {
        families.iter().map(|f| (f.clone(), resolve(env, f).map(|r| r.path))).collect()
    };
    if word == "record" {
        let mut n = 0;
        for (fam, path) in &found {
            let Some(path) = path else {
                eprintln!("aoex plugin record: plugin not found: aoex-{fam}");
                return EXIT_PLUGIN_NOT_FOUND;
            };
            match integrity::digest(path) {
                Ok(hex) => {
                    println!("{fam}\t{hex}\t{}", path.display());
                    recorded.insert(fam.clone(), hex);
                    n += 1;
                }
                Err(e) => {
                    eprintln!("aoex plugin record: {}: {e}", path.display());
                    return 1;
                }
            }
        }
        if dry {
            println!("DRY RUN — aoex plugin record: {n} digest(s) would be written to {}", manifest.display());
            return 0;
        }
        let text = integrity::render(&recorded);
        let written = manifest
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(manifest.with_extension("sha256.tmp"), text))
            .and_then(|_| std::fs::rename(manifest.with_extension("sha256.tmp"), &manifest));
        if let Err(e) = written {
            eprintln!("aoex plugin record: write {}: {e}", manifest.display());
            return 1;
        }
        println!("recorded {n} digest(s) in {}", manifest.display());
        return 0;
    }
    let mut count = integrity::Count::default();
    for (fam, path) in &found {
        let actual = path.as_ref().and_then(|p| integrity::digest(p).ok());
        let st = integrity::state_of(recorded.get(fam), actual.as_deref());
        println!("{fam}\t{}\t{}", st.word(), path.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
        count.add(&st);
    }
    // the result in one line (stderr: stdout stays one line per plugin), and
    // said plainly when no binary was compared with a digest
    eprintln!("aoex plugin verify: {}", count.summary());
    if count.nothing_verified() {
        eprintln!("aoex plugin verify: NOTHING IS VERIFIED — no binary of {} was compared with a recorded digest ({}); `aoex plugin record` records the digests", if families.is_empty() { "any plugin" } else { "the plugins named" }, manifest.display());
    }
    u8::from(count.failed(strict))
}

fn print_help() {
    let env = Env::from_process();
    let mode = base_cli_common::agent_mode::AgentMode::detect_from(
        &base_cli_common::agent_mode::EnvProbe::real(),
    );
    if base_cli_common::help_schema::wants_json_help(&mode) {
        print_help_json(&env);
        return;
    }
    print_help_text(&env);
}

/// The DESCRIPTION of the six estate verbs' man pages.
const ESTATE_MAN: &str = "Estate verb: run the sdlc family's card of this name\n\
     (specs/run/wf/base/<verb>.yaml) through the workflow engine\n\
     (aoex wfen workflow run \\-\\-file <card>) with FAMILY=<family>;\n\
     the card calls the family's deploy driver, scripts/aoex.sh\n\
     <family> <verb> <category> <component...>. \\-\\-category names the\n\
     category (default host), \\-\\-component a component of it (repeated);\n\
     the driver's own options come last and are handed on. The run is\n\
     recorded like every engine run. The family must be one of the fleet\n\
     registry (REPOS.toml); `ao` is refused \\(em the platform family is\n\
     installed from its checkout: `scripts/aoex.sh <verb> ao`.\n\
     Several families (\\-\\-family repeated) or \\-\\-all true\n\
     run one card each, in dependency order (family\\-deps.yaml;\n\
     reversed for uninstall), stopping at the first failure unless\n\
     \\-\\-keep\\-going true; each family still brings its own closure.\n\
     A category, a component and a second family always have their\n\
     parameter, a switch always has its value.";

/// … and what install and uninstall add: the equal forms for one family.
const ESTATE_MAN_BOTH_ORDERS: &str = "One family: `aoex <family> <verb>`; `aoex <verb> <family>` and\n\
     `aoex <verb> \\-\\-family <family>` are the same call, with the same options.\n\
     Several families: \\-\\-family repeated. Every family: \\-\\-all true. The\n\
     families sdlc and prvd are named by \\-\\-family only, because they\n\
     have commands of these names themselves.";

/// `aoex gen-man --package aoex --out <dir>`: the dispatcher's OWN
/// man page, from the same surface `--help` prints — the source stays
/// the single definition, hand-rolled because aoex carries no clap.
fn gen_own_man(args: &[&str]) -> u8 {
    let mut out: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out = Some(args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
    }
    let Some(out) = out else {
        eprintln!("aoex gen-man: --out <dir> is required");
        return EXIT_USAGE;
    };
    let page = format!(
        ".TH AOEX 1 \"\" \"aoex {}\" \"AO Platform\"\n\
         .SH NAME\n\
         aoex \\- the AO Platform dispatcher\n\
         .SH SYNOPSIS\n\
         .nf\n\
         aoex [\\-e|\\-\\-elapsed] [\\-\\-ask] [\\-\\-query <expression>] <family> [args...]\n\
         aoex list plugins\n\
         aoex plugin path <name>\n\
         aoex completion bash|zsh|fish|powershell\n\
         aoex gen\\-specs\\-cli \\-\\-package <family>\n\
         aoex gen\\-man \\-\\-package <family> [\\-\\-out <dir>]\n\
         aoex keygen \\-\\-package <family> [args]\n\
         aoex <family> prvd [args...]\n\
         aoex <family> install|uninstall [\\-\\-category <category>]\n\
         aoex install|uninstall <family> [\\-\\-category <category>]\n\
         aoex install|uninstall|update|verify|rebuild|build \\-\\-family <family>... | \\-\\-all true [\\-\\-category <category>]\n\
         aoex mcp serve [\\-\\-transport stdio|http] [\\-\\-listen ADDR] [\\-\\-tls\\-cert FILE] [\\-\\-tls\\-key FILE]\n\
         aoex mcp list tools [\\-\\-output text|json]\n\
         aoex \\-\\-version\n\
         .fi\n\
         .SH DESCRIPTION\n\
         Resolves `aoex <family> ...` to the family executor binary\n\
         aoex\\-<family> and executes it with the remaining arguments\n\
         (kubectl plugin model). The general commands \\(em\n\
         gen\\-specs\\-cli, gen\\-man, keygen \\(em are implemented by the\n\
         dispatcher for every family by delegation to the family's\n\
         hidden verb of the same name; `\\-\\-package aoex` names the\n\
         dispatcher itself. `aoex <family> prvd ...` is the same\n\
         command as `aoex prvd <family> ...` \\(em the family's\n\
         providers \\(em and a family named like a prvd verb is refused.\n\
         The ESTATE verbs install, uninstall, update, verify, rebuild and\n\
         build run the sdlc family's card of that name through the workflow\n\
         engine with FAMILY=<family>; `aoex <family> install`, `aoex install\n\
         <family>` and `aoex install \\-\\-family <family>` are one call\n\
         (uninstall the same); `aoex install \\-\\-family ao` is refused \\(em the platform\n\
         family is installed from its checkout: `scripts/aoex.sh install ao`.\n\
         .SH ASK\n\
         \\-\\-ask (before the family) asks at the terminal for each must\n\
         parameter the command line leaves out \\(em an enumeration shows\n\
         its choices, a secret is read without echo, ? shows the help and\n\
         the optional parameters with their defaults \\(em then shows the\n\
         whole command line and runs it. Without \\-\\-ask a missing must\n\
         is the command's own error (exit 2): a script never waits. With\n\
         \\-\\-ask and no terminal on stdin and stderr the dispatcher names\n\
         the missing musts and exits 2; nothing is run.\n\
         .SH QUERY\n\
         \\-\\-query <expression> (before the family) asks the family for\n\
         JSON (AO_OUTPUT=json), reads its output (one JSON document, or JSON\n\
         lines as a list) and prints what the expression selects, as JSON on\n\
         one line \\(em a JMESPath subset: a.b, [0], [\\-1], [*], [], *,\n\
         [?cond] with == != < <= > >= && || !, [a, b], {{x: a}}, | and the\n\
         functions length, keys, values, sort, join, contains, starts_with,\n\
         max, min, sum, to_string. An expression that does not parse is exit\n\
         2 and nothing runs; a failed command's output is printed unchanged.\n\
         .SH PLUGIN SEARCH ORDER\n\
         .nf\n\
         1. ${}\n\
         2. the install dir (AO_HOME/bin; /usr/local/bin by default)\n\
         3. $PATH\n\
         .fi\n\
         .SH SEE ALSO\n\
         aoex\\-<family>(1) for every installed family.\n",
        env!("CARGO_PKG_VERSION"),
        aoex::AO_PLUGIN_DIR_ENV,
    );
    // One page per GENERAL verb the CLI spec declares (spec↔man parity:
    // the gate's check-spec-man compares the two surfaces). Hand-rolled
    // roff like the main page — the dispatcher stays dependency-free.
    let verbs: &[(&str, &str, &str)] = &[
        (
            "list",
            "aoex list plugins",
            "Introspect the plugin resolution: `list plugins` enumerates\n\
             every discoverable family executor (aoex\\-<family>) with\n\
             its path (`plugin list` is the other order).",
        ),
        (
            "plugin",
            "aoex plugin path <name>\n\
             aoex plugin verify [\\-\\-family <family>]... [\\-\\-strict true]\n\
             aoex plugin record [\\-\\-family <family>]... [\\-\\-dry\\-run true]",
            "Introspect the plugin resolution: `path` prints where one\n\
             family resolves to. Plugin integrity: `record` writes the SHA\\-256\n\
             digest of every resolvable family binary (or the ones named, merged\n\
             with the others) to $AO_HOME/config/aoex/plugins.sha256 (sha256sum\n\
             format); `verify` compares: ok, changed (exit 1), unrecorded (exit 1\n\
             with \\-\\-strict true), missing, and counts them in a line on stderr;\n\
             when no binary was compared with a digest it says NOTHING IS\n\
             VERIFIED and exits 1. The setting aoex.plugins.verify\n\
             (AO_AOEX_PLUGINS_VERIFY): command (default, only these commands\n\
             check) or dispatch (every dispatch refuses a changed binary, exit 126).",
        ),
        (
            "gen-specs-cli",
            "aoex gen\\-specs\\-cli \\-\\-package <family> [\\-\\-out <file>]",
            "General command: write the named family's CLI surface spec\n\
             (specs/run/cli/cli.yaml) by delegating to the family\n\
             binary's hidden introspection verb. `\\-\\-package aoex`\n\
             names the dispatcher itself.",
        ),
        (
            "gen-man",
            "aoex gen\\-man \\-\\-package <family> [\\-\\-out <dir>]",
            "General command: write the named family's roff man pages by\n\
             delegating to the family binary's hidden introspection\n\
             verb. `\\-\\-package aoex` (or omitting \\-\\-package)\n\
             writes the dispatcher's own pages.",
        ),
        (
            "keygen",
            "aoex keygen \\-\\-package <family> [args]",
            "General command: generate a signing keypair using the named\n\
             package's own keygen implementation, by delegation.",
        ),
        (
            "install",
            "aoex <family> install [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-dry\\-run true]\n\
             aoex install <family> [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-dry\\-run true]\n\
             aoex install \\-\\-family <family>... | \\-\\-all true [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-keep\\-going true] [\\-\\-dry\\-run true]",
            ESTATE_MAN,
        ),
        (
            "uninstall",
            "aoex <family> uninstall [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-dry\\-run true] [\\-\\-purge true]\n\
             aoex uninstall <family> [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-dry\\-run true] [\\-\\-purge true]\n\
             aoex uninstall \\-\\-family <family>... | \\-\\-all true [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-keep\\-going true] [\\-\\-dry\\-run true] [\\-\\-purge true]",
            ESTATE_MAN,
        ),
        (
            "update",
            "aoex update \\-\\-family <family>... | \\-\\-all true [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-keep\\-going true] [\\-\\-dry\\-run true]",
            ESTATE_MAN,
        ),
        (
            "verify",
            "aoex verify \\-\\-family <family>... | \\-\\-all true [\\-\\-category <category>] [\\-\\-component <component>]... [\\-\\-keep\\-going true] [\\-\\-dry\\-run true]",
            ESTATE_MAN,
        ),
        (
            "rebuild",
            "aoex rebuild \\-\\-family <family>... | \\-\\-all true [\\-\\-category host] [\\-\\-keep\\-going true] [\\-\\-dry\\-run true]",
            ESTATE_MAN,
        ),
        (
            "build",
            "aoex build \\-\\-family <family>... | \\-\\-all true [\\-\\-category host] [\\-\\-keep\\-going true] [\\-\\-dry\\-run true]",
            ESTATE_MAN,
        ),
        (
            "families",
            "aoex families search <word>... [\\-\\-class suite|product|substrate|utility] [\\-\\-output text|json]",
            "Search the catalogue: the installable families of the fleet\n\
             registry (REPOS.toml) whose name, short name, description, suite,\n\
             class, edition or kind holds every word (case ignored), each with\n\
             its class, edition, suite, whether it is installed here and its\n\
             description. The other `aoex families` words are the install\n\
             module's (sdlc).",
        ),
        (
            "alias",
            "aoex alias list\n\
             aoex alias set <name> \\-\\-command \"<family> <command> ...\" [\\-\\-dry\\-run true]\n\
             aoex alias delete <name> [\\-\\-dry\\-run true]",
            "The account's aliases, kept in its preferences (cfgs, key\n\
             aoex.aliases): `aoex <name> [more words]` runs `aoex <command>\n\
             [more words]`. An alias never shadows: set refuses aoex's own\n\
             commands, a resolvable or well\\-known family and the\n\
             registry's families; at dispatch a resolvable family wins; an\n\
             alias expands once.",
        ),
        (
            "context",
            "aoex context list\n\
             aoex context show [<name>]\n\
             aoex context use <name>|none [\\-\\-dry\\-run true]\n\
             aoex context add <name> \\-\\-home <dir> [\\-\\-data <dir>] [\\-\\-session\\-file <file>] [\\-\\-fleet\\-root <dir>] [\\-\\-dry\\-run true]\n\
             aoex context remove <name> [\\-\\-dry\\-run true]",
            "Named contexts: an estate (AO_HOME), its data (AO_DATA), a\n\
             session file (AO_SESSION_FILE) and a fleet root under one name,\n\
             a file <name>.env (0600) in AO_CONTEXTS_DIR, else ~/.ao/contexts.\n\
             The current one (the file current there, or AO_CONTEXT for one\n\
             call) sets its keys at every call where the environment carries\n\
             none \\(em before the estate's config/ao.env is read.",
        ),
        (
            "completion",
            "aoex completion bash|zsh|fish|powershell",
            "Write the shell's tab completion script to stdout: bash\n\
             (`source <(aoex completion bash)`), zsh, fish, PowerShell. The\n\
             script asks the dispatcher for the candidates: aoex's own\n\
             commands, every family it resolves, and a family's commands,\n\
             flags and a flag's choices from the family's own command line\n\
             (its gen\\-specs\\-cli), cached per binary version under\n\
             $AO_HOME/cache/completion. Completion never runs a family\n\
             command.",
        ),
        (
            "translate",
            "aoex translate [--kind messages|gui|docs|all] [--family F] [--page STEM]\n\
             \x20              [--lang CODE,...|--set NAME] [--engine claude|deepl]\n\
             \x20              [--estimate true|--dry-run true|--yes true] [--budget-chars N] [--out-dir auto|checkout|overlay|DIR]\n\
             \x20              [--rules true [--rule NAME]] [--status true] [--review true]\n\
             \x20              [--review-limit N] [--review-threshold X] [--review-scope machine|all]\n\
             aoex translate --export po|xliff --lang CODE [--out FILE] | --import FILE [--lang CODE] [--import-state suggested|reviewed]\n\
             aoex translate --import-tmx FILE [--lang CODE,...] | --import-glossary FILE --lang CODE [--dry-run true]\n\
             aoex translate --patent <family|general> --office de|ep|us [--estimate true|--dry-run true|--yes true]",
            "The platform family's TRANSLATE command: all translation work of the\n\
             fleet, on demand \\(em the runtime messages, the GUI texts and the\n\
             documents into any language (a code, or a set of\n\
             language-sets.yaml), by claude or deepl. \\-\\-estimate prints the\n\
             cost per kind, language and engine and sends nothing; without\n\
             \\-\\-yes a run stops after the estimate. A real run goes through\n\
             the workflow engine (the ao card `translate`) and appends its cost\n\
             to $AO_DATA/lang/costs.jsonl. \\-\\-rules applies the translation\n\
             rules of the message catalogue window; \\-\\-status shows per kind\n\
             and language what is missing, machine-translated, reviewed and\n\
             approved; \\-\\-review scores the entries with a second model and\n\
             proposes better texts as suggestions. \\-\\-export writes one language's catalogue as PO or\n\
             XLIFF 2.0 for a translation vendor; \\-\\-import reads a vendor's file\n\
             into the improvement layer. \\-\\-import\\-tmx and \\-\\-import\\-glossary take\n\
             a translation memory (TMX) and a terminology (TBX, CSV) from outside. Patents only with \\-\\-patent, never in all.",
        ),
        (
            "mcp",
            "aoex mcp serve [\\-\\-transport stdio|http] [\\-\\-listen ADDR] [\\-\\-tls\\-cert FILE] [\\-\\-tls\\-key FILE]\n\
             \x20              [\\-\\-allowed\\-host HOST]... [\\-\\-family FAMILY]...\n\
             aoex mcp list tools [\\-\\-family FAMILY]... [\\-\\-output text|json]",
            "THE MCP SERVER of AO, one for every family (run by aoex\\-mcp,\n\
             installed beside aoex). Its tools are the installed families'\n\
             commands (their cli.yaml), named <family>_<command words>, shown\n\
             and callable as far as the caller's rights reach (the rights\n\
             table: the permission the router asks for the command). Read\n\
             commands are offered; change commands only with the setting\n\
             aoex.mcp.changes = allow, and then always as a DRY RUN first \\(em\n\
             its answer carries a confirm token, and the same call with it\n\
             runs the change (once, within 600 s). A family's\n\
             specs/run/mcp/tools.yaml describes its first tools for an\n\
             assistant and names its resources (ao://<family>/<name>).\n\
             \\-\\-transport stdio (default) serves the account that starts it;\n\
             \\-\\-transport http serves streamable HTTP at https://ADDR/mcp \\(em\n\
             TLS only (AO's TLS provider; \\-\\-tls\\-cert/\\-\\-tls\\-key or the\n\
             settings aoex.mcp.tls\\-cert/tls\\-key), every request with\n\
             Authorization: Bearer <session> of `aoex usrm login` (401\n\
             without one, 403 refused); an estate without accounts does not\n\
             start it. A tool runs as its command through aoex, with the\n\
             caller's session; the family's own access check runs too.\n\
             `list tools` prints the tools the caller would see.",
        ),
    ];
    let mut count = 0usize;
    if let Err(e) = std::fs::create_dir_all(out)
        .and_then(|_| std::fs::write(std::path::Path::new(out).join("aoex.1"), page))
    {
        eprintln!("aoex gen-man: write {out}/aoex.1: {e}");
        return 1;
    }
    count += 1;
    for &(verb, synopsis, desc) in verbs {
        let title = format!("AOEX-{}", verb.to_uppercase());
        let kind = if ESTATE_VERBS.contains(&verb) {
            "aoex estate verb"
        } else if verb == AO_TRANSLATE {
            "the ao family's command"
        } else if verb == MCP_WORD {
            "aoex's MCP server"
        } else {
            "aoex general command"
        };
        let desc = if FAMILY_FORM_VERBS.contains(&verb) { format!("{ESTATE_MAN_BOTH_ORDERS}\n{desc}") } else { desc.to_string() };
        let page = format!(
            ".TH {title} 1 \"\" \"aoex {}\" \"AO Platform\"\n\
             .SH NAME\n\
             aoex\\-{verb} \\- {verb} ({kind})\n\
             .SH SYNOPSIS\n.nf\n{synopsis}\n.fi\n\
             .SH DESCRIPTION\n{desc}\n\
             .SH SEE ALSO\naoex(1).\n",
            env!("CARGO_PKG_VERSION"),
        );
        let file = format!("aoex-{verb}.1");
        if let Err(e) = std::fs::write(std::path::Path::new(out).join(&file), page) {
            eprintln!("aoex gen-man: write {out}/{file}: {e}");
            return 1;
        }
        count += 1;
    }
    println!("wrote {count} man page(s) to {out}");
    0
}

/// Human-readable `aoex --help` output — the original shape, kept
/// intact for TTY / `--human` / piped-but-not-agent-signalled cases.
fn print_help_text(env: &Env) {
    println!("aoex {} — AO Platform dispatcher", env!("AO_RELEASE"));
    println!();
    println!("USAGE:");
    println!("    aoex [-e|--elapsed] [--ask] [--query <expression>] <plugin> [plugin-args...]");
    println!("    aoex list plugins");
    println!("    aoex plugin path <n>");
    println!("    aoex plugin verify|record [--family <f>]…   (the SHA-256 digests of the family binaries)");
    println!("    aoex gen-specs-cli --package <family>   (general: the family's spec)");
    println!("    aoex gen-man --package <family>         (general: the family's man pages)");
    println!("    aoex keygen --package <family> [args]   (general: a signing keypair)");
    println!("    aoex <family> <general-cmd> [args]      (family-scoped spelling of the same)");
    println!("    aoex <family> prvd [args]               (= aoex prvd <family> [args]: the family's providers)");
    println!("    aoex <family> install [--category <category>]   (estate: the sdlc card `install`; default category host; the same call:");
    println!("                                            aoex install <family>, aoex install --family <family>)");
    println!("    aoex install --family <family> --family <family>… | --all true   (several families, in dependency order)");
    println!("    aoex <family> uninstall [--category <category>] (estate: the sdlc card `uninstall`; the same forms)");
    println!("    aoex update --family <family> [--category <category>]    (estate: the sdlc card `update`)");
    println!("    aoex verify --family <family> [--category <category>]    (estate: the sdlc card `verify`)");
    println!("    aoex rebuild|build --family <family>    (estate: the sdlc cards `rebuild` and `build`)");
    println!("                                            (not ao itself: `scripts/aoex.sh install ao` in its checkout)");
    println!("    aoex families available [--class C] [--purpose W]   (what can be installed, by class and purpose; installed; closure <f>)");
    println!("    aoex families search <word>… [--class C] [--output json]   (the installable families holding every word; installed or not)");
    println!("    aoex licence show|verify [<file>]|install <file>|uninstall|keys   (the edition's licence)");
    println!("    aoex translate [options]                (ao: ALL translation work — --kind messages|gui|docs|all, --lang/--set,");
    println!("                                            --estimate true|--dry-run true|--yes true, --rules true, --status true; a --yes true run is recorded)");
    println!("    aoex mcp serve [--transport stdio|http] …   (the MCP server: the families' commands as tools, by your rights;");
    println!("                                            reads by default, changes only with aoex.mcp.changes = allow, dry run first)");
    println!("    aoex mcp list tools [--output json]     (the tools you would see)");
    println!("    aoex completion bash|zsh|fish|powershell   (the shell's tab completion script, families' commands included)");
    println!("    aoex alias list | set <n> --command \"<family> <command> …\" | delete <n>   (the account's aliases; never a family's name)");
    println!("    aoex context list | show [<n>] | use <n>|none | add <n> --home <dir> [--data <dir>] [--session-file <f>] | delete <n>");
    println!("                                            (named contexts: estate, data and session under one name; --dry-run true)");
    println!("    aoex --version");
    println!();
    println!("ASK: `aoex --ask <family> <command> …` asks at the terminal for each must the line leaves out (an");
    println!("    enumeration shows its choices, a secret is not echoed, ? shows the help and the optional parameters),");
    println!("    shows the whole line and runs it. Without --ask a missing must is the command's error (exit 2) and");
    println!("    nothing waits; --ask without a terminal (stdin and stderr) is an error naming the missing musts.");
    println!();
    println!("ON DEMAND: `aoex <family> …` for a family not installed installs it and its closure first, when the");
    println!("    edition and licence allow it and ao.install.on-demand says so (ask | auto | never; ask without a");
    println!("    terminal = never) — the command line is unchanged; the install is a recorded run.");
    println!();
    println!("PLUGINS:");
    println!();
    println!("  SHIPPED (usable today):");
    print_plugin_group(env, aoex::PluginMaturity::Shipped);
    println!();
    println!("  PLANNED (on the roadmap; backing crates exist):");
    print_plugin_group(env, aoex::PluginMaturity::Planned);
    println!();
    println!("  RESERVED (short code reserved; no product design yet):");
    print_plugin_group(env, aoex::PluginMaturity::Reserved);

    println!();
    println!("SEARCH ORDER:");
    println!(
        "    1. ${} = {}",
        aoex::AO_PLUGIN_DIR_ENV,
        env.plugin_dir
            .as_ref()
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_else(|| "(unset)".to_string()),
    );
    println!("    2. {}", env.effective_install_dir().display());
    println!("    3. $PATH");
}

/// Agent-mode `aoex --help` — a JSON schema that aggregates the
/// dispatcher's own capabilities with a list of installed plugins.
/// Plugins' own `--help-json` output is NOT recursively fetched
/// here (that would launch a subprocess per plugin per help call,
/// which is unnecessarily expensive); agents can follow up with
/// `aoex <plugin> --help --output json` to get each plugin's schema.
fn print_help_json(env: &Env) {
    let plugins: Vec<serde_json::Value> = list_plugins(env)
        .into_iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name,
                "path": p.path.display().to_string(),
                "source": match p.source {
                    Source::Env => "env",
                    Source::Install => "install",
                    Source::SelfDir => "self",
                    Source::Path => "path",
                },
            })
        })
        .collect();

    let well_known: Vec<serde_json::Value> = WELL_KNOWN_PLUGINS
        .iter()
        .map(|p| {
            let resolved = resolve(env, p.short);
            serde_json::json!({
                "short": p.short,
                "long": p.long,
                "maturity": p.maturity.as_str(),
                "installed": resolved.is_some(),
                "path": resolved.as_ref().map(|r| r.path.display().to_string()),
            })
        })
        .collect();

    let schema = serde_json::json!({
        "name": "aoex",
        "version": env!("AO_RELEASE"),
        "description": "AO Platform — kubectl-style plugin dispatcher",
        "commands": {
            "": {
                "path": [],
                "description": "Dispatch to `aoex-<plugin>` binaries on PATH or the install dir.",
                "flags": [
                    {
                        "name": "elapsed",
                        "long": "elapsed",
                        "short": "e",
                        "type": "bool",
                        "takes_value": false,
                        "required": false,
                        "help": "Print wall-clock elapsed time at the end."
                    },
                    {
                        "name": "query",
                        "long": "query",
                        "type": "string",
                        "takes_value": true,
                        "required": false,
                        "help": "A JMESPath-subset expression applied to the family command's JSON output (paths, [n], [*], [], *, [?cond], multi-select, |, functions); the result is printed as JSON."
                    },
                    {
                        "name": "ask",
                        "long": "ask",
                        "type": "bool",
                        "takes_value": false,
                        "required": false,
                        "help": "Ask at the terminal for each must the family command's line leaves out, then run it; without a terminal, an error naming them (exit 2)."
                    }
                ],
                "subcommands": ["list", "plugin", "completion", "context", "alias", "install", "uninstall", "update", "verify", "rebuild", "build"]
            },
            "install": estate_json("install"),
            "uninstall": estate_json("uninstall"),
            "update": estate_json("update"),
            "verify": estate_json("verify"),
            "rebuild": estate_json("rebuild"),
            "build": estate_json("build"),
            "list": {
                "path": ["list"],
                "description": "List: plugins.",
                "flags": [],
                "subcommands": ["plugins"]
            },
            "list.plugins": {
                "path": ["list", "plugins"],
                "description": "List every discovered aoex-* plugin on PATH and in the install dir.",
                "flags": [],
                "subcommands": []
            },
            "alias": {
                "path": ["alias"],
                "description": "The account's aliases (its preferences, key aoex.aliases): list, set <name> --command \"<family> <command> …\", delete <name> (--dry-run true for a change). An alias never shadows aoex's commands or a family; it expands once, the words after it appended.",
                "flags": ["--command", "--dry-run"],
                "subcommands": ["list", "set", "delete"]
            },
            "context": {
                "path": ["context"],
                "description": "Named contexts: an estate (AO_HOME), its data (AO_DATA) and a session file under one name; list, show, use <name>|none, add <name> --home …, delete <name> (--dry-run true for a change). A value in the environment wins.",
                "flags": ["--home", "--data", "--session-file", "--fleet-root", "--dry-run"],
                "subcommands": ["list", "show", "use", "add", "remove"]
            },
            "completion": {
                "path": ["completion"],
                "description": "Write the tab completion script of a shell (bash, zsh, fish, powershell); families' commands, flags and choices come from their own command line.",
                "flags": [],
                "positionals": [{"name": "shell", "required": true, "possible_values": complete::SHELLS}],
                "subcommands": []
            },
            "plugin": {
                "path": ["plugin"],
                "description": "Introspect installed plugins.",
                "flags": [],
                "subcommands": ["path", "verify", "record"]
            },
            "plugin.verify": {
                "path": ["plugin", "verify"],
                "description": "Check every family binary against its recorded SHA-256 digest (ok, changed, unrecorded, missing); exit 1 when one is changed, and when no binary was compared with a digest (nothing recorded: nothing is verified).",
                "flags": ["--family", "--strict"],
                "subcommands": []
            },
            "plugin.record": {
                "path": ["plugin", "record"],
                "description": "Record the SHA-256 digests of the family binaries in $AO_HOME/config/aoex/plugins.sha256.",
                "flags": ["--family", "--dry-run"],
                "subcommands": []
            },
            "plugin.path": {
                "path": ["plugin", "path"],
                "description": "Print the filesystem path where a named plugin resolves.",
                "flags": [],
                "subcommands": []
            }
        },
        "well_known_plugins": well_known,
        "installed_plugins": plugins,
        "search_order": [
            {
                "step": 1,
                "source": "env",
                "env_var": aoex::AO_PLUGIN_DIR_ENV,
                "value": env.plugin_dir.as_ref().map(|v| v.to_string_lossy().into_owned()),
            },
            {
                "step": 2,
                "source": "install",
                "path": env.effective_install_dir().display().to_string(),
            },
            {
                "step": 3,
                "source": "path",
            }
        ]
    });
    let s = serde_json::to_string_pretty(&schema).unwrap_or_else(|_| "{}".into());
    println!("{s}");
}

/// One estate verb in the agent-mode help.
fn estate_json(verb: &str) -> serde_json::Value {
    let forms = if FAMILY_FORM_VERBS.contains(&verb) {
        format!(" One family: `aoex <family> {verb}` = `aoex {verb} <family>` = `aoex {verb} --family <family>`.")
    } else {
        String::new()
    };
    serde_json::json!({
        "path": [verb],
        "description": format!(
            "Run the sdlc family's `{verb}` card through the workflow engine for the family named \
             (--family, repeated for more, or --all true; --category, default host).{forms} `ao` is refused: {}",
            ao_refusal(verb)
        ),
        "flags": ["--family", "--category", "--component", "--all", "--keep-going", "--dry-run"],
        "subcommands": []
    })
}

fn source_tag(s: &Source) -> &'static str {
    match s {
        Source::Env => "env",
        Source::Install => "install",
        Source::SelfDir => "self",
        Source::Path => "path",
    }
}

/// Print the subset of well-known plugins matching a given maturity
/// tier in the human `aoex --help` output. Each line reports
/// install status ([path] / [install] / [env] if present,
/// [not installed] otherwise).
fn print_plugin_group(env: &Env, maturity: aoex::PluginMaturity) {
    for p in WELL_KNOWN_PLUGINS.iter().filter(|p| p.maturity == maturity) {
        let status = match resolve(env, p.short) {
            Some(r) => format!("[{}]", source_tag(&r.source)),
            None => "[not installed]".to_string(),
        };
        println!("    {:<5} {:<22} {}", p.short, p.long, status);
    }
}

// ── SUITES ────────────────────────────────────────────────────────────────
//
// A SUITE IS A COLLECTION OF PRODUCTS (user 2026-11-12: "a suite is a
// collection of products. the commands of a suite is the merge of all
// commands of all contained products"; 2026-11-11: "suites are the envelope
// over products, other suites"). `aoex <suite> <verb> …` runs the member
// that owns the verb; `aoex <suite> <member> …` names the member; a suite
// in the suite is followed down. A verb two members own is refused, naming
// them. A suite that still has a command of its own (an old install, a
// suite that holds code) keeps its own verbs. Membership is the registry's
// (`suite = "<suite>"` on the member, `offering = "suite"` on the suite);
// a member's verbs are its command spec's (`specs/run/cli/cli.yaml`).

/// The fleet registry: `$AO_HOME/ao/REPOS.toml`, else an `ao/` beside a
/// directory above this binary, else the ao checkout of `$AO_FLEET_ROOT`
/// (`op/ao/REPOS.toml`). Each base says whether it is a fleet of checkouts.
fn registry_bases() -> Vec<(std::path::PathBuf, bool)> {
    use std::path::PathBuf;
    // (base, fleet?): an installed tree holds `<base>/<family>`, a fleet the
    // checkouts of its layout
    let mut bases: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(h) = fndn_prim::place::home_given(&|k| std::env::var(k).ok()) {
        bases.push((h, false));
    }
    if let Ok(exe) = std::env::current_exe() {
        bases.extend(exe.ancestors().skip(1).map(|a| (a.to_path_buf(), false)));
    }
    if let Some(f) = std::env::var_os("AO_FLEET_ROOT").filter(|f| !f.is_empty()) {
        bases.push((fleet_root(std::path::Path::new(&f)), true));
    }
    bases
}

/// A family's directory under a base: an installed tree names it after the
/// family (`<base>/<family>`); a fleet of checkouts — `fleet`, or a base
/// that is a fleet root (a directory above a checkout's binary) — holds it
/// where its layout says (`checkout_dir`).
fn family_dir(base: &std::path::Path, fleet: bool, fam: &str) -> std::path::PathBuf {
    if fleet || base.join("op/ao").join(REGISTRY_FILE).is_file() {
        checkout_dir(base, fam)
    } else {
        base.join(fam)
    }
}

/// The fleet root a directory stands for: a side directory of the layout
/// (op/, cl/, internal/ with an op/ beside it) or a checkout inside one stands for
/// the directory above it; any other directory (a flat fleet) is the root
/// itself, returned as given.
fn fleet_root(dir: &std::path::Path) -> std::path::PathBuf {
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let side = |d: &std::path::Path| {
        d.file_name().and_then(|n| n.to_str()).is_some_and(|n| matches!(n, "op" | "cl" | "internal" | "in"))
            && d.parent().is_some_and(|r| r.join("op").is_dir())
    };
    if side(&real) {
        return real.parent().map(std::path::Path::to_path_buf).unwrap_or(real);
    }
    match real.parent() {
        Some(p) if side(p) => p.parent().map(std::path::Path::to_path_buf).unwrap_or(real),
        _ => dir.to_path_buf(),
    }
}

/// THE CHECKOUT of a family (`<x>` or an older `ao-<x>`) in a fleet:
/// REPOS.toml's `dir` (`op/<x>`, `cl/<x>`, `internal/<x>`), else the first of
/// op/<x>, cl/<x>, internal/<x>, <x> that exists (a flat fleet); nothing there →
/// op/<x> on a layout fleet, else <x>.
fn checkout_dir(fleet: &std::path::Path, fam: &str) -> std::path::PathBuf {
    let bare = fam.strip_prefix("ao-").unwrap_or(fam);
    if let Some(d) = repos_toml_dir(fleet, bare).map(|d| fleet.join(d)).filter(|d| d.is_dir()) {
        return d;
    }
    let found = ["op", "cl", "internal", "in"].iter().map(|s| fleet.join(s).join(bare)).chain([fleet.join(bare), fleet.join(fam)]).find(|d| d.is_dir());
    found.unwrap_or_else(|| if fleet.join("op").is_dir() { fleet.join("op").join(bare) } else { fleet.join(bare) })
}

/// `dir` of the registry's record of `fam` — REPOS.toml at <fleet>/op/ao,
/// else <fleet>/ao (a flat fleet).
fn repos_toml_dir(fleet: &std::path::Path, fam: &str) -> Option<String> {
    fndn_prim::fleet::Registry::of_fleet(fleet)?.dir_of(fam).map(str::to_string)
}

/// Every checkout of a fleet with its family: the directories under op/,
/// cl/, internal/ and the root itself, symlinks skipped (a compatibility link is
/// no second checkout), the first per family (a split family's open one).
#[cfg(test)]
fn fleet_checkouts(fleet: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, std::path::PathBuf)> = Vec::new();
    for d in ["op", "cl", "internal", "in", ""].iter().map(|s| fleet.join(s)) {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut es: Vec<_> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let name = e.file_name().to_string_lossy().to_string();
            let fam = name.strip_prefix("ao-").unwrap_or(&name).to_string();
            if !matches!(fam.as_str(), "op" | "cl" | "internal" | "in") && !out.iter().any(|(f, _)| *f == fam) {
                out.push((fam, e.path()));
            }
        }
    }
    out
}

/// The suites of the registry and their direct members, in registry order.
fn parse_suites(text: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    fndn_prim::fleet::Registry::parse(text).map(|r| r.suites()).unwrap_or_default()
}

/// The top-level verbs of a command spec (`commands:`' keys).
fn spec_verbs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.is_empty() && !line.starts_with('#') {
            inside = line.trim_end() == "commands:";
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(rest) = line.strip_prefix("  ") {
            if rest.starts_with(|c: char| c.is_ascii_lowercase()) {
                if let Some(k) = rest.strip_suffix(':').or_else(|| rest.split_once(':').map(|(k, _)| k)) {
                    if !k.contains(' ') {
                        out.push(k.to_string());
                    }
                }
            }
        }
    }
    out
}

/// A spec's two-word command paths (`list images`, `container start`): the
/// second level of its `commands:` tree, read line by line like
/// [`spec_verbs`] (the dispatcher links no yaml reader).
fn spec_pairs(text: &str) -> Vec<(String, String)> {
    let key = |rest: &str| -> Option<String> {
        if !rest.starts_with(|c: char| c.is_ascii_lowercase()) {
            return None;
        }
        let k = rest.strip_suffix(':').or_else(|| rest.split_once(':').map(|(k, _)| k))?;
        (!k.contains(' ')).then(|| k.to_string())
    };
    let mut out = Vec::new();
    let (mut inside, mut verb, mut subs): (bool, Option<String>, bool) = (false, None, false);
    for line in text.lines() {
        if !line.starts_with(' ') && !line.is_empty() && !line.starts_with('#') {
            inside = line.trim_end() == "commands:";
            verb = None;
            continue;
        }
        if !inside {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let rest = line.trim_start();
        match indent {
            2 => {
                verb = key(rest);
                subs = false;
            }
            4 => subs = rest.trim_end() == "commands:",
            6 if subs => {
                if let (Some(v), Some(k)) = (&verb, key(rest)) {
                    out.push((v.clone(), k));
                }
            }
            _ => {}
        }
    }
    out
}

/// A command word (a flag, a path, a value is none).
fn command_word(w: &str) -> bool {
    !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The word in its other number (`vm` ⇄ `vms`, `image` ⇄ `images`).
fn number_variants(w: &str) -> Vec<String> {
    let mut out = vec![format!("{w}s"), format!("{w}es")];
    out.extend(w.strip_suffix("es").filter(|s| !s.is_empty()).map(str::to_string));
    out.extend(w.strip_suffix('s').filter(|s| !s.is_empty()).map(str::to_string));
    out.retain(|v| v != w);
    out
}

/// TWO SYNTAX ORDERS IN A SUITE (ao-clap command_spec::syntax_order): `aoex
/// <suite> <w> <n> …` goes to the member whose command `w n` is — or, typed
/// in the other order, `n w` (the object maybe in its other number); the
/// member normalizes the call. `None`: the two words name no member's
/// command; the first word alone decides ([`suite_route`]).
fn suite_pair_route(suite: &str, w: &str, n: &str, pairs: &[(String, Vec<(String, String)>)]) -> Option<SuiteRoute> {
    if !command_word(w) || !command_word(n) {
        return None;
    }
    let has = |m: &[(String, String)], a: &str, b: &str| m.iter().any(|(x, y)| x == a && y == b);
    let pick = |found: Vec<&str>| -> Option<SuiteRoute> {
        match found.as_slice() {
            [] => None,
            [one] => Some(SuiteRoute::Member { member: (*one).to_string(), keep_word: true }),
            many => Some(SuiteRoute::Refuse(format!(
                "aoex {suite} {w} {n}: a command of {} — name the product: {}",
                many.join(" and "),
                many.iter().map(|m| format!("`aoex {suite} {m} {w} {n} …`")).collect::<Vec<_>>().join(" or ")
            ))),
        }
    };
    let exact: Vec<&str> = pairs.iter().filter(|(_, p)| has(p, w, n)).map(|(m, _)| m.as_str()).collect();
    if !exact.is_empty() {
        return pick(exact);
    }
    let swapped: Vec<&str> = pairs.iter().filter(|(_, p)| has(p, n, w)).map(|(m, _)| m.as_str()).collect();
    if !swapped.is_empty() {
        return pick(swapped);
    }
    let other: Vec<&str> = pairs
        .iter()
        .filter(|(_, p)| number_variants(w).iter().any(|v| has(p, n, v)) || number_variants(n).iter().any(|v| has(p, v, w)))
        .map(|(m, _)| m.as_str())
        .collect();
    pick(other)
}

/// THE SUITE'S PRODUCTS (user 2026-11-21: "all suites must have a gui where
/// you can see its products"): `list products` (in either order, singular or
/// plural) is the router's word of every suite — never a member's `list` —
/// and is answered by the GUI daemon's one derivation, the rows the suite's
/// Products view shows: `aoex guip list products --suite <suite> …`.
/// `None`: not that call.
fn suite_products_route(suite: &str, w: &str, n: &str, rest: &[&str]) -> Option<Vec<String>> {
    const OBJECTS: [&str; 2] = ["products", "product"];
    let call = (w == "list" && OBJECTS.contains(&n)) || (OBJECTS.contains(&w) && n == "list");
    call.then(|| ["guip", "list", "products", "--suite", suite].iter().map(|s| s.to_string()).chain(rest.iter().map(|s| s.to_string())).collect())
}

/// THE SUITE'S POLICY VIEW (wwas gap 9, v1190-wwas-policy): `list
/// policies` (in either order, singular or plural) is the router's word of
/// every suite, as `list products` is — one view of the rules every member
/// keeps: each member that has `get policy` answers it, one section per
/// member (`--output json`: one object, the member's name → its answer).
/// Reading only; a change stays the member's own `set policy`.
fn suite_policies_call(w: &str, n: &str) -> bool {
    const OBJECTS: [&str; 2] = ["policies", "policy"];
    (w == "list" && OBJECTS.contains(&n)) || (OBJECTS.contains(&w) && n == "list")
}

/// The members' answers as one view: text sections, or one JSON object
/// (an answer that is no JSON stays its text).
fn suite_policies_view(suite: &str, answers: &[(String, i32, String)], json: bool) -> String {
    if json {
        let mut o = serde_json::Map::new();
        for (m, code, out) in answers {
            let v = serde_json::from_str::<serde_json::Value>(out.trim()).unwrap_or_else(|_| serde_json::Value::String(out.trim().to_string()));
            o.insert(m.clone(), if *code == 0 { v } else { serde_json::json!({ "error": v, "exit": code }) });
        }
        return serde_json::to_string_pretty(&serde_json::json!({ "suite": suite, "policies": o })).unwrap_or_default();
    }
    let mut t = String::new();
    for (m, code, out) in answers {
        t.push_str(&format!("── {m} (aoex {suite} {m} get policy){}\n", if *code == 0 { String::new() } else { format!(" — failed, exit {code}") }));
        let body = out.trim_end();
        t.push_str(if body.is_empty() { "(no policy set)" } else { body });
        t.push_str("\n\n");
    }
    t
}

/// A MEMBER'S NAME THAT IS ALSO THE FIRST WORD OF ANOTHER MEMBER'S COMMAND
/// (in eams the member work, and wlph's `work done`, `work history`):
/// `aoex <suite> <member> …` is the member's call, always — but where the
/// words after the name are no command of that member and the words WITH
/// the name are the command of exactly one other member, the short form
/// reaches that member's command. `words` are the command words after the
/// suite (the member's name first); the member that owns the command, or
/// `None`: the named member's call. A member whose commands are not known
/// here (not installed) keeps its call.
fn suite_member_word_owner(first: &str, words: &[&str], all: &[fndn_prim::suites::Member], cmds: &dyn Fn(&str) -> Option<Vec<String>>) -> Option<String> {
    if words.len() < 2 || words[0] != first {
        return None;
    }
    let (named, others): (Vec<fndn_prim::suites::Member>, Vec<fndn_prim::suites::Member>) = all.iter().filter(|m| m.role != "own").cloned().partition(|m| m.family == first);
    // the named member's commands must be known, and the words after its
    // name must be none of them
    if named.is_empty() || named.iter().any(|m| cmds(&m.family).is_none_or(|c| c.is_empty())) || !fndn_prim::suites::owners(&words[1..], &named, cmds).is_empty() {
        return None;
    }
    match fndn_prim::suites::owners(words, &others, cmds).as_slice() {
        // at least the name and one more word: a one-word command `work` of
        // another member never takes the member's call away
        [(m, n)] if *n >= 2 => Some(m.clone()),
        _ => None,
    }
}

/// A MEMBER'S OWN `list products` IS NEVER SILENTLY SHADOWED: the suite's
/// `list products` stays the router's word (the suite's products), so a
/// member that has a command of the same words (icsm's service products in
/// icts) is reached in the long form only. The members that have it — the
/// suite's listing and the answer of `aoex <suite> list products` name them
/// with the call that reaches their own command.
fn suite_products_members(members: &[(String, Vec<String>)]) -> Vec<String> {
    const OWN: [&str; 4] = ["list products", "list product", "products list", "product list"];
    members.iter().filter(|(_, c)| c.iter().any(|c| OWN.contains(&c.as_str()))).map(|(m, _)| m.clone()).collect()
}

/// The line that names a member's own `list products` beside the suite's.
fn suite_products_note(suite: &str, member: &str) -> String {
    format!("aoex {suite} list products: the suite's products — {member} has a list products of its own: `aoex {suite} {member} list products …`")
}

/// What `aoex <suite> <word> …` does.
#[derive(Debug, PartialEq)]
enum SuiteRoute {
    /// run `aoex <member> <rest…>` (the word kept unless it named the member)
    Member { member: String, keep_word: bool },
    /// the suite's own command handles it
    Own,
    /// the suite's merged command list
    List,
    /// refused, with the reason
    Refuse(String),
}

/// THE DECISION, pure: `members` the suite's products with their verbs (a
/// nested suite already expanded into its products), `own` the suite's own
/// command's verbs when it has one.
fn suite_route(suite: &str, word: Option<&str>, members: &[(String, Vec<String>)], nested: &[String], own: Option<&[String]>) -> SuiteRoute {
    let Some(w) = word else { return if own.is_some() { SuiteRoute::Own } else { SuiteRoute::List } };
    if own.is_none() && matches!(w, "help" | "--help" | "-h" | "commands") {
        return SuiteRoute::List;
    }
    if members.iter().any(|(m, _)| m == w) || nested.iter().any(|n| n == w) {
        return SuiteRoute::Member { member: w.to_string(), keep_word: false };
    }
    if own.is_some_and(|v| v.iter().any(|x| x == w)) || (own.is_some() && w.starts_with('-')) {
        return SuiteRoute::Own;
    }
    let owners: Vec<&str> = members.iter().filter(|(_, v)| v.iter().any(|x| x == w)).map(|(m, _)| m.as_str()).collect();
    match owners.as_slice() {
        [one] => SuiteRoute::Member { member: (*one).to_string(), keep_word: true },
        [] if own.is_some() => SuiteRoute::Own,
        [] => SuiteRoute::Refuse(format!(
            "aoex {suite} {w}: no product of the suite {suite} has the command {w} — `aoex {suite}` lists the suite's commands"
        )),
        many => SuiteRoute::Refuse(format!(
            "aoex {suite} {w}: {w} is a command of {} — name the product: {}",
            many.join(" and "),
            many.iter().map(|m| format!("`aoex {suite} {m} {w} …`")).collect::<Vec<_>>().join(" or ")
        )),
    }
}

/// The suite's products with their verbs, nested suites expanded (a cycle
/// is cut); `nested` gets the suites met inside.
fn suite_products(suite: &str, suites: &std::collections::BTreeMap<String, Vec<String>>, verbs: &dyn Fn(&str) -> Vec<String>, seen: &mut Vec<String>, nested: &mut Vec<String>) -> Vec<(String, Vec<String>)> {
    seen.push(suite.to_string());
    let mut out = Vec::new();
    for m in suites.get(suite).cloned().unwrap_or_default() {
        if seen.contains(&m) {
            continue;
        }
        if suites.contains_key(&m) {
            nested.push(m.clone());
            out.extend(suite_products(&m, suites, verbs, seen, nested));
        } else {
            out.push((m.clone(), verbs(&m)));
        }
    }
    out
}

/// `aoex <suite> …` → the argument list to dispatch instead (a member's),
/// `Ok(None)` = dispatch as usual (no suite, or the suite's own command),
/// `Err(code)` = said and done (the groups printed, or refused).
///
/// THE SUITE IS THE UNION OF ITS MEMBERS (user 2026-12-04: "in a suite the
/// products, substrates and tools should be accessable (usable); its commands
/// is the union of the products, substrate, tools commands grouped and
/// subgrouped"): the members are REPOS.toml's and suites.yaml's
/// (fndn_prim::suites::members), the groups suites.yaml's. `aoex <suite>`
/// shows the groups; `aoex <suite> <member> …` is the member's call, always;
/// `aoex <suite> <command> …` goes to the one member (or the suite's own
/// command) that has the command, and names the choices when two have it.
fn suite_dispatch(env: &Env, args: &[&str]) -> Result<Option<Vec<String>>, u8> {
    let name = args[0];
    let bases = registry_bases();
    let Some((ao_dir, text)) = bases.iter().find_map(|(b, fleet)| {
        let d = family_dir(b, *fleet, "ao");
        std::fs::read_to_string(d.join(REGISTRY_FILE)).ok().map(|t| (d, t))
    }) else {
        return Ok(None);
    };
    let suites = parse_suites(&text);
    if !suites.contains_key(name) {
        return Ok(None);
    }
    let reg = fndn_prim::fleet::Registry::parse(&text).unwrap_or_default();
    let data = fndn_prim::suites::SuitesFile::of_ao_dir(&ao_dir).unwrap_or_else(|e| {
        eprintln!("aoex {name}: {e} — the suite's groups are not shown");
        Default::default()
    });
    let entry = data.suites.get(name);
    let own = resolve(env, name).is_some();
    let all = fndn_prim::suites::members(name, &reg, entry, own);
    // a member is here when its command resolves, or its directory is
    // installed (a member without a command of its own); a library is
    // compiled into the others and has no commands
    let library = |f: &str| reg.get(f).is_some_and(|r| r.embedded());
    let installed = |f: &str| library(f) || resolve(env, f).is_some() || fndn_prim::place::home_given(&|k| std::env::var(k).ok()).is_some_and(|h| h.join(f).is_dir());
    let cmds = |f: &str| -> Option<Vec<String>> {
        if library(f) {
            return Some(Vec::new());
        }
        if !installed(f) {
            return None;
        }
        Some(bases.iter().find_map(|(b, fleet)| fndn_prim::suites::family_commands(f, &family_dir(b, *fleet, f))).unwrap_or_default())
    };
    // the objects a member declares (its specs/run/cli/objects.yaml): the
    // suite's windows subgroup a task's commands as the member's own do
    let objects = |f: &str| -> Vec<String> {
        bases.iter().find_map(|(b, fleet)| std::fs::read_to_string(family_dir(b, *fleet, f).join("specs/run/cli/objects.yaml")).ok()).map(|t| declared_objects(&t)).unwrap_or_default()
    };
    let first = args.get(1).copied();
    // THE GROUPS: bare, help, or the listing as JSON
    let json = args.len() == 3 && args[1] == "--output" && args[2] == "json";
    if json || matches!(first, None | Some("help" | "--help" | "-h" | "commands")) {
        print_suite(name, entry, &all, &cmds, &installed, &objects, json);
        return Err(0);
    }
    mark_suite(name);
    let first = first.unwrap_or("");
    // the products: the router's words of every suite (the GUI daemon
    // answers) — unless the first word names a member or a nested suite
    let mut nested = Vec::new();
    let verbs = |fam: &str| -> Vec<String> {
        bases.iter().find_map(|(b, fleet)| std::fs::read_to_string(family_dir(b, *fleet, fam).join("specs/run/cli/cli.yaml")).ok()).map(|t| spec_verbs(&t)).unwrap_or_default()
    };
    let products = suite_products(name, &suites, &verbs, &mut Vec::new(), &mut nested);
    let member_named = all.iter().any(|m| m.family == first && m.role != "own") || nested.iter().any(|n| n == first) || products.iter().any(|(m, _)| m == first);
    if let Some(call) = args.get(2).filter(|_| !member_named).and_then(|next| suite_products_route(name, first, next, &args[3..])) {
        // a member's command of the same words: said, with the long form
        let theirs: Vec<(String, Vec<String>)> = all.iter().filter(|m| m.role != "own").filter_map(|m| cmds(&m.family).map(|c| (m.family.clone(), c))).collect();
        for m in suite_products_members(&theirs) {
            eprintln!("{}", suite_products_note(name, &m));
        }
        return Ok(Some(call));
    }
    // THE POLICY VIEW: every member's `get policy`, one view
    if args.get(2).is_some_and(|next| !member_named && suite_policies_call(first, next)) {
        let here: Vec<fndn_prim::suites::Member> = all.iter().filter(|m| m.role != "own" && cmds(&m.family).is_some()).cloned().collect();
        let owners: Vec<String> = here
            .iter()
            .filter(|m| cmds(&m.family).is_some_and(|c| c.iter().any(|c| c == "get policy")))
            .map(|m| m.family.clone())
            .collect();
        if owners.is_empty() {
            eprintln!("aoex {name} list policies: no member of the suite {name} installed here has `get policy`");
            return Err(EXIT_USAGE);
        }
        let rest: Vec<&str> = args[3..].to_vec();
        let json = rest.windows(2).any(|w| w[0] == "--output" && w[1] == "json") || rest.contains(&"--output=json");
        let me = std::env::current_exe().unwrap_or_else(|_| "aoex".into());
        let mut answers = Vec::new();
        let mut worst = 0;
        for m in &owners {
            let out = std::process::Command::new(&me).arg(m).args(["get", "policy"]).args(&rest).stdin(std::process::Stdio::null()).output();
            let (code, text) = match out {
                Ok(o) => {
                    let mut t = String::from_utf8_lossy(&o.stdout).into_owned();
                    if !o.status.success() {
                        t.push_str(&String::from_utf8_lossy(&o.stderr));
                    }
                    (o.status.code().unwrap_or(1), t)
                }
                Err(e) => (1, format!("{e}")),
            };
            worst = worst.max(code);
            answers.push((m.clone(), code, text));
        }
        print!("{}", suite_policies_view(name, &answers, json));
        return Err(if worst == 0 { 0 } else { 1 });
    }
    // `aoex <suite> <member> …`: the member's call, always (a member not
    // installed here is the on-demand install's, as `aoex <member> …` is)
    if member_named {
        // … unless the member's name is the first word of ANOTHER member's
        // command (`aoex eams work done`: wlph's `work done`, beside the
        // member work)
        let words: Vec<&str> = args[1..].iter().copied().take_while(|w| command_word(w)).collect();
        if let Some(m) = suite_member_word_owner(first, &words, &all, &cmds) {
            return Ok(Some(std::iter::once(m).chain(args[1..].iter().map(|s| s.to_string())).collect()));
        }
        return Ok(Some(args[2..].iter().fold(vec![first.to_string()], |mut v, a| {
            v.push(a.to_string());
            v
        })));
    }
    // THE SHORT FORM: the one member whose command the words are — the
    // suite's own command first
    let words: Vec<&str> = args[1..].iter().copied().take_while(|w| command_word(w)).collect();
    let here: Vec<fndn_prim::suites::Member> = all.iter().filter(|m| m.role == "own" || cmds(&m.family).is_some()).cloned().collect();
    let found = fndn_prim::suites::owners(&words, &here, &cmds);
    if found.iter().any(|(m, _)| m == name) {
        return Ok(None);
    }
    match found.as_slice() {
        [(m, _)] => return Ok(Some(std::iter::once(m.clone()).chain(args[1..].iter().map(|s| s.to_string())).collect())),
        [] => {}
        many => {
            let n = many[0].1;
            let cmd = words[..n].join(" ");
            // the suite's own command first, a level of its own too (`aoex
            // vift check`, which has subcommands and runs alone)
            let level = format!("{cmd} ");
            if here.iter().any(|m| m.role == "own" && cmds(&m.family).is_some_and(|c| c.iter().any(|c| c.starts_with(&level)))) {
                return Ok(None);
            }
            eprintln!(
                "aoex {name} {cmd}: a command of {} — name the member: {}",
                many.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>().join(" and "),
                many.iter().map(|(m, _)| format!("`aoex {name} {m} {cmd} …`")).collect::<Vec<_>>().join(" or ")
            );
            return Err(EXIT_USAGE);
        }
    }
    // the members not here: the command may be one of theirs — the
    // groups' patterns say whose
    let said = words.join(" ");
    let theirs: Vec<&str> = all
        .iter()
        .filter(|m| m.role != "own" && cmds(&m.family).is_none())
        .filter(|m| entry.is_some_and(|e| e.groups.iter().any(|g| g.commands.iter().any(|(f, ps)| *f == m.family && ps.iter().any(|p| !p.split_whitespace().all(|w| w == "*") && fndn_prim::suites::strength(p, &said).is_some())))))
        .map(|m| m.family.as_str())
        .collect();
    if !theirs.is_empty() {
        eprintln!(
            "aoex {name} {said}: a command of {}, not installed here — {}",
            theirs.join(" or "),
            theirs.iter().map(|f| format!("`aoex install --family {f}`")).collect::<Vec<_>>().join(" or ")
        );
        return Err(EXIT_USAGE);
    }
    // no member has the whole command: the two syntax orders and a single
    // word, as the members' specs say (the object first, the other number)
    let installed_products: Vec<(String, Vec<String>)> = products.iter().filter(|(m, _)| installed(m)).cloned().collect();
    let own_verbs = own.then(|| verbs(name));
    let pair = match args.get(2) {
        Some(next) if own_verbs.as_deref().is_none_or(|v| !v.iter().any(|x| x == first)) => {
            let pairs: Vec<(String, Vec<(String, String)>)> = installed_products
                .iter()
                .map(|(m, _)| {
                    let text = bases.iter().find_map(|(b, fleet)| std::fs::read_to_string(family_dir(b, *fleet, m).join("specs/run/cli/cli.yaml")).ok()).unwrap_or_default();
                    (m.clone(), spec_pairs(&text))
                })
                .collect();
            suite_pair_route(name, first, next, &pairs)
        }
        _ => None,
    };
    match pair.unwrap_or_else(|| suite_route(name, Some(first), &installed_products, &nested, own_verbs.as_deref())) {
        SuiteRoute::Own => Ok(None),
        SuiteRoute::Member { member, keep_word } => {
            let rest = if keep_word { &args[1..] } else { &args[2..] };
            Ok(Some(std::iter::once(member).chain(rest.iter().map(|s| s.to_string())).collect()))
        }
        SuiteRoute::List => {
            print_suite(name, entry, &all, &cmds, &installed, &objects, false);
            Err(0)
        }
        SuiteRoute::Refuse(m) => {
            eprintln!("{m}");
            let missing: Vec<&str> = all.iter().filter(|m| m.role != "own" && cmds(&m.family).is_none()).map(|m| m.family.as_str()).collect();
            if !missing.is_empty() {
                eprintln!("not installed here: {}", missing.iter().map(|f| format!("{f} (`aoex install --family {f}`)")).collect::<Vec<_>>().join(", "));
            }
            Err(EXIT_USAGE)
        }
    }
}

macro_rules! outln {
    ($o:expr, $($a:tt)*) => {{
        $o.push_str(&format!($($a)*));
        $o.push('\n');
    }};
}

/// THE SUITE'S GROUPS (`aoex <suite>`): its members — installed or not, with
/// the one command that installs one — then every group with its members'
/// commands; the commands no group takes last, so none is lost. `json`: the
/// same as one JSON document (the GUI's suite window reads it).
/// The words of an objects.yaml (`objects:` — one word per line): the
/// top-level command words a family declares as objects.
fn declared_objects(text: &str) -> Vec<String> {
    let mut inside = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim_end();
        if l.trim().is_empty() {
            continue;
        }
        if !l.starts_with(' ') && !l.starts_with('-') {
            inside = l.trim() == "objects:";
            continue;
        }
        if let Some(w) = l.trim().strip_prefix("- ").filter(|_| inside) {
            let w = w.trim().trim_matches(|c| c == '\'' || c == '"');
            if !w.is_empty() {
                out.push(w.to_string());
            }
        }
    }
    out
}

fn print_suite(name: &str, entry: Option<&fndn_prim::suites::Suite>, all: &[fndn_prim::suites::Member], cmds: &dyn Fn(&str) -> Option<Vec<String>>, installed: &dyn Fn(&str) -> bool, objects: &dyn Fn(&str) -> Vec<String>, json: bool) {
    let g = fndn_prim::suites::group(entry, all, cmds);
    let title = entry.map(|e| e.title.as_str()).unwrap_or("");
    let state = |f: &str| if cmds(f).is_some() || installed(f) { "installed" } else { "not installed" };
    let mut other: Vec<(String, String)> = g.ungrouped.clone();
    other.extend(g.twice.iter().map(|(m, c, _)| (m.clone(), c.clone())));
    let mut out = String::new();
    if json {
        let v = serde_json::json!({
            "suite": name,
            "title": title,
            "members": all.iter().map(|m| serde_json::json!({
                "family": m.family, "role": m.role, "why": m.why,
                "installed": state(&m.family) == "installed",
                "install": if state(&m.family) == "installed" { String::new() } else { format!("aoex install --family {}", m.family) },
                "commands": cmds(&m.family).map(|v| v.len()),
                "objects": objects(&m.family),
            })).collect::<Vec<_>>(),
            "groups": g.groups.iter().map(|x| serde_json::json!({
                "name": x.name, "title": x.title, "about": x.about,
                "members": x.members.iter().map(|(f, c)| serde_json::json!({"family": f, "commands": c, "installed": state(f) == "installed"})).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "other": other.iter().map(|(f, c)| serde_json::json!({"family": f, "command": c})).collect::<Vec<_>>(),
        });
        let _ = std::io::Write::write_all(&mut std::io::stdout(), format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_default()).as_bytes());
        return;
    }
    outln!(out, "{name} — {}a suite: the commands of its members, by task", if title.is_empty() { String::new() } else { format!("{title}, ") });
    out.push('\n');
    outln!(out, "Usage: aoex {name} [MEMBER] <COMMAND> [OPTIONS]");
    out.push('\n');
    outln!(out, "members:");
    for m in all {
        let st = state(&m.family);
        let how = if st == "installed" { String::new() } else { format!(" — install: `aoex install --family {}`", m.family) };
        outln!(out, "  {:<6} {:<9} {:<13} {}{how}", m.family, m.role, st, m.why);
    }
    for x in &g.groups {
        out.push('\n');
        outln!(out, "{}: {}", if x.title.is_empty() { &x.name } else { &x.title }, x.about);
        for (f, c) in &x.members {
            if c.is_empty() {
                outln!(out, "  {f:<6} (not installed — `aoex install --family {f}`)");
            } else {
                outln!(out, "  {f:<6} {}", c.join(" · "));
            }
        }
    }
    if !other.is_empty() {
        out.push('\n');
        outln!(out, "Other — commands in no group of this release's data");
        for (f, c) in &other {
            outln!(out, "  {f:<6} {c}");
        }
    }
    out.push('\n');
    outln!(out, "  aoex {name} <member> <command> …   a member's command, always");
    outln!(out, "  aoex {name} <command> …            where one member has the command");
    outln!(out, "  aoex {name} list products          the suite's products, installed or not");
    let theirs: Vec<(String, Vec<String>)> = all.iter().filter(|m| m.role != "own").filter_map(|m| cmds(&m.family).map(|c| (m.family.clone(), c))).collect();
    for m in suite_products_members(&theirs) {
        outln!(out, "  aoex {name} {m} list products     {m}'s own list products — only with the member named");
    }
    let _ = std::io::Write::write_all(&mut std::io::stdout(), out.as_bytes());
}

#[cfg(test)]
mod suite_tests {
    #[test]
    fn list_policies_is_the_router_word_of_every_suite() {
        use super::{suite_policies_call, suite_policies_view};
        assert!(suite_policies_call("list", "policies"));
        assert!(suite_policies_call("policies", "list"));
        assert!(suite_policies_call("list", "policy"));
        assert!(!suite_policies_call("get", "policy"));
        assert!(!suite_policies_call("list", "products"));
        let answers = vec![
            ("wfen".to_string(), 0, "max_parallel: 8\n".to_string()),
            ("wlen".to_string(), 0, String::new()),
            ("wffd".to_string(), 2, "refused: no session\n".to_string()),
        ];
        let t = suite_policies_view("wwas", &answers, false);
        assert!(t.contains("── wfen (aoex wwas wfen get policy)\nmax_parallel: 8\n"), "{t}");
        assert!(t.contains("── wlen (aoex wwas wlen get policy)\n(no policy set)"), "{t}");
        assert!(t.contains("── wffd (aoex wwas wffd get policy) — failed, exit 2\nrefused: no session"), "{t}");
        let j: serde_json::Value = serde_json::from_str(&suite_policies_view("wwas", &[("wfen".into(), 0, "{\"max_parallel\":8}".into()), ("wlfd".into(), 1, "boom".into())], true)).unwrap();
        assert_eq!(j["suite"], "wwas");
        assert_eq!(j["policies"]["wfen"]["max_parallel"], 8);
        assert_eq!(j["policies"]["wlfd"]["error"], "boom");
        assert_eq!(j["policies"]["wlfd"]["exit"], 1);
    }

    use super::*;

    const REG: &str = r#"
[repo.ao-obss]
offering = "suite"
[repo.ao-obsv]
offering = "product"
suite = "obss"
[repo.ao-moni]
offering = "product"
suite = "obss"
[repo.ao-ops]
offering = "suite"
[repo.ao-prot]
suite = "ops"   # a product of ops
"#;

    fn m(v: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        v.iter().map(|(a, b)| (a.to_string(), b.iter().map(|x| x.to_string()).collect())).collect()
    }

    #[test]
    fn a_spec_gives_its_two_word_commands() {
        let t = "family: vvft\nparameters:\n  agent: {}\ncommands:\n  list:\n    about: x\n    commands:\n      images:\n        about: y\n        parameters:\n          target:\n            help: z\n      vms: {}\n  start:\n    parameters:\n      force: {}\n    commands:\n      vm:\n        about: v\n  info:\n    about: i\nextensions: {}\n";
        assert_eq!(spec_pairs(t), vec![("list".to_string(), "images".to_string()), ("list".into(), "vms".into()), ("start".into(), "vm".into())]);
    }

    /// a member's declared objects, as its objects.yaml lists them
    #[test]
    fn the_declared_objects_of_a_member() {
        assert_eq!(declared_objects("# prot\nobjects:\n- archive\n- audit  # the audits\n- 'recovery'\n"), vec!["archive", "audit", "recovery"]);
        assert_eq!(declared_objects("other:\n- x\nobjects:\n  - check\n"), vec!["check"]);
        assert!(declared_objects("objects: []\n").is_empty());
    }

    /// TWO SYNTAX ORDERS IN A SUITE: the two words decide the member, in
    /// either order (vvft verb first, vcft object first).
    #[test]
    fn a_suites_products_are_the_gui_daemons_listing() {
        let call = |w: &str, n: &str, rest: &[&str]| suite_products_route("obss", w, n, rest);
        let want: Vec<String> = ["guip", "list", "products", "--suite", "obss", "--json"].iter().map(|s| s.to_string()).collect();
        assert_eq!(call("list", "products", &["--json"]), Some(want.clone()));
        assert_eq!(call("products", "list", &["--json"]), Some(want));
        assert_eq!(call("list", "product", &[]).map(|v| v.len()), Some(5));
        // anything else stays the members' (a product's `list`)
        assert_eq!(call("list", "benchmarks", &[]), None);
        assert_eq!(call("list", "daemons", &[]), None);
    }

    /// A member's own `list products` (icsm in icts) is named, never
    /// silently shadowed by the suite's.
    #[test]
    fn a_members_own_list_products_is_named_beside_the_suites() {
        let m = |f: &str, c: &[&str]| (f.to_string(), c.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let members = [m("icsm", &["define product", "list products", "list services"]), m("asum", &["list", "classes"]), m("iclm", &["list product-content"])];
        assert_eq!(suite_products_members(&members), vec!["icsm".to_string()]);
        assert!(suite_products_members(&members[1..]).is_empty());
        let note = suite_products_note("icts", "icsm");
        assert!(note.contains("the suite's products") && note.contains("`aoex icts icsm list products …`"), "{note}");
    }

    /// ao.env gives the plugins its `AO_` keys — the estate's roots — but
    /// never a benchmarks' setting: `AO_BENCH_STORE` there (its former
    /// place) names no bench store.
    #[test]
    fn ao_env_gives_no_bench_setting() {
        assert!(from_estate_config("AO_DATA") && from_estate_config("AO_EDITION"));
        assert!(!from_estate_config("AO_BENCH_STORE") && !from_estate_config("AO_BENCH_MIN_GBPS_CEPHFS"));
        assert!(!from_estate_config("UNIT_DIR") && !from_estate_config("PATH"));
    }

    /// THE BENCHMARKS ARE THE FAMILY bnch's: a suite has no benchmark words
    /// of its own — `run benchmark` is the word `run` of the suite's
    /// products like any other (`aoex <suite> run benchmark` is no command:
    /// refused where no product, or two, have a `run`).
    /// A member's name that is the first word of another member's command
    /// (eams: the member work, wlph's `work done`): the short form reaches
    /// that command; the member's own commands and words stay the member's.
    #[test]
    fn a_members_name_as_first_word_of_another_members_command_reaches_it() {
        let m = |f: &str| fndn_prim::suites::Member { family: f.into(), role: "substrate".into(), why: String::new(), scope: Vec::new() };
        let all = [m("work"), m("wlph"), m("mntc"), m("asrm")];
        let cmds = |f: &str| -> Option<Vec<String>> {
            let c: &[&str] = match f {
                "work" => &["create order", "order history", "done order"],
                "wlph" => &["work done", "work history", "plan week", "work"],
                "mntc" => &["work history", "generate"],
                _ => return None,
            };
            Some(c.iter().map(|s| s.to_string()).collect())
        };
        let own = |words: &[&str]| suite_member_word_owner("work", words, &all, &cmds);
        // wlph's command, with its arguments after it
        assert_eq!(own(&["work", "done"]), Some("wlph".to_string()));
        // the member's own commands and a bare name stay the member's call
        assert_eq!(own(&["work", "create", "order"]), None);
        assert_eq!(own(&["work", "done", "order"]), None, "work has `done order`");
        assert_eq!(own(&["work"]), None);
        // a word no member has (the router's words of the member): the member's call
        assert_eq!(own(&["work", "policy"]), None);
        // two other members have it: the member's call, never a guess
        assert_eq!(own(&["work", "history"]), None);
        // a member whose commands are not known here keeps its call
        assert_eq!(suite_member_word_owner("asrm", &["asrm", "work", "done"], &all, &cmds), None);
        assert_eq!(suite_member_word_owner("mntc", &["mntc", "generate"], &all, &cmds), None);
    }

    #[test]
    fn a_suites_old_benchmark_words_are_no_suite_command() {
        let ms = m(&[("obsv", &["list", "run"]), ("moni", &["check", "run"])]);
        let SuiteRoute::Refuse(why) = suite_route("obss", Some("run"), &ms, &[], None) else { panic!() };
        assert!(why.contains("name the product") && !why.contains("benchmark"), "{why}");
        let SuiteRoute::Refuse(why) = suite_route("obss", Some("benchmark"), &ms, &[], None) else { panic!() };
        assert!(why.contains("no product of the suite obss has the command benchmark"), "{why}");
    }

    #[test]
    fn a_suites_two_words_find_the_member_in_either_order() {
        let p = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let pairs = vec![
            ("vvft".to_string(), p(&[("start", "vm"), ("list", "images"), ("list", "vms")])),
            ("vcft".to_string(), p(&[("container", "start"), ("image", "list")])),
        ];
        let member = |m: &str| Some(SuiteRoute::Member { member: m.into(), keep_word: true });
        assert_eq!(suite_pair_route("vift", "start", "vm", &pairs), member("vvft"));
        assert_eq!(suite_pair_route("vift", "vm", "start", &pairs), member("vvft"));
        assert_eq!(suite_pair_route("vift", "start", "container", &pairs), member("vcft"));
        assert_eq!(suite_pair_route("vift", "container", "start", &pairs), member("vcft"));
        // the exact command wins over the other order and the other number
        assert_eq!(suite_pair_route("vift", "image", "list", &pairs), member("vcft"));
        assert_eq!(suite_pair_route("vift", "images", "list", &pairs), member("vvft"));
        assert_eq!(suite_pair_route("vift", "vm", "list", &pairs), member("vvft"));
        // a flag or a value after the first word: the first word decides
        assert_eq!(suite_pair_route("vift", "start", "--target", &pairs), None);
        assert_eq!(suite_pair_route("vift", "frob", "nicate", &pairs), None);
        let both = vec![("a".to_string(), p(&[("start", "vm")])), ("b".to_string(), p(&[("vm", "start")]))];
        assert_eq!(suite_pair_route("s", "start", "vm", &both), member("a"), "the exact order first");
        let two = vec![("a".to_string(), p(&[("start", "vm")])), ("b".to_string(), p(&[("start", "vm")]))];
        assert!(matches!(suite_pair_route("s", "vm", "start", &two), Some(SuiteRoute::Refuse(m)) if m.contains("a and b")));
    }

    #[test]
    fn the_registry_names_the_suites_and_their_members() {
        let s = parse_suites(REG);
        assert_eq!(s["obss"], vec!["obsv", "moni"]);
        assert_eq!(s["ops"], vec!["prot"]);
        assert!(!s.contains_key("obsv"));
    }

    #[test]
    fn a_spec_gives_its_top_level_verbs() {
        let t = "family: obsv\nparameters:\n  agent: {}\ncommands:\n  alert:\n    about: x\n    commands:\n      list: {}\n  runs:\n    about: y\nextensions: {}\n";
        assert_eq!(spec_verbs(t), vec!["alert", "runs"]);
    }

    #[test]
    fn a_suites_commands_are_its_products_merged() {
        let ms = m(&[("obsv", &["alert", "runs", "policy"]), ("moni", &["check", "policy"])]);
        // a verb one product owns goes to it, unchanged
        assert_eq!(suite_route("obss", Some("runs"), &ms, &[], None), SuiteRoute::Member { member: "obsv".into(), keep_word: true });
        assert_eq!(suite_route("obss", Some("check"), &ms, &[], None), SuiteRoute::Member { member: "moni".into(), keep_word: true });
        // naming the product
        assert_eq!(suite_route("obss", Some("moni"), &ms, &[], None), SuiteRoute::Member { member: "moni".into(), keep_word: false });
        // two owners: refused, naming both
        let SuiteRoute::Refuse(why) = suite_route("obss", Some("policy"), &ms, &[], None) else { panic!() };
        assert!(why.contains("obsv and moni") && why.contains("aoex obss moni policy"), "{why}");
        // nobody's
        assert!(matches!(suite_route("obss", Some("nope"), &ms, &[], None), SuiteRoute::Refuse(_)));
        // bare, or help: the merged list
        assert_eq!(suite_route("obss", None, &ms, &[], None), SuiteRoute::List);
        assert_eq!(suite_route("obss", Some("help"), &ms, &[], None), SuiteRoute::List);
    }

    #[test]
    fn a_suite_with_a_command_of_its_own_keeps_its_verbs() {
        let ms = m(&[("obsv", &["alert", "runs"]), ("moni", &["check"])]);
        let own = vec!["alert".to_string(), "collect".to_string()];
        assert_eq!(suite_route("obss", Some("alert"), &ms, &[], Some(&own)), SuiteRoute::Own);
        assert_eq!(suite_route("obss", Some("check"), &ms, &[], Some(&own)), SuiteRoute::Member { member: "moni".into(), keep_word: true });
        assert_eq!(suite_route("obss", Some("--help"), &ms, &[], Some(&own)), SuiteRoute::Own);
        assert_eq!(suite_route("obss", None, &ms, &[], Some(&own)), SuiteRoute::Own);
    }

    #[test]
    fn a_suite_in_the_suite_is_followed_down() {
        let reg = "[repo.ao-all]\noffering = \"suite\"\n[repo.ao-obss]\noffering = \"suite\"\nsuite = \"all\"\n[repo.ao-obsv]\nsuite = \"obss\"\n[repo.ao-prot]\nsuite = \"all\"\n";
        let s = parse_suites(reg);
        let verbs = |f: &str| if f == "obsv" { vec!["runs".to_string()] } else { vec!["backup".to_string()] };
        let mut nested = Vec::new();
        let ms = suite_products("all", &s, &verbs, &mut Vec::new(), &mut nested);
        assert_eq!(ms.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), vec!["obsv", "prot"]);
        assert_eq!(nested, vec!["obss"]);
        assert_eq!(suite_route("all", Some("runs"), &ms, &nested, None), SuiteRoute::Member { member: "obsv".into(), keep_word: true });
        assert_eq!(suite_route("all", Some("obss"), &ms, &nested, None), SuiteRoute::Member { member: "obss".into(), keep_word: false });
    }
}
