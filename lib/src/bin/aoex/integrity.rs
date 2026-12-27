//! PLUGIN INTEGRITY (gap A8): the SHA-256 digest of every family binary the
//! dispatcher runs, recorded in a manifest and checked against it.
//!
//! * `aoex plugin record [--family <f>]… [--dry-run true]` writes the digests
//!   of the resolvable plugins (or the ones named, merged with the others
//!   already recorded) to `$AO_HOME/config/aoex/plugins.sha256` — the
//!   `sha256sum` format, one `<hex>  aoex-<family>` line per binary.
//! * `aoex plugin verify [--family <f>]… [--strict true]` compares: `ok`,
//!   `changed` (exit 1), `unrecorded` (exit 1 with `--strict true`, else
//!   only said), `missing` (recorded, no longer resolvable; said). A line on
//!   stderr counts them. When no binary was compared with a digest (nothing
//!   recorded) it says NOTHING IS VERIFIED and exits 1: a check that
//!   checked nothing is no success.
//! * The setting `aoex.plugins.verify` (`AO_AOEX_PLUGINS_VERIFY`, or the
//!   line in `$AO_HOME/config/aoex/plugins.env`): `command` (the default —
//!   only the two commands above check) or `dispatch` (every dispatch checks
//!   the family binary first and refuses a changed one, exit 126; an
//!   unrecorded one runs). Whether the check belongs to every dispatch or to
//!   the install only is the USER's decision; the default changes nothing.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// the manifest under the estate's home
pub fn manifest_path(home: &Path) -> PathBuf {
    home.join("config").join("aoex").join("plugins.sha256")
}

/// the hex SHA-256 of a file, read in blocks
pub fn digest(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// the manifest's lines: family → digest (a line not of the form is skipped)
pub fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let (hex, name) = l.split_once("  ")?;
            let fam = name.trim().trim_start_matches('*').strip_prefix(aoex::PLUGIN_PREFIX)?;
            let fam = fam.strip_suffix(aoex::exe_suffix()).unwrap_or(fam);
            (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (fam.to_string(), hex.to_ascii_lowercase()))
        })
        .collect()
}

/// the manifest's text for these digests
pub fn render(m: &BTreeMap<String, String>) -> String {
    let mut s = String::from("# aoex plugin digests — written by `aoex plugin record`, checked by `aoex plugin verify`\n");
    for (fam, hex) in m {
        s.push_str(&format!("{hex}  {}\n", aoex::plugin_filename(fam)));
    }
    s
}

/// the state of one plugin against the manifest
#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Ok,
    Changed,
    Unrecorded,
    Missing,
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            State::Ok => "ok",
            State::Changed => "changed",
            State::Unrecorded => "unrecorded",
            State::Missing => "missing",
        }
    }
}

/// THE CHECK of one binary against the recorded digest
pub fn state_of(recorded: Option<&String>, actual: Option<&str>) -> State {
    match (recorded, actual) {
        (Some(r), Some(a)) if r == a => State::Ok,
        (Some(_), Some(_)) => State::Changed,
        (None, Some(_)) => State::Unrecorded,
        (_, None) => State::Missing,
    }
}

/// THE RESULT of a `verify` over its plugins.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub ok: usize,
    pub changed: usize,
    pub unrecorded: usize,
    pub missing: usize,
}

impl Count {
    pub fn add(&mut self, s: &State) {
        match s {
            State::Ok => self.ok += 1,
            State::Changed => self.changed += 1,
            State::Unrecorded => self.unrecorded += 1,
            State::Missing => self.missing += 1,
        }
    }

    /// plugins looked at
    pub fn total(&self) -> usize {
        self.ok + self.changed + self.unrecorded + self.missing
    }

    /// Plugins were looked at and NOT ONE binary was compared with a digest:
    /// the check has verified nothing (no manifest, or none of them in it).
    pub fn nothing_verified(&self) -> bool {
        self.total() > 0 && self.ok + self.changed == 0
    }

    /// Does the check fail (exit 1)? A changed binary; an unrecorded one
    /// with `--strict true`; and a check that verified nothing — it is no
    /// success.
    pub fn failed(&self, strict: bool) -> bool {
        self.changed > 0 || (strict && self.unrecorded > 0) || self.nothing_verified()
    }

    /// the one line after the plugins' lines
    pub fn summary(&self) -> String {
        format!("{} plugin(s): {} ok, {} changed, {} unrecorded, {} missing", self.total(), self.ok, self.changed, self.unrecorded, self.missing)
    }
}

/// is the setting `dispatch` (every dispatch checks)
pub fn at_dispatch(home: Option<&Path>) -> bool {
    let v = std::env::var("AO_AOEX_PLUGINS_VERIFY").ok().filter(|v| !v.trim().is_empty()).or_else(|| {
        let text = std::fs::read_to_string(home?.join("config").join("aoex").join("plugins.env")).ok()?;
        fndn_prim::read::EnvMap::parse(&text).iter().find(|(k, _)| *k == "AO_AOEX_PLUGINS_VERIFY").map(|(_, v)| v.to_string())
    });
    v.is_some_and(|v| v.trim() == "dispatch")
}

/// THE DISPATCH CHECK: Err(message) for a binary whose digest differs from
/// the recorded one; a binary not recorded, or no manifest, passes
pub fn check_dispatch(home: &Path, family: &str, bin: &Path) -> Result<(), String> {
    let Ok(text) = std::fs::read_to_string(manifest_path(home)) else { return Ok(()) };
    let m = parse(&text);
    let Some(rec) = m.get(family) else { return Ok(()) };
    let actual = digest(bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    if &actual == rec {
        Ok(())
    } else {
        Err(format!(
            "the plugin {family} ({}) is not the binary recorded in {} (sha256 {actual}, recorded {rec}) — refused; `aoex plugin verify` names every changed binary, `aoex plugin record --family {family}` records a binary you installed",
            bin.display(),
            manifest_path(home).display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_reads_back_what_it_writes() {
        let mut m = BTreeMap::new();
        m.insert("prot".to_string(), "a".repeat(64));
        m.insert("wfen".to_string(), "B".repeat(64).to_ascii_lowercase());
        let text = render(&m);
        assert_eq!(parse(&text), m);
        assert!(parse("zz  aoex-prot\nnot a line\n").is_empty(), "a line not of the form is skipped");
        assert_eq!(parse(&format!("{}  *aoex-prot\n", "c".repeat(64))).len(), 1, "sha256sum's binary marker");
    }

    #[test]
    fn the_digest_is_sha256() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        std::fs::write(&f, "abc").unwrap();
        assert_eq!(digest(&f).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn each_state_is_named() {
        let r = "a".repeat(64);
        assert_eq!(state_of(Some(&r), Some(&r)), State::Ok);
        assert_eq!(state_of(Some(&r), Some("b")), State::Changed);
        assert_eq!(state_of(None, Some("b")), State::Unrecorded);
        assert_eq!(state_of(Some(&r), None), State::Missing);
    }

    #[test]
    fn a_check_that_compared_nothing_is_no_success() {
        let count = |states: &[State]| {
            let mut c = Count::default();
            states.iter().for_each(|s| c.add(s));
            c
        };
        // nothing recorded: every plugin unrecorded — nothing verified, exit 1 without --strict too
        let none = count(&[State::Unrecorded, State::Unrecorded, State::Unrecorded]);
        assert!(none.nothing_verified() && none.failed(false) && none.failed(true));
        assert_eq!(none.summary(), "3 plugin(s): 0 ok, 0 changed, 3 unrecorded, 0 missing");
        // one compared: an unrecorded neighbour is only said, as before (exit 1 with --strict true)
        let some = count(&[State::Ok, State::Unrecorded]);
        assert!(!some.nothing_verified() && !some.failed(false) && some.failed(true));
        // a changed one fails, and it was compared
        let changed = count(&[State::Changed, State::Unrecorded]);
        assert!(!changed.nothing_verified() && changed.failed(false));
        // recorded binaries that are all gone: nothing was compared either
        assert!(count(&[State::Missing]).nothing_verified());
        // negative: no plugin at all is no failure, all ok is none
        assert!(!count(&[]).nothing_verified() && !count(&[]).failed(true));
        assert!(!count(&[State::Ok, State::Ok]).failed(true));
    }

    #[test]
    fn the_dispatch_check_refuses_only_a_changed_binary() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("aoex-prot");
        std::fs::write(&bin, "v1").unwrap();
        assert!(check_dispatch(d.path(), "prot", &bin).is_ok(), "no manifest");
        let mut m = BTreeMap::new();
        m.insert("prot".to_string(), digest(&bin).unwrap());
        std::fs::create_dir_all(d.path().join("config/aoex")).unwrap();
        std::fs::write(manifest_path(d.path()), render(&m)).unwrap();
        assert!(check_dispatch(d.path(), "prot", &bin).is_ok());
        assert!(check_dispatch(d.path(), "wfen", &bin).is_ok(), "unrecorded runs");
        std::fs::write(&bin, "v2").unwrap();
        let e = check_dispatch(d.path(), "prot", &bin).unwrap_err();
        assert!(e.contains("refused") && e.contains("aoex plugin record --family prot"), "{e}");
    }
}
