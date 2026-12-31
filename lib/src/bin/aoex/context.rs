//! NAMED CONTEXTS (gap A16): an estate, its data and a session under one
//! name, switched with one command — kubectl's contexts, AWS's profiles.
//!
//! A context is a file `<name>.env` in the person's contexts directory
//! (`AO_CONTEXTS_DIR`, else `~/.ao/contexts` — beside the command-line
//! session file `~/.ao/session`): the lines `AO_HOME=`, `AO_DATA=`,
//! `AO_SESSION_FILE=` (and `AO_FLEET_ROOT=`), mode 0600. The current one is
//! named in `current` there, or by `AO_CONTEXT` for one call. At every call
//! the dispatcher sets the current context's keys the environment does not
//! carry — a value in the environment wins — before it reads the estate's
//! `config/ao.env`, so a plugin sees that estate, that data and that session.
//!
//! `aoex context list | show [<name>] | use <name>|none | add <name> --home <dir>
//! [--data <dir>] [--session-file <file>] [--fleet-root <dir>] | remove <name>`;
//! every change takes `--dry-run true`.

use std::path::{Path, PathBuf};

/// the keys a context may set
pub const KEYS: &[&str] = &["AO_HOME", "AO_DATA", "AO_SESSION_FILE", "AO_FLEET_ROOT"];

/// the contexts directory
pub fn dir(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(d) = env("AO_CONTEXTS_DIR").filter(|d| !d.trim().is_empty()) {
        return Some(PathBuf::from(d));
    }
    env("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".ao").join("contexts"))
}

/// a context name: letters, digits, `.`, `_`, `-`; not `none`, not `current`
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n != "none" && n != "current" && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !n.starts_with('.')
}

/// the current context's name: `AO_CONTEXT`, else the `current` file
pub fn current(d: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(n) = env("AO_CONTEXT").map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
        return (n != "none").then_some(n);
    }
    let n = std::fs::read_to_string(d.join("current")).ok()?.trim().to_string();
    (!n.is_empty()).then_some(n)
}

/// a context's keys, in KEYS order
pub fn read(d: &Path, name: &str) -> Option<Vec<(String, String)>> {
    let text = std::fs::read_to_string(d.join(format!("{name}.env"))).ok()?;
    let m = fndn_prim::read::EnvMap::parse(&text);
    Some(KEYS.iter().filter_map(|k| m.iter().find(|(x, _)| x == k).map(|(_, v)| (k.to_string(), v.to_string()))).collect())
}

/// the names of every context, sorted
pub fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".env")).map(str::to_string)).filter(|n| valid_name(n)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// the text of a context file
pub fn render(keys: &[(String, String)]) -> String {
    let mut s = String::from("# an aoex context — `aoex context use <name>`; a value in the environment wins\n");
    for (k, v) in keys {
        s.push_str(&format!("{k}={v}\n"));
    }
    s
}

/// THE CONTEXT'S KEYS FOR THIS CALL: those of the current context the
/// environment does not carry (Err: a current context that does not exist)
pub fn to_apply(env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, String)>, String> {
    let Some(d) = dir(env) else { return Ok(Vec::new()) };
    let Some(name) = current(&d, env) else { return Ok(Vec::new()) };
    let Some(keys) = read(&d, &name) else {
        return Err(format!("the context {name} does not exist in {} — `aoex context list`, `aoex context use none`", d.display()));
    };
    Ok(keys.into_iter().filter(|(k, _)| env(k).is_none_or(|v| v.is_empty())).collect())
}

/// write a file 0600 (the session file of a context is a credential's place)
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700));
        }
    }
    fndn_prim::durable::atomic_write(path, text.as_bytes(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_on_the_disk_before_it_has_its_name() {
        let d = std::env::temp_dir().join(format!("ao-aoex-context-durable-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let before = fndn_prim::durable::written_here();
        write_private(&d.join("f"), "x").unwrap();
        assert!(fndn_prim::durable::written_here() > before, "not written through fndn_prim::durable");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn env_of(pairs: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<String> {
        move |k: &str| pairs.iter().find(|(x, _)| *x == k).map(|(_, v)| v.clone())
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_name("lab-1"));
        assert!(valid_name("prod.eu"));
        assert!(!valid_name("none"));
        assert!(!valid_name("../x"));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name(""));
    }

    #[test]
    fn context_add_list_show_use_and_remove_files_set_what_the_environment_does_not_carry() {
        let d = tempfile::tempdir().unwrap();
        let keys = vec![("AO_HOME".to_string(), "/appl/lab".to_string()), ("AO_DATA".to_string(), "/dat/lab".to_string())];
        write_private(&d.path().join("lab.env"), &render(&keys)).unwrap();
        std::fs::write(d.path().join("current"), "lab\n").unwrap();
        let dirs = d.path().display().to_string();
        let got = to_apply(&env_of(vec![("AO_CONTEXTS_DIR", dirs.clone())])).unwrap();
        assert_eq!(got, keys);
        let got = to_apply(&env_of(vec![("AO_CONTEXTS_DIR", dirs.clone()), ("AO_HOME", "/mine".into())])).unwrap();
        assert_eq!(got, vec![("AO_DATA".to_string(), "/dat/lab".to_string())], "the environment wins");
        assert!(to_apply(&env_of(vec![("AO_CONTEXTS_DIR", dirs.clone()), ("AO_CONTEXT", "none".into())])).unwrap().is_empty());
        assert!(to_apply(&env_of(vec![("AO_CONTEXTS_DIR", dirs.clone()), ("AO_CONTEXT", "gone".into())])).is_err());
        assert_eq!(names(d.path()), ["lab"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.path().join("lab.env")).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn without_a_home_there_are_no_contexts() {
        assert!(dir(&env_of(vec![])).is_none());
        assert!(to_apply(&env_of(vec![])).unwrap().is_empty());
    }
}
