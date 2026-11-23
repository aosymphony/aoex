//! `aoex` dispatcher binary.
//!
//! See crate docs in `lib.rs` for the design model.

use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use aoex::{list_plugins, resolve, Env, Source, WELL_KNOWN_PLUGINS};

#[path = "aoex/child.rs"]
mod child;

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
    load_estate_config();
    load_session();

    // argv[0] is our own name; drop it.
    let args: Vec<&str> = argv.iter().skip(1).map(String::as_str).collect();

    // Extract global --elapsed/-e if present anywhere before the
    // plugin name. kubectl convention is that the dispatcher's
    // flags come first, before the subcommand. We only look at
    // leading args; once we hit a non-flag, everything else is
    // plugin-bound.
    let (elapsed, rest) = extract_elapsed(&args);

    let result = run(&rest, elapsed, elapsed_start);
    ExitCode::from(result)
}

/// THE ESTATE'S ROOTS FROM ITS CONFIG (user-ruled 2026-09-27: "AO_DATA has
/// to be defined during installation of ao and stored in the configs").
/// The installation records AO_HOME and AO_DATA in `$AO_HOME/config/ao.env`;
/// the dispatcher reads it — at `$AO_HOME`, else at a directory above this
/// binary (it lives in `$AO_HOME/bin`, or `$AO_HOME/aoex/bin` resolved) — and
/// sets each key the environment does not already carry, so every plugin
/// it starts sees the estate's own roots. A value in the environment wins.
fn load_estate_config() {
    use std::path::PathBuf;
    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(h) = std::env::var_os("AO_HOME").filter(|h| !h.is_empty()) {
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
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            if k.starts_with("AO_") && std::env::var_os(k).is_none_or(|x| x.is_empty()) {
                std::env::set_var(k, v);
            }
        }
    }
}

/// THE CALLER'S COMMAND-LINE SESSION. `aoex user login` keeps the session
/// in ao-user's session file — `AO_SESSION_FILE`, else
/// `~/.ao/session` (per person), mode 0600; the location, and the
/// one-time move of a session an older release kept in
/// `~/.config/ao/session`, are ao-user's (`user_lib::read_session_file`).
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
    match user_lib::read_session_file() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("aoex: {e} — ignored (`aoex user login` again)");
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

/// Extract the `--elapsed`/`-e` flag from leading args. Returns
/// `(flag, remaining_args)` where `flag` is true iff the flag was
/// present in a leading-position (before the plugin name).
fn extract_elapsed<'a>(args: &[&'a str]) -> (bool, Vec<&'a str>) {
    let mut elapsed = false;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--elapsed" | "-e" => {
                elapsed = true;
                i += 1;
            }
            _ => break,
        }
    }
    (elapsed, args[i..].to_vec())
}

fn run(args: &[&str], elapsed: bool, started: Instant) -> u8 {
    // Bare `aoex` or `aoex --help`: print help.
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        print_help();
        return 0;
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

    // THE ESTATE VERBS (user-ruled 2026-10-20: "no aoex install <family>;
    // for example aoex install prot; aoex install|uninstall|... ao is
    // invalid. aoex.sh install <family> (including ao) is valid"):
    // `aoex install|uninstall|update|verify <family> [args…]` runs the ao
    // family's card of that name with FAMILY=<family>, through the
    // workflow engine — the card is the implementation.
    if ESTATE_VERBS.contains(&args[0]) {
        return estate_verb(args[0], &args[1..], elapsed, started);
    }

    // THE INSTALL MODULE'S OWN WORDS (2026-10-31): `aoex families …` (what
    // can be installed, by class and purpose; what is installed) and `aoex
    // licence …` (the edition's licence) are the install module's commands —
    // the sdlc family's (`aoex-sdlc families|licence …`).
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
                return EXIT_PLUGIN_NOT_FOUND;
            }
        },
    };

    let status = child::status(
        Command::new(&resolved.path)
            .args(plugin_args)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit()),
    );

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

    if elapsed {
        eprintln!("aoex: elapsed {:.3?}", started.elapsed());
    }
    code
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
/// one (no alias — a family has one name). ictp → ictm: ictm is also an
/// older name of the same family, and it is live again — it is never
/// refused (see `a_live_name_is_never_an_old_one`).
const RENAMED_FAMILIES: &[(&str, &str)] = &[
    ("dvop", "sdlc"),
    ("vmcs", "vift"),
    ("vmmg", "vvft"),
    ("csmg", "vcft"),
    ("ilcm", "iclc"),
    ("iasm", "icas"),
    ("isvm", "icsv"),
    ("isvf", "ifsv"),
    ("iasf", "ifas"),
    ("ictp", "ictm"),
];

/// The refusal of a renamed family's old name: the new command, or None for
/// a name that is not an old one.
fn renamed_family(args: &[&str]) -> Option<String> {
    let (old, new) = RENAMED_FAMILIES.iter().find(|(o, _)| Some(o) == args.first())?;
    Some(format!("aoex {old}: the family {old} was renamed to {new} — `aoex {new} {}`", args[1..].join(" ")))
}

#[cfg(test)]
mod renamed_tests {
    use super::*;

    #[test]
    fn an_old_family_name_is_refused_and_names_the_new_one() {
        let m = renamed_family(&["vmmg", "list", "vm", "--output", "json"]).unwrap(); // old name
        assert!(m.contains("renamed to vvft") && m.contains("`aoex vvft list vm --output json`"), "{m}");
        assert!(renamed_family(&["csmg", "list", "container"]).unwrap().contains("`aoex vcft list container`")); // old name
        assert!(renamed_family(&["vmcs", "members"]).unwrap().contains("`aoex vift members`")); // old name
        assert!(renamed_family(&["ictp", "matrix"]).unwrap().contains("`aoex ictm matrix`")); // old name
        assert!(renamed_family(&["isvf", "desk", "list"]).unwrap().contains("`aoex ifsv desk list`")); // old name
        assert!(renamed_family(&["dvop", "gate", "list"]).unwrap().contains("`aoex sdlc gate list`")); // old name
        assert!(renamed_family(&["vvft", "list", "vm"]).is_none());
        assert!(renamed_family(&["ictm", "matrix"]).is_none(), "the live ictm is never refused");
        assert!(renamed_family(&[]).is_none());
    }

    /// ictm was ictp's name before 2026-10-07 and is its name again: no table
    /// may send the live name anywhere (a loop, or a refusal of the live family).
    #[test]
    fn a_live_name_is_never_an_old_one() {
        for (_, new) in RENAMED_FAMILIES {
            assert!(renamed_family(&[new]).is_none(), "{new} is refused");
        }
    }

    #[test]
    fn an_old_name_is_listed_once() {
        for (i, (old, _)) in RENAMED_FAMILIES.iter().enumerate() {
            assert!(!RENAMED_FAMILIES[i + 1..].iter().any(|(o, _)| o == old), "{old} is listed twice");
        }
    }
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
    match child::status(Command::new(&m.path).args(["install", "admit", "--quiet"]).args(families)) {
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
/// (`aoex-<owner> install on-demand <family>`). Its exit: 0 installed, 127
/// not a family (the classic not-found), anything else stops the call with
/// that code (3: refused or declined — it said why).
fn on_demand(env: &Env, name: &str) -> OnDemand {
    if !family_like(name) || name == PLATFORM || std::env::var_os("AO_ON_DEMAND_ACTIVE").is_some() {
        return OnDemand::NotAFamily;
    }
    let Some(m) = install_module(env) else { return OnDemand::NotAFamily };
    match child::status(Command::new(&m.path).args(["install", "on-demand", name]).env("AO_ON_DEMAND_ACTIVE", name)) {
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
const ESTATE_VERBS: &[&str] = &["install", "uninstall", "update", "verify"];

/// `aoex <verb> <family>… [category…]` — the estate card `<verb>` of the ao
/// family run by the workflow engine (`aoex wfen workflow run --file
/// <card>`, recorded like every run) with FAMILY=<family> and the args as
/// DEPLOY_CATEGORY (default `host`). The platform family itself is refused:
/// it is installed from its checkout (`scripts/aoex.sh <verb> ao`), and the
/// dispatcher is part of it.
///
/// SEVERAL FAMILIES IN ONE CALL (user 2026-10-25: "remove inst and add
/// multi-family install to aoex install" — what `aoex inst` offered):
/// every leading word that names a family of the fleet is a family, the
/// rest is the category; `--all` takes every installable family. They run
/// one card each, in dependency order (family-deps.yaml `require-all`:
/// what a family needs first — reversed for uninstall), and stop at the
/// first failure unless `--keep-going`. Each family's own closure is still
/// the driver's (`--install-deps`, default true).
fn estate_verb(verb: &str, args: &[&str], elapsed: bool, started: Instant) -> u8 {
    let Some(&first) = args.first() else {
        eprintln!("aoex {verb}: which family? — `aoex {verb} <family>… [category…]` (e.g. `aoex {verb} prot host`, `aoex {verb} pkmg prot`, `aoex {verb} --all`)");
        return EXIT_USAGE;
    };
    if first == "-h" || first == "--help" || first == "help" {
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
    let sel = match select_families(verb, args, &known) {
        Ok(s) => s,
        Err(m) => {
            eprintln!("aoex {verb}: {m}");
            return EXIT_USAGE;
        }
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

/// What an estate call names: its families, the category (with any driver
/// options), whether to go on after a failure.
#[derive(Debug, PartialEq)]
struct Selection {
    families: Vec<String>,
    category: Vec<String>,
    keep_going: bool,
    /// `--dry-run`: the families in their order and each one's card
    /// previewed by the engine (`AO_DRY_RUN=1`) — nothing installed
    dry_run: bool,
}

/// Leading words that name a known family (an `ao-` prefix is allowed) are
/// families; `--all` takes them all; `--keep-going` anywhere before the
/// category; the first other word starts the category. `ao` is refused (it
/// installs from its checkout), an unknown first word too.
fn select_families(verb: &str, args: &[&str], known: &[String]) -> Result<Selection, String> {
    let mut sel = Selection { families: Vec::new(), category: Vec::new(), keep_going: false, dry_run: false };
    let mut all = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        match a {
            "--all" => all = true,
            "--keep-going" => sel.keep_going = true,
            // THE DRY RUN (ao-ao docs/md/dry-run.md): `--dry-run`, `--dry-run
            // true|false`, `--dry-run=…`
            "--dry-run" | "--dry-run=true" => {
                sel.dry_run = true;
                if matches!(args.get(i + 1).copied(), Some("true" | "false")) {
                    sel.dry_run = args[i + 1] == "true";
                    i += 1;
                }
            }
            "--dry-run=false" => sel.dry_run = false,
            _ => {
                let f = a.strip_prefix("ao-").unwrap_or(a);
                if f == "ao" {
                    return Err(ao_refusal(verb));
                }
                if known.iter().any(|k| k == f) {
                    if !sel.families.iter().any(|x| x == f) {
                        sel.families.push(f.to_string());
                    }
                } else {
                    break;
                }
            }
        }
        i += 1;
    }
    sel.category = args[i..].iter().map(|s| s.to_string()).collect();
    if all {
        if !sel.families.is_empty() {
            return Err("--all takes every family — name families or --all, not both".into());
        }
        sel.families = known.to_vec();
    }
    if sel.families.is_empty() {
        let first = args.iter().find(|a| !a.starts_with("--")).copied().unwrap_or("");
        return Err(format!("`{first}` is not a family of this fleet; the families: {}", known.join(", ")));
    }
    Ok(sel)
}

/// family-deps.yaml's `require-all` per family (a line reader for the two
/// keys this needs: `- family: X` and `  require-all: [a, b]`).
fn parse_require_all(text: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut out = std::collections::BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim_end();
        if let Some(f) = l.trim_start().strip_prefix("- family:") {
            cur = Some(f.trim().to_string());
        } else if let (Some(f), Some(v)) = (cur.as_ref(), l.trim_start().strip_prefix("require-all:")) {
            let list = v.trim().trim_start_matches('[').trim_end_matches(']');
            out.insert(f.clone(), list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
        }
    }
    out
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
            .args(translate_driver_args(args))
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

/// The driver's command line: `ao translate <the caller's options>`.
fn translate_driver_args(args: &[&str]) -> Vec<String> {
    let mut v = vec!["ao".to_string(), AO_TRANSLATE.to_string()];
    v.extend(args.iter().map(|a| a.to_string()));
    v
}

/// The refusal of `aoex <verb> ao`.
fn ao_refusal(verb: &str) -> String {
    format!(
        "the platform family is installed from its checkout: `scripts/aoex.sh {verb} ao` \
         (`aoex {verb} <family>` is for the other families; aoex itself is part of ao)"
    )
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
        self.repos.with_file_name("specs").join("deploy").join("family-deps.yaml")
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
        let repos = family_dir(base, *fleet, "ao").join("REPOS.toml");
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
/// that is neither retired nor embedded (an embedded substrate is compiled
/// into others and never installed) nor fleet tooling (`fleet-tooling =
/// true`, 2026-10-31: ghub-mirr, the GitHub mirror — outside the classes, no
/// family), and not ao itself (the platform family, installed from its
/// checkout).
fn known_families(repos: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(repos).unwrap_or_default();
    parse_families(&text)
}

/// The family of a REPOS.toml table header: `[repo.<id>]` or the older
/// `[repo.ao-<id>]` (the `ao-` stripped only when present).
fn repo_key(header: &str) -> Option<&str> {
    let k = header.trim().strip_prefix("[repo.")?.strip_suffix(']')?;
    Some(k.strip_prefix("ao-").unwrap_or(k))
}

fn parse_families(text: &str) -> Vec<String> {
    fn flush(cur: &mut Option<(String, bool)>, out: &mut Vec<String>) {
        if let Some((f, excluded)) = cur.take() {
            if !excluded && f != "ao" {
                out.push(f);
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur: Option<(String, bool)> = None; // (family, excluded)
    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if l.starts_with('[') {
            flush(&mut cur, &mut out);
            cur = repo_key(l).map(|f| (f.trim().to_string(), false));
            continue;
        }
        let Some((_, excluded)) = cur.as_mut() else { continue };
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if (k == "retired" && v == "true")
            || (k == "fleet-tooling" && v == "true")
            || (k == "position" && v.contains("\"embedded\""))
        {
            *excluded = true;
        }
    }
    flush(&mut cur, &mut out);
    out.sort();
    out.dedup();
    out
}

fn print_estate_help(verb: &str) {
    println!("usage: aoex {verb} <family>… [category…] | aoex {verb} --all [category…]   [--keep-going] [--dry-run]");
    println!("  --dry-run: the families in their order, and each one's card previewed by the workflow engine — nothing installed");
    println!();
    println!("  Runs the sdlc family's `{verb}` card (specs/run/wf/base/{verb}.yaml) through the");
    println!("  workflow engine with FAMILY=<family>: the card calls the family's deploy driver");
    println!("  (`scripts/aoex.sh <family> {verb} <category…>`). The category (and any driver");
    println!("  options after it) default to `host`. The run is recorded like every engine run.");
    println!();
    println!();
    println!("  Several families run one card each, in dependency order (family-deps.yaml;");
    println!("  reversed for uninstall), and stop at the first failure unless --keep-going;");
    println!("  --all takes every installable family. Each family still brings its own");
    println!("  closure (the driver's --install-deps, default true).");
    println!();
    println!("  `aoex {verb} ao` is refused: {}", ao_refusal(verb));
}

#[cfg(test)]
mod estate_tests {
    use super::{dependency_order, estate_engine_args, parse_families, parse_require_all, select_families, ESTATE_VERBS, INSTALL_WORDS};

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn leading_families_then_the_category() {
        let known = v(&["pkmg", "prot", "wfen"]);
        let s = select_families("install", &["prot", "ao-pkmg", "host", "all"], &known).unwrap();
        assert_eq!((s.families, s.category, s.keep_going), (v(&["prot", "pkmg"]), v(&["host", "all"]), false));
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

    #[test]
    fn update_takes_families_a_category_and_the_dry_run_switch() {
        let known = v(&["pkmg", "prot"]);
        let s = select_families("update", &["prot", "ao-pkmg", "host", "all"], &known).unwrap();
        assert_eq!((s.families, s.category, s.dry_run), (v(&["prot", "pkmg"]), v(&["host", "all"]), false));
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
        let known = v(&["pkmg", "prot"]);
        let s = select_families("verify", &["--keep-going", "prot", "pkmg"], &known).unwrap();
        assert_eq!((s.families, s.keep_going, s.category.is_empty()), (v(&["prot", "pkmg"]), true, true));
        // a family named twice is verified once
        assert_eq!(select_families("verify", &["prot", "ao-prot"], &known).unwrap().families, v(&["prot"]));
        assert!(select_families("verify", &["ao", "host"], &known).unwrap_err().contains("`scripts/aoex.sh verify ao`"));
        assert!(select_families("verify", &["nosuch"], &known).unwrap_err().contains("`nosuch` is not a family of this fleet; the families: pkmg, prot"));
        assert_eq!(super::card_owners("verify"), ["sdlc"], "the verify card is sdlc's");
        // verify is the same order as install: dependencies first
        let deps = parse_require_all("families:\n- family: prot\n  require-all: [ao, pkmg, prot]\n");
        assert_eq!(dependency_order(&v(&["prot", "pkmg"]), &deps, false), v(&["pkmg", "prot"]));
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
        let deps = parse_require_all("families:\n- family: prot\n  require-all: [ao, pkmg, prot, wfen]\n- family: pkmg\n  require-all: [ao, pkmg, wfen]\n- family: wfen\n  require-all: [ao, wfen]\n");
        assert_eq!(deps["prot"], v(&["ao", "pkmg", "prot", "wfen"]));
        let sel = v(&["prot", "pkmg", "wfen"]);
        assert_eq!(dependency_order(&sel, &deps, false), v(&["wfen", "pkmg", "prot"]));
        assert_eq!(dependency_order(&sel, &deps, true), v(&["prot", "pkmg", "wfen"]));
        assert_eq!(dependency_order(&v(&["prot", "x"]), &deps, false), v(&["prot", "x"]), "unknown keeps its place");
    }

    #[test]
    fn the_registry_names_the_installable_families() {
        let t = "# head\n[repo.ao-base]\nposition = [\"embedded\"]\n\n[repo.ao-gone]\nretired = true\n\
                 [repo.ao-ao]\noffering = \"product\"\n[repo.ao-prot]\noffering = \"product\" # x\n\
                 [repo.ao-pkmg]\nposition = [\"product\"]\n[other]\nretired = true\n\
                 [repo.ao-ghub-mirr]\nfleet-tooling = true\n[repo.ao-parq]\noffering = \"utility\"\n\
                 [repo.ao]\noffering = \"product\"\n[repo.snap]\noffering = \"product\"\n";
        // fleet tooling is no family; a utility is installable like any other;
        // a bare key (`[repo.snap]`) reads like the `ao-` one
        assert_eq!(parse_families(t), ["parq", "pkmg", "prot", "snap"]);
    }

    #[test]
    fn translate_goes_to_the_ao_driver() {
        let ao = super::AoPlane { repos: "/a/ao/REPOS.toml".into(), card: "/a/ao/specs/run/wf/base/translate.yaml".into() };
        assert_eq!(super::translate_driver(&ao), std::path::PathBuf::from("/a/ao/scripts/aoex.sh"));
        assert_eq!(super::translate_driver_args(&["--estimate", "--set", "all"]), ["ao", "translate", "--estimate", "--set", "all"]);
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
        if let Ok(t) = std::fs::read_to_string(super::checkout_dir(&fleet, "ao").join("REPOS.toml")) {
            for l in t.lines() {
                if let Some(fam) = super::repo_key(l) {
                    assert!(!INSTALL_WORDS.contains(&fam), "REPOS.toml: family {fam} equals an install word");
                }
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
        if let Ok(t) = std::fs::read_to_string(super::checkout_dir(&fleet, "ao").join("REPOS.toml")) {
            for l in t.lines() {
                if let Some(fam) = super::repo_key(l) {
                    assert!(!ESTATE_VERBS.contains(&fam), "REPOS.toml: family {fam} equals an estate verb");
                }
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
             form (e.g. `aoex {verb} --package pkmg`) — or name the \
             family as the command word: `aoex pkmg {verb} …`"
        );
        return EXIT_USAGE;
    };
    // Accept the repo spelling (`ao-pkmg`) as well as the family code.
    let family = package.strip_prefix("ao-").unwrap_or(package);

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
        Some(other) => {
            eprintln!(
                "aoex: unknown command: {} {other}\n\
                 usage: aoex list plugins | aoex plugin path <n>",
                args[0]
            );
            EXIT_USAGE
        }
    }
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

/// The DESCRIPTION of the four estate verbs' man pages.
const ESTATE_MAN: &str = "Estate verb: run the sdlc family's card of this name\n\
     (specs/run/wf/base/<verb>.yaml) through the workflow engine\n\
     (aoex wfen workflow run \\-\\-file <card>) with FAMILY=<family>;\n\
     the card calls the family's deploy driver, scripts/aoex.sh\n\
     <family> <verb> <category...>. The category and any driver\n\
     options after it default to host. The run is recorded like every\n\
     engine run. The family must be one of the fleet registry\n\
     (REPOS.toml); `ao` is refused \\(em the platform family is\n\
     installed from its checkout: `scripts/aoex.sh <verb> ao`.\n\
     Several families (every leading word that names one) or \\-\\-all\n\
     run one card each, in dependency order (family\\-deps.yaml;\n\
     reversed for uninstall), stopping at the first failure unless\n\
     \\-\\-keep\\-going; each family still brings its own closure.";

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
         aoex [\\-e|\\-\\-elapsed] <family> [args...]\n\
         aoex list plugins\n\
         aoex plugin path <name>\n\
         aoex gen\\-specs\\-cli \\-\\-package <family>\n\
         aoex gen\\-man \\-\\-package <family> [\\-\\-out <dir>]\n\
         aoex keygen \\-\\-package <family> [args]\n\
         aoex <family> prvd [args...]\n\
         aoex install|uninstall|update|verify <family>... | --all [category...]\n\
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
         The ESTATE verbs install, uninstall, update and verify run the\n\
         sdlc family's card of that name through the workflow engine with\n\
         FAMILY=<family>; `aoex install ao` is refused \\(em the platform\n\
         family is installed from its checkout: `scripts/aoex.sh install ao`.\n\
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
    let verbs: [(&str, &str, &str); 10] = [
        (
            "list",
            "aoex list plugins",
            "Introspect the plugin resolution: `list plugins` enumerates\n\
             every discoverable family executor (aoex\\-<family>) with\n\
             its path (`plugin list` is the other order).",
        ),
        (
            "plugin",
            "aoex plugin path <name>",
            "Introspect the plugin resolution: `path` prints where one\n\
             family resolves to.",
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
            "aoex install <family>... | --all [category...] [--keep-going] [--dry-run]",
            ESTATE_MAN,
        ),
        (
            "uninstall",
            "aoex uninstall <family>... | --all [category...] [--keep-going] [--dry-run]",
            ESTATE_MAN,
        ),
        (
            "update",
            "aoex update <family>... | --all [category...] [--keep-going] [--dry-run]",
            ESTATE_MAN,
        ),
        (
            "verify",
            "aoex verify <family>... | --all [category...] [--keep-going] [--dry-run]",
            ESTATE_MAN,
        ),
        (
            "translate",
            "aoex translate [--kind messages|gui|docs|all] [--family F] [--page STEM]\n\
             \x20              [--lang CODE,...|--set NAME] [--engine claude|deepl]\n\
             \x20              [--estimate|--dry-run|--yes] [--budget-chars N] [--out-dir auto|checkout|overlay|DIR]\n\
             \x20              [--rules [--rule NAME]] [--status] [--review]\n\
             aoex translate --patent <family|general> --office de|ep|us [--estimate|--dry-run|--yes]",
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
             approved. Patents only with \\-\\-patent, never in all.",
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
    for (verb, synopsis, desc) in verbs {
        let title = format!("AOEX-{}", verb.to_uppercase());
        let kind = if ESTATE_VERBS.contains(&verb) {
            "aoex estate verb"
        } else if verb == AO_TRANSLATE {
            "the ao family's command"
        } else {
            "aoex general command"
        };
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
    println!("    aoex [-e|--elapsed] <plugin> [plugin-args...]");
    println!("    aoex list plugins");
    println!("    aoex plugin path <n>");
    println!("    aoex gen-specs-cli --package <family>   (general: the family's spec)");
    println!("    aoex gen-man --package <family>         (general: the family's man pages)");
    println!("    aoex keygen --package <family> [args]   (general: a signing keypair)");
    println!("    aoex <family> <general-cmd> [args]      (family-scoped spelling of the same)");
    println!("    aoex <family> prvd [args]               (= aoex prvd <family> [args]: the family's providers)");
    println!("    aoex install <family>… [category…]      (estate: the sdlc card `install` per family, dependency order; --all; default host)");
    println!("    aoex uninstall <family> [category…]     (estate: the sdlc card `uninstall`)");
    println!("    aoex update <family> [category…]        (estate: the sdlc card `update`)");
    println!("    aoex verify <family> [category…]        (estate: the sdlc card `verify`)");
    println!("                                            (not ao itself: `scripts/aoex.sh install ao` in its checkout)");
    println!("    aoex families available [--class C] [--purpose W]   (what can be installed, by class and purpose; installed; closure <f>)");
    println!("    aoex licence show|verify [<file>]|install <file>|keys   (the edition's licence)");
    println!("    aoex translate [options]                (ao: ALL translation work — --kind messages|gui|docs|all, --lang/--set,");
    println!("                                            --estimate|--dry-run|--yes, --rules, --status; a --yes run is recorded)");
    println!("    aoex --version");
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
                    }
                ],
                "subcommands": ["list", "plugin", "install", "uninstall", "update", "verify"]
            },
            "install": estate_json("install"),
            "uninstall": estate_json("uninstall"),
            "update": estate_json("update"),
            "verify": estate_json("verify"),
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
            "plugin": {
                "path": ["plugin"],
                "description": "Introspect installed plugins.",
                "flags": [],
                "subcommands": ["path"]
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
    serde_json::json!({
        "path": [verb],
        "description": format!(
            "Run the sdlc family's `{verb}` card through the workflow engine for <family> \
             (positional; then the category, default host). `ao` is refused: {}",
            ao_refusal(verb)
        ),
        "flags": [],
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
    if let Some(h) = std::env::var_os("AO_HOME").filter(|h| !h.is_empty()) {
        bases.push((PathBuf::from(h), false));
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
    if fleet || base.join("op/ao/REPOS.toml").is_file() {
        checkout_dir(base, fam)
    } else {
        base.join(fam)
    }
}

/// The fleet root a directory stands for: a side directory of the layout
/// (op/, cl/, in/ with an op/ beside it) or a checkout inside one stands for
/// the directory above it; any other directory (a flat fleet) is the root
/// itself, returned as given.
fn fleet_root(dir: &std::path::Path) -> std::path::PathBuf {
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let side = |d: &std::path::Path| {
        d.file_name().and_then(|n| n.to_str()).is_some_and(|n| matches!(n, "op" | "cl" | "in"))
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
/// REPOS.toml's `dir` (`op/<x>`, `cl/<x>`, `in/<x>`), else the first of
/// op/<x>, cl/<x>, in/<x>, <x> that exists (a flat fleet); nothing there →
/// op/<x> on a layout fleet, else <x>.
fn checkout_dir(fleet: &std::path::Path, fam: &str) -> std::path::PathBuf {
    let bare = fam.strip_prefix("ao-").unwrap_or(fam);
    if let Some(d) = repos_toml_dir(fleet, bare).map(|d| fleet.join(d)).filter(|d| d.is_dir()) {
        return d;
    }
    let found = ["op", "cl", "in"].iter().map(|s| fleet.join(s).join(bare)).chain([fleet.join(bare), fleet.join(fam)]).find(|d| d.is_dir());
    found.unwrap_or_else(|| if fleet.join("op").is_dir() { fleet.join("op").join(bare) } else { fleet.join(bare) })
}

/// `dir = "…"` of REPOS.toml's `[repo.<fam>]` table — REPOS.toml at
/// <fleet>/op/ao, else <fleet>/ao (a flat fleet).
fn repos_toml_dir(fleet: &std::path::Path, fam: &str) -> Option<String> {
    let text = std::fs::read_to_string(fleet.join("op/ao/REPOS.toml")).or_else(|_| std::fs::read_to_string(fleet.join("ao/REPOS.toml"))).ok()?;
    let mut here = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            here = repo_key(t) == Some(fam);
        } else if here {
            if let Some(v) = t.strip_prefix("dir").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                return v.trim().strip_prefix('"').and_then(|v| v.split('"').next()).map(str::to_string);
            }
        }
    }
    None
}

/// Every checkout of a fleet with its family: the directories under op/,
/// cl/, in/ and the root itself, symlinks skipped (a compatibility link is
/// no second checkout), the first per family (a split family's open one).
#[cfg(test)]
fn fleet_checkouts(fleet: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, std::path::PathBuf)> = Vec::new();
    for d in ["op", "cl", "in", ""].iter().map(|s| fleet.join(s)) {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut es: Vec<_> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let name = e.file_name().to_string_lossy().to_string();
            let fam = name.strip_prefix("ao-").unwrap_or(&name).to_string();
            if !matches!(fam.as_str(), "op" | "cl" | "in") && !out.iter().any(|(f, _)| *f == fam) {
                out.push((fam, e.path()));
            }
        }
    }
    out
}

/// The suites of the registry and their direct members, in registry order.
fn parse_suites(text: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut suites: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut members: Vec<(String, String)> = Vec::new();
    let mut cur: Option<String> = None;
    let val = |l: &str, key: &str| -> Option<String> {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    };
    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if l.starts_with('[') {
            cur = repo_key(l).map(str::to_string);
            continue;
        }
        let Some(f) = &cur else { continue };
        if val(l, "offering").as_deref() == Some("suite") {
            suites.entry(f.clone()).or_default();
        }
        if let Some(s) = val(l, "suite").filter(|s| !s.is_empty()) {
            members.push((s, f.clone()));
        }
    }
    for (s, m) in members {
        if let Some(v) = suites.get_mut(&s) {
            if !v.contains(&m) {
                v.push(m);
            }
        }
    }
    suites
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

/// THE BENCHMARKS IN A SUITE (ao-clap command_spec::bench): `run benchmark`
/// and `list benchmarks` are the router's words of every family, in either
/// order and number — never a member's `run` or `list`. They are the
/// suite's own where it has a command of its own (its `specs/bench`), else
/// refused, naming the products. `None`: not a benchmark call.
fn suite_bench_route(suite: &str, w: &str, n: &str, members: &[(String, Vec<String>)], own: bool) -> Option<SuiteRoute> {
    const VERBS: [&str; 2] = ["run", "list"];
    const OBJECTS: [&str; 2] = ["benchmark", "benchmarks"];
    let (verb, object) = if VERBS.contains(&w) { (w, n) } else { (n, w) };
    if !VERBS.contains(&verb) || !OBJECTS.contains(&object) {
        return None;
    }
    if own {
        return Some(SuiteRoute::Own);
    }
    let verb = format!("{verb} {}", if verb == "run" { "benchmark" } else { "benchmarks" });
    Some(SuiteRoute::Refuse(format!(
        "aoex {suite} {w} {n}: the benchmarks are each product's — name the product: {}",
        members.iter().map(|(m, _)| format!("`aoex {suite} {m} {verb}`")).collect::<Vec<_>>().join(" or ")
    )))
}

/// THE SUITE'S PRODUCTS (user 2026-11-21: "all suites must have a gui where
/// you can see its products"): `list products` (in either order, singular or
/// plural) is the router's word of every suite — never a member's `list` —
/// and is answered by the GUI daemon's one derivation, the rows the suite's
/// Products view shows: `aoex fgui list products --suite <suite> …`.
/// `None`: not that call.
fn suite_products_route(suite: &str, w: &str, n: &str, rest: &[&str]) -> Option<Vec<String>> {
    const OBJECTS: [&str; 2] = ["products", "product"];
    let call = (w == "list" && OBJECTS.contains(&n)) || (OBJECTS.contains(&w) && n == "list");
    call.then(|| ["fgui", "list", "products", "--suite", suite].iter().map(|s| s.to_string()).chain(rest.iter().map(|s| s.to_string())).collect())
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
/// `Err(code)` = said and done (the list printed, or refused).
fn suite_dispatch(env: &Env, args: &[&str]) -> Result<Option<Vec<String>>, u8> {
    let name = args[0];
    let bases = registry_bases();
    let Some(text) = bases.iter().find_map(|(b, fleet)| std::fs::read_to_string(family_dir(b, *fleet, "ao").join("REPOS.toml")).ok()) else {
        return Ok(None);
    };
    let suites = parse_suites(&text);
    if !suites.contains_key(name) {
        return Ok(None);
    }
    let verbs = |fam: &str| -> Vec<String> {
        bases
            .iter()
            .find_map(|(b, fleet)| std::fs::read_to_string(family_dir(b, *fleet, fam).join("specs/run/cli/cli.yaml")).ok())
            .map(|t| spec_verbs(&t))
            .unwrap_or_default()
    };
    let mut nested = Vec::new();
    let members = suite_products(name, &suites, &verbs, &mut Vec::new(), &mut nested);
    let own_verbs = resolve(env, name).map(|_| verbs(name));
    // TWO SYNTAX ORDERS: the first two words name a member's command, in
    // either order — unless the first word is a member, a nested suite or the
    // suite's own command
    let first = args.get(1).copied().unwrap_or("");
    let named = members.iter().any(|(m, _)| m == first) || nested.iter().any(|n| n == first) || own_verbs.as_deref().is_some_and(|v| v.iter().any(|x| x == first));
    // the products: the router's words of every suite (the GUI daemon
    // answers), a suite with a command of its own included — unless the
    // first word names a product or a nested suite
    let product_named = members.iter().any(|(m, _)| m == first) || nested.iter().any(|n| n == first);
    if let Some(call) = args.get(2).filter(|_| !product_named).and_then(|next| suite_products_route(name, first, next, &args[3..])) {
        return Ok(Some(call));
    }
    // the benchmarks: the router's words, never a member's `run` or `list`
    let bench = args.get(2).filter(|_| !named).and_then(|next| suite_bench_route(name, first, next, &members, own_verbs.is_some()));
    let pair = match (named, args.get(2)) {
        _ if bench.is_some() => bench,
        (false, Some(next)) => {
            let pairs: Vec<(String, Vec<(String, String)>)> = members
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
    match pair.unwrap_or_else(|| suite_route(name, args.get(1).copied(), &members, &nested, own_verbs.as_deref())) {
        SuiteRoute::Own => Ok(None),
        SuiteRoute::Member { member, keep_word } => {
            let rest = if keep_word { &args[1..] } else { &args[2..] };
            Ok(Some(std::iter::once(member).chain(rest.iter().map(|s| s.to_string())).collect()))
        }
        SuiteRoute::List => {
            println!("{name} — a suite: the merged commands of its products ({})", members.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>().join(", "));
            // the suite's own word: its products (the GUI daemon's listing)
            println!("  {:<16} the suite's products — `aoex {name} list products`", "list products");
            let mut all: Vec<(&str, &str)> = members.iter().flat_map(|(m, v)| v.iter().map(move |x| (x.as_str(), m.as_str()))).collect();
            all.sort();
            for (v, m) in &all {
                let shared = all.iter().filter(|(x, _)| x == v).count() > 1;
                println!("  {v:<16} {m}{}", if shared { "   (also another product's: `aoex <suite> <product> <command>`)" } else { "" });
            }
            Err(0)
        }
        SuiteRoute::Refuse(m) => {
            eprintln!("{m}");
            Err(EXIT_USAGE)
        }
    }
}

#[cfg(test)]
mod suite_tests {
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

    /// TWO SYNTAX ORDERS IN A SUITE: the two words decide the member, in
    /// either order (vvft verb first, vcft object first).
    #[test]
    fn a_suites_products_are_the_gui_daemons_listing() {
        let call = |w: &str, n: &str, rest: &[&str]| suite_products_route("obss", w, n, rest);
        let want: Vec<String> = ["fgui", "list", "products", "--suite", "obss", "--json"].iter().map(|s| s.to_string()).collect();
        assert_eq!(call("list", "products", &["--json"]), Some(want.clone()));
        assert_eq!(call("products", "list", &["--json"]), Some(want));
        assert_eq!(call("list", "product", &[]).map(|v| v.len()), Some(5));
        // anything else stays the members' (a product's `list`, the benchmarks)
        assert_eq!(call("list", "benchmarks", &[]), None);
        assert_eq!(call("list", "daemons", &[]), None);
    }

    #[test]
    fn a_suites_benchmarks_are_its_own_or_a_products() {
        let ms = m(&[("lens", &["list", "run"]), ("moni", &["check"])]);
        // never a member's `run` or `list`: the suite's own command
        assert_eq!(suite_bench_route("obsv", "run", "benchmark", &ms, true), Some(SuiteRoute::Own));
        assert_eq!(suite_bench_route("obsv", "benchmarks", "list", &ms, true), Some(SuiteRoute::Own));
        // no command of its own: refused, the products named
        let Some(SuiteRoute::Refuse(why)) = suite_bench_route("obsv", "benchmark", "run", &ms, false) else { panic!() };
        assert!(why.contains("`aoex obsv lens run benchmark`") && why.contains("`aoex obsv moni run benchmark`"), "{why}");
        // anything else: not a benchmark call
        assert_eq!(suite_bench_route("obsv", "run", "backup", &ms, false), None);
        assert_eq!(suite_bench_route("obsv", "list", "results", &ms, false), None);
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
