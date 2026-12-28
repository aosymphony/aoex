//! `aoex completion <shell>` and the hidden `aoex __complete <words…>` —
//! SHELL TAB COMPLETION for bash, zsh, fish and PowerShell (gap A11).
//!
//! The scripts are thin: each hands the words typed after `aoex` (the last
//! one the word being completed, maybe empty) to `aoex __complete`, which
//! prints one candidate per line. The candidates come from:
//!
//! * the first word: aoex's own commands and every family the dispatcher
//!   resolves or knows by name;
//! * aoex's own commands: their fixed words (`list plugins`, `plugin path`,
//!   `completion bash|zsh|fish|powershell`, …);
//! * a family: its own command line read from the binary's hidden
//!   `gen-specs-cli` (the same seam `--ask` reads), CACHED per binary version
//!   under `$AO_HOME/cache/completion/` (key: the binary's size and mtime) —
//!   the command words, then the flags, a flag's enumeration after the flag.
//!
//! Completion never runs a family command and never asks anything; a family
//! that does not describe itself completes nothing (the shell falls back to
//! file names).

use std::path::{Path, PathBuf};

use serde_yaml::Value;

/// the shells a script is written for
pub const SHELLS: &[&str] = &["bash", "zsh", "fish", "powershell"];

/// aoex's own first words (beside the families)
pub const OWN_WORDS: &[&str] = &[
    "list", "plugin", "completion", "context", "alias", "gen-specs-cli", "gen-man", "keygen", "install", "uninstall", "update", "verify", "rebuild",
    "build", "families", "licence", "translate", "help", "--help", "--version", "--ask", "--elapsed", "--query",
];

/// THE SCRIPT for one shell, or None for a shell not supported
pub fn script(shell: &str) -> Option<&'static str> {
    Some(match shell {
        "bash" => BASH,
        "zsh" => ZSH,
        "fish" => FISH,
        "powershell" | "pwsh" => POWERSHELL,
        _ => return None,
    })
}

const BASH: &str = r#"# aoex completion for bash — `source <(aoex completion bash)` or put into
# /etc/bash_completion.d/aoex
_aoex() {
    local IFS=$'\n'
    COMPREPLY=($(aoex __complete "${COMP_WORDS[@]:1:COMP_CWORD}" 2>/dev/null))
}
complete -o default -F _aoex aoex
"#;

const ZSH: &str = r#"#compdef aoex
# aoex completion for zsh — `source <(aoex completion zsh)` or save as _aoex in $fpath
_aoex() {
    local -a c
    c=("${(@f)$(aoex __complete "${(@)words[2,CURRENT]}" 2>/dev/null)}")
    compadd -a c
}
compdef _aoex aoex
"#;

const FISH: &str = r#"# aoex completion for fish — `aoex completion fish > ~/.config/fish/completions/aoex.fish`
complete -c aoex -f -a '(aoex __complete (commandline -opc)[2..-1] (commandline -ct) 2>/dev/null)'
"#;

const POWERSHELL: &str = r#"# aoex completion for PowerShell — `aoex completion powershell | Out-String | Invoke-Expression`
Register-ArgumentCompleter -Native -CommandName aoex, aoex.exe -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $w = @($commandAst.CommandElements | Select-Object -Skip 1 | ForEach-Object { $_.ToString() })
    if ($wordToComplete -eq '') { $w += '""' }
    aoex __complete @w 2>$null | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }
}
"#;

/// THE CANDIDATES for the words typed after `aoex` (the last one being
/// completed). `families` are the names the dispatcher knows; `spec_of`
/// gives a family's command line (None: it does not describe itself).
pub fn candidates(words: &[&str], families: &[String], spec_of: &dyn Fn(&str) -> Option<Value>) -> Vec<String> {
    let (cur, before) = match words.split_last() {
        Some((c, b)) => (*c, b),
        None => ("", &[][..]),
    };
    // the dispatcher's leading flags are no words of the command
    let mut lead = 0;
    while lead < before.len() {
        match before[lead] {
            "--ask" | "-e" | "--elapsed" => lead += 1,
            "--query" => lead += 2,
            w if w.starts_with("--query=") => lead += 1,
            _ => break,
        }
    }
    if lead > before.len() {
        return Vec::new(); // the value of --query is being typed
    }
    let before: Vec<&str> = before[lead..].to_vec();
    let all: Vec<String> = match before.first().copied() {
        None => {
            let mut v: Vec<String> = OWN_WORDS.iter().map(|s| s.to_string()).collect();
            v.extend(families.iter().cloned());
            v
        }
        Some("completion") if before.len() == 1 => SHELLS.iter().map(|s| s.to_string()).collect(),
        Some("list") if before.len() == 1 => vec!["plugins".into()],
        Some("families") if before.len() == 1 => vec!["search".into(), "available".into(), "installed".into(), "closure".into()],
        Some("families") if before.get(1) == Some(&"search") && before.last() == Some(&"--class") => ["suite", "product", "substrate", "commons", "utility"].iter().map(|s| s.to_string()).collect(),
        Some("alias" | "aliases") if before.len() == 1 => ["list", "set", "delete"].iter().map(|s| s.to_string()).collect(),
        Some("alias" | "aliases") if before.len() == 3 && before[1] == "set" => vec!["--command".into(), "--dry-run".into()],
        Some("context" | "contexts") if before.len() == 1 => ["list", "show", "use", "add", "remove"].iter().map(|s| s.to_string()).collect(),
        Some("context" | "contexts") if before.len() == 2 && matches!(before[1], "show" | "use" | "remove") => {
            let env = |k: &str| std::env::var(k).ok();
            let mut v = super::context::dir(&env).map(|d| super::context::names(&d)).unwrap_or_default();
            if before[1] == "use" {
                v.push("none".into());
            }
            v
        }
        Some("context" | "contexts") if before.get(1) == Some(&"add") && before.len() >= 3 && !before.last().is_some_and(|w| w.starts_with("--")) => {
            ["--home", "--data", "--session-file", "--fleet-root", "--dry-run"].iter().map(|s| s.to_string()).collect()
        }
        Some("plugin" | "plugins") if before.len() == 1 => vec!["list".into(), "path".into(), "verify".into(), "record".into()],
        Some("plugin" | "plugins") if before.len() == 2 && before[1] == "path" => families.to_vec(),
        Some("plugin" | "plugins") if before.last() == Some(&"--family") => families.to_vec(),
        Some("plugin" | "plugins") if matches!(before.last().copied(), Some("--strict" | "--dry-run")) => vec!["true".into(), "false".into()],
        Some("plugin" | "plugins") if before.get(1) == Some(&"verify") => vec!["--family".into(), "--strict".into()],
        Some("plugin" | "plugins") if before.get(1) == Some(&"record") => vec!["--family".into(), "--dry-run".into()],
        Some("gen-specs-cli" | "gen-man" | "keygen") if before.last() == Some(&"--package") => families.to_vec(),
        Some("install" | "uninstall" | "update" | "verify" | "rebuild" | "build") => match before.last().copied() {
            Some("--family") => families.to_vec(),
            Some("--category") => ["host", "docker", "podman", "k8s", "helm", "operator", "systemd"].iter().map(|s| s.to_string()).collect(),
            Some("--all" | "--keep-going" | "--dry-run") => vec!["true".into(), "false".into()],
            _ => {
                let mut v: Vec<String> = ["--family", "--category", "--component", "--all", "--keep-going", "--dry-run"].iter().map(|s| s.to_string()).collect();
                // the family by its word, where `aoex <command> <family>` is a full form
                if before.len() == 1 {
                    v.extend(families.iter().filter(|f| super::both_orders(before[0], f)).cloned());
                }
                v
            }
        },
        Some(fam) if families.iter().any(|f| f == fam) => match spec_of(fam) {
            Some(spec) => family_candidates(&spec, &before[1..]),
            None => Vec::new(),
        },
        Some(_) => Vec::new(),
    };
    let mut out: Vec<String> = all.into_iter().filter(|c| c.starts_with(cur)).collect();
    out.sort();
    out.dedup();
    out
}

/// a family's candidates after its name: its command words, then — at a
/// command — its flags, and a flag's enumeration right after the flag
fn family_candidates(spec: &Value, words: &[&str]) -> Vec<String> {
    let mut node = spec;
    for w in words.iter().take_while(|w| !w.starts_with('-')) {
        match node.get("commands").and_then(|c| c.get(*w)) {
            Some(n) => node = n,
            None => break,
        }
    }
    // the value of a flag just typed: its choices, nothing else
    if let Some(flag) = words.last().and_then(|w| w.strip_prefix("--")) {
        if let Some(p) = node.get("parameters").and_then(|p| p.get(flag)) {
            return p
                .get("possible_values")
                .and_then(|v| v.as_sequence())
                .map(|q| q.iter().filter_map(|x| x.as_str().map(str::to_string).or_else(|| x.as_bool().map(|b| b.to_string()))).collect())
                .unwrap_or_default();
        }
    }
    let mut v: Vec<String> = node
        .get("commands")
        .and_then(|c| c.as_mapping())
        .map(|m| m.keys().filter_map(|k| k.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if let Some(m) = node.get("parameters").and_then(|p| p.as_mapping()) {
        v.extend(m.keys().filter_map(|k| k.as_str().map(|n| format!("--{n}"))));
    }
    v
}

/// WHERE A FAMILY'S SPEC IS CACHED: one file per binary version (its size
/// and modification time), under `$AO_HOME/cache/completion`; None without
/// an AO_HOME (then the spec is read each time).
pub fn cache_file(home: Option<&Path>, family: &str, bin: &Path) -> Option<PathBuf> {
    let m = std::fs::metadata(bin).ok()?;
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(home?.join("cache").join("completion").join(format!("{family}-{}-{mtime}.yaml", m.len())))
}

/// the spec a cache file holds
fn cached(file: &Path) -> Option<Value> {
    std::fs::read_to_string(file).ok().and_then(|t| serde_yaml::from_str(&t).ok())
}

/// the family's spec, from the cache or the binary, NOTHING WRITTEN: for a
/// call that asks for help (`--help` changes nothing in the estate)
pub fn spec_unwritten(home: Option<&Path>, family: &str, bin: &Path, read: &dyn Fn(&Path) -> Option<Value>) -> Option<Value> {
    cache_file(home, family, bin).as_deref().and_then(cached).or_else(|| read(bin))
}

/// the family's spec, from the cache or the binary (written to the cache,
/// older versions of the same family removed)
pub fn spec_cached(home: Option<&Path>, family: &str, bin: &Path, read: &dyn Fn(&Path) -> Option<Value>) -> Option<Value> {
    let file = cache_file(home, family, bin);
    if let Some(v) = file.as_deref().and_then(cached) {
        return Some(v);
    }
    let spec = read(bin)?;
    if let Some(f) = &file {
        if let Some(dir) = f.parent() {
            if std::fs::create_dir_all(dir).is_ok() {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().into_owned();
                        if n.strip_prefix(&format!("{family}-")).is_some_and(|r| r.split('-').count() == 2) {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
                if let Ok(t) = serde_yaml::to_string(&spec) {
                    let tmp = f.with_extension(format!("tmp{}", std::process::id()));
                    if std::fs::write(&tmp, t).is_ok() {
                        let _ = std::fs::rename(&tmp, f);
                    }
                }
            }
        }
    }
    Some(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Value {
        serde_yaml::from_str(
            "family: demo\ncommands:\n  add:\n    commands:\n      account:\n        parameters:\n          user: {required: true}\n          kind: {possible_values: [person, robot]}\n  list:\n    commands:\n      accounts: {}\n",
        )
        .unwrap()
    }
    fn fams() -> Vec<String> {
        vec!["demo".into(), "prot".into()]
    }
    fn c(words: &[&str]) -> Vec<String> {
        candidates(words, &fams(), &|f| (f == "demo").then(spec))
    }

    #[test]
    fn the_first_word_completes_own_commands_and_families() {
        assert_eq!(c(&["pr"]), ["prot"]);
        assert!(c(&[""]).contains(&"completion".to_string()));
        assert!(c(&[""]).contains(&"demo".to_string()));
        assert_eq!(c(&["--ask", "de"]), ["demo"], "the leading flags are skipped");
    }

    #[test]
    fn a_family_completes_from_its_spec() {
        assert_eq!(c(&["demo", ""]), ["add", "list"]);
        assert_eq!(c(&["demo", "add", ""]), ["account"]);
        assert_eq!(c(&["demo", "add", "account", "--"]), ["--kind", "--user"]);
        assert_eq!(c(&["demo", "add", "account", "--kind", ""]), ["person", "robot"]);
        assert_eq!(c(&["demo", "add", "account", "--kind", "r"]), ["robot"]);
        assert!(c(&["prot", ""]).is_empty(), "a family without a spec completes nothing");
        assert!(c(&["nosuch", ""]).is_empty());
    }

    #[test]
    fn own_commands_complete_their_words() {
        let mut shells: Vec<&str> = SHELLS.to_vec();
        shells.sort();
        assert_eq!(c(&["completion", ""]), shells, "the candidates are sorted");
        assert_eq!(c(&["list", ""]), ["plugins"]);
        assert_eq!(c(&["plugin", "path", "d"]), ["demo"]);
        assert_eq!(c(&["install", "--family", "p"]), ["prot"]);
        assert!(c(&["install", "--"]).contains(&"--family".to_string()));
        // the family by its word, where both orders are one command
        assert_eq!(c(&["install", "p"]), ["prot"]);
        assert_eq!(c(&["uninstall", "d"]), ["demo"]);
        assert!(c(&["update", "p"]).is_empty());
        assert!(c(&["install", "prot", "d"]).is_empty(), "one family");
    }

    #[test]
    fn completion_writes_a_script_per_shell_calling_the_hidden_command() {
        for s in SHELLS {
            assert!(script(s).unwrap().contains("aoex __complete"), "{s}");
        }
        assert!(script("tcsh").is_none());
    }

    #[test]
    fn the_spec_is_cached_per_binary_version() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("aoex-demo");
        std::fs::write(&bin, "v1").unwrap();
        let reads = std::cell::Cell::new(0);
        let read = |_: &Path| {
            reads.set(reads.get() + 1);
            Some(spec())
        };
        assert!(spec_unwritten(Some(d.path()), "demo", &bin, &read).is_some());
        assert!(!d.path().join("cache").exists(), "a call for help writes no cache");
        reads.set(0);
        assert!(spec_cached(Some(d.path()), "demo", &bin, &read).is_some());
        assert!(spec_cached(Some(d.path()), "demo", &bin, &read).is_some());
        assert_eq!(reads.get(), 1, "the second call reads the cache");
        assert!(spec_unwritten(Some(d.path()), "demo", &bin, &read).is_some());
        assert_eq!(reads.get(), 1, "a call for help reads the cache too");
        std::fs::write(&bin, "version two").unwrap(); // another size: another version
        assert!(spec_cached(Some(d.path()), "demo", &bin, &read).is_some());
        assert_eq!(reads.get(), 2);
        let n = std::fs::read_dir(d.path().join("cache/completion")).unwrap().count();
        assert_eq!(n, 1, "the older version's cache is removed");
    }
}
