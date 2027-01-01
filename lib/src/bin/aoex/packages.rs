//! AO FROM PACKAGES of an artifact repository: `aoex install` and `aoex update` there.
//!
//! `aoex install --install-from package --repository <address> --release <tag>` on a server without AO, and every
//! `install` and `update` of an installation whose platform came as packages (`from=package` in its install stamp), is
//! one call of the platform family's `deploy/host/packages.py`: it checks the signature, fetches, backs up and runs AO's
//! installer. No engine carries it: on an empty server there is none, and an update replaces the engine it would run on.
//! On an empty server the program and the public key lie beside this binary (the first package, `aoex`).
//! An installation from git never comes here, but for the one call that changes its way: `aoex update --all true
//! --install-from package`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The options packages.py takes itself; every other one goes to the installer it calls, behind `--`.
const BOTH: &[&str] = &["--release", "--repository", "--repository-user", "--token-file", "--key-sha256", "--public-key", "--ca-file", "--by", "--format", "--home", "--data"];
const INSTALL: &[&str] = &["--owner", "--edition", "--licence"];
const UPDATE: &[&str] = &["--upgrade-backup"];

/// The value of an option, the last one said.
fn value<'a>(args: &[&'a str], flag: &str) -> Option<&'a str> {
    let glued = format!("{flag}=");
    let mut out = None;
    for (i, a) in args.iter().enumerate() {
        if let Some(v) = a.strip_prefix(glued.as_str()) {
            out = Some(v);
        } else if *a == flag {
            out = args.get(i + 1).copied().filter(|v| !v.starts_with("--"));
        }
    }
    out
}

/// Did the platform in `home` come as packages? `None`: no platform there.
fn came_as_packages(home: &Path) -> Option<bool> {
    std::fs::read_to_string(home.join("ao/.install-stamp")).ok().map(|t| t.lines().any(|l| l == "from=package"))
}

/// The installation the call is about: `--home`, `$AO_HOME`, the one this binary belongs to, the product's default.
fn home_of(args: &[&str], bases: &[(PathBuf, bool)]) -> PathBuf {
    if let Some(h) = value(args, "--home") {
        return PathBuf::from(h);
    }
    let found = bases.iter().find(|(b, fleet)| !fleet && b.join("ao/.install-stamp").is_file()).map(|(b, _)| b.clone());
    found.unwrap_or_else(|| fndn_prim::place::ao_home(&|k| std::env::var(k).ok()))
}

/// Is this call one of packages? `stamp`: [`came_as_packages`] of its installation.
fn is_ours(verb: &str, args: &[&str], stamp: Option<bool>) -> bool {
    let way = value(args, "--install-from");
    let named = way == Some("package") || (way.is_none() && value(args, "--repository").is_some());
    match (verb, stamp) {
        ("install" | "update", Some(true)) => way.is_none() || named,
        ("install", None) => named,
        ("update", Some(false)) => named && value(args, "--all") == Some("true"),
        _ => false,
    }
}

/// The words of the call for packages.py: its verb, its options, then the installer's behind `--`.
fn call(verb: &str, args: &[&str], home: &Path) -> Result<Vec<String>, String> {
    let (mut own, mut rest) = (vec![verb.to_string(), "--home".into(), home.to_string_lossy().into_owned()], Vec::<String>::new());
    let (mut all, mut families) = (false, 0);
    let mut words = args.iter().copied().peekable();
    while let Some(w) = words.next() {
        let (flag, glued) = match w.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (w, None),
        };
        let own_option = BOTH.contains(&flag) || (verb == "install" && INSTALL.contains(&flag)) || (verb == "update" && UPDATE.contains(&flag));
        let known = own_option || matches!(flag, "--family" | "--all" | "--dry-run" | "--keep-going" | "--install-from" | "--category" | "--component");
        if !known {
            if !w.starts_with('-') && rest.is_empty() {
                return Err(format!("`{w}`: the family comes first or is named by --family: write aoex {verb} --family {}", w.strip_prefix("ao-").unwrap_or(w)));
            } else {
                rest.push(w.into());
            }
            continue;
        }
        let v = match glued {
            Some(v) => v,
            None => words.next_if(|v| !v.starts_with("--")).ok_or_else(|| format!("{flag} needs a value"))?,
        };
        if v.is_empty() {
            return Err(format!("{flag} needs a value"));
        }
        let switch = || match v {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("{flag} takes true or false")),
        };
        match flag {
            "--home" | "--install-from" => {}
            "--family" => {
                families += 1;
                own.extend([flag.into(), v.strip_prefix("ao-").unwrap_or(v).into()]);
            }
            "--all" => all = switch()?,
            "--keep-going" if switch()? && verb == "update" => return Err("an installation from packages stops at the first failure, and the same call goes on from there: no --keep-going true".into()),
            "--keep-going" | "--dry-run" => {
                switch()?;
                if verb == "install" || flag == "--dry-run" {
                    own.extend([flag.into(), v.into()]);
                }
            }
            "--category" if v == "host" => {}
            "--category" | "--component" => return Err(format!("packages hold a family as a whole, for the host: no {flag} {v}")),
            _ => own.extend([flag.into(), v.into()]),
        }
    }
    if all && families > 0 {
        return Err("--all true takes every family — name families or --all true, not both".into());
    }
    if all && verb == "install" {
        own.extend(["--all".into(), "true".into()]);
    }
    if verb == "update" && !all && families == 0 {
        return Err("which family? — --all true brings the whole installation, the platform included; --family <family> one of them".into());
    }
    if !rest.is_empty() {
        own.push("--".into());
        own.extend(rest);
    }
    Ok(own)
}

/// packages.py: the installation's, else the first package's beside this binary.
fn program(home: &Path) -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok()).and_then(|e| e.parent().map(|d| d.join("packages.py")));
    [Some(home.join("ao/deploy/host/packages.py")), beside].into_iter().flatten().find(|p| p.is_file())
}

/// `install` or `update` where it is one of packages; `None`: the estate card's, as ever.
pub fn estate_call(verb: &str, args: &[&str], bases: &[(PathBuf, bool)]) -> Option<u8> {
    if !matches!(verb, "install" | "update") {
        return None;
    }
    let home = home_of(args, bases);
    if !is_ours(verb, args, came_as_packages(&home)) {
        return None;
    }
    let words = match call(verb, args, &home) {
        Ok(w) => w,
        Err(m) => {
            eprintln!("aoex {verb}: {m}");
            return Some(2);
        }
    };
    let Some(program) = program(&home) else {
        eprintln!("aoex {verb}: packages.py is neither in {} nor beside this program: install the package `aoex` of the repository first", home.join("ao/deploy/host").display());
        return Some(2);
    };
    Some(match super::child::status(Command::new("python3").arg("-I").arg(&program).args(&words)) {
        Ok(s) => s.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(1),
        Err(e) => {
            eprintln!("aoex {verb}: python3: {e}");
            2
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_stays_with_the_card() {
        let pkg = &["--family", "prot", "--install-from", "package", "--repository", "https://h/rpm/r"][..];
        for (verb, args, stamp, ours) in [
            ("install", pkg, None, true),
            ("install", pkg, Some(false), false),
            ("install", &["--family", "prot"][..], None, false),
            ("install", &["--family", "prot"], Some(false), false),
            ("install", &["--family", "prot"], Some(true), true),
            ("install", &["--family", "prot", "--install-from=github"], Some(true), false),
            ("install", &["--repository", "/disk"], None, true),
            ("update", &["--all", "true"], Some(true), true),
            ("update", &["--all", "true", "--release", "v1"], Some(false), false),
            ("update", &["--all", "true", "--release", "v1", "--install-from", "package"], Some(false), true),
            ("update", &["--family", "prot", "--install-from", "package"], Some(false), false),
            ("update", &["--all", "true", "--install-from", "github"], Some(true), false),
            ("verify", &["--all", "true"], Some(true), false),
            ("update", &["--all", "true"], None, false),
        ] {
            assert_eq!(is_ours(verb, args, stamp), ours, "{verb} {args:?} {stamp:?}");
        }
    }

    #[test]
    fn the_words_of_the_call() {
        let c = |verb: &str, a: &[&str]| call(verb, a, Path::new("/h")).map(|w| w.join(" "));
        assert_eq!(
            c("install", &["--family", "ao-prot", "--family=wfen", "--install-from", "package", "--repository", "/disk", "--category", "host", "--no-start", "--sw-units", "false", "--token-file", "env:K"]).unwrap(),
            "install --home /h --family prot --family wfen --repository /disk --token-file env:K -- --no-start --sw-units false"
        );
        assert_eq!(c("install", &["--all", "true", "--keep-going", "true", "--dry-run", "true"]).unwrap(), "install --home /h --keep-going true --dry-run true --all true");
        assert_eq!(c("update", &["--all", "true", "--release=v2", "--upgrade-backup", "false", "--engine-restart", "idle"]).unwrap(), "update --home /h --release v2 --upgrade-backup false -- --engine-restart idle");
        for (verb, a, says) in [
            ("update", &["--release", "v2"][..], "which family?"),
            ("update", &["--all", "true", "--keep-going", "true"], "no --keep-going"),
            ("install", &["--all", "true", "--family", "prot"], "not both"),
            ("install", &["--all"], "needs a value"),
            ("install", &["ao-prot"], "write aoex install --family prot"),
            ("install", &["--dry-run", "yes"], "true or false"),
            ("install", &["--family", "prot", "--category", "podman"], "as a whole"),
            ("install", &["--release"], "needs a value"),
        ] {
            assert!(c(verb, a).unwrap_err().contains(says), "{a:?}: {:?}", c(verb, a));
        }
    }
}
