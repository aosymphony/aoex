//! THE NOTICE OF A NEWER RELEASE (gaps A7, A20): once a day, at a terminal,
//! the dispatcher says on stderr that a newer AO release than its own is
//! available — never in agent mode, never in a pipe, never twice a day.
//!
//! * The newest release is read from a file, never from the network: the
//!   setting `aoex.notice.source` (`AO_AOEX_NOTICE_SOURCE`, or the line in
//!   `$AO_HOME/config/aoex/notice.env`), default
//!   `$AO_HOME/config/aoex/newest-release` — one line `v1.1.77`; the
//!   estate's release rollout or a mirror writes it.
//! * The setting `aoex.notice.enabled` (`AO_AOEX_NOTICE_ENABLED`): `true` (default) or `false`.
//! * The day is remembered per person in `~/.ao/notice-day` (or
//!   `AO_NOTICE_STAMP`).

use std::path::{Path, PathBuf};

/// a release name `v1.2.3` (a leading `v`, three numbers) as numbers
pub fn parse_release(s: &str) -> Option<(u64, u64, u64)> {
    let t = s.trim().strip_prefix('v').unwrap_or(s.trim());
    let mut it = t.split(['.', '-', '+']);
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    let c = it.next()?.parse().ok()?;
    Some((a, b, c))
}

/// is `newest` newer than `own`
pub fn newer(own: &str, newest: &str) -> bool {
    match (parse_release(own), parse_release(newest)) {
        (Some(o), Some(n)) => n > o,
        _ => false,
    }
}

/// the setting's value: the environment, else the line in notice.env
fn setting(home: Option<&Path>, key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty()).or_else(|| {
        let text = std::fs::read_to_string(home?.join("config").join("aoex").join("notice.env")).ok()?;
        fndn_prim::read::EnvMap::parse(&text).iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
    })
}

/// the file that names the newest release
pub fn source(home: Option<&Path>) -> Option<PathBuf> {
    setting(home, "AO_AOEX_NOTICE_SOURCE").map(PathBuf::from).or_else(|| home.map(|h| h.join("config").join("aoex").join("newest-release")))
}

/// is the notice on (the default)
pub fn enabled(home: Option<&Path>) -> bool {
    !matches!(setting(home, "AO_AOEX_NOTICE_ENABLED").as_deref().map(str::trim), Some("false" | "off" | "no" | "0"))
}

/// today as days since the epoch
pub fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// THE LINE TO SAY, if any: a newer release than `own` in the source, and
/// not said today (the stamp is written when the line is returned)
pub fn due(own: &str, src: &Path, stamp: &Path, day: u64) -> Option<String> {
    let said = std::fs::read_to_string(stamp).ok().and_then(|t| t.trim().parse::<u64>().ok());
    if said == Some(day) {
        return None;
    }
    let newest = std::fs::read_to_string(src).ok()?.lines().next()?.trim().to_string();
    if !newer(own, &newest) {
        return None;
    }
    if let Some(p) = stamp.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let _ = std::fs::write(stamp, format!("{day}\n"));
    Some(format!(
        "aoex: the release {newest} is available (this is {own}) — the estate is updated by its release rollout; `aoex.notice.enabled=false` silences this line"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_compare_by_their_numbers() {
        assert!(newer("v1.1.72", "v1.1.77"));
        assert!(newer("v1.1.9", "v1.1.10"));
        assert!(!newer("v1.1.77", "v1.1.77"));
        assert!(!newer("v1.2.0", "v1.1.99"));
        assert!(!newer("dev", "v1.1.77"), "a build without a release says nothing");
        assert!(!newer("v1.1.72", "garbage"));
    }

    #[test]
    fn the_notice_is_said_once_a_day() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("newest-release");
        let stamp = d.path().join("p/notice-day");
        assert!(due("v1.1.72", &src, &stamp, 100).is_none(), "no source");
        std::fs::write(&src, "v1.1.77\n").unwrap();
        let l = due("v1.1.72", &src, &stamp, 100).unwrap();
        assert!(l.contains("v1.1.77") && l.contains("v1.1.72"), "{l}");
        assert!(due("v1.1.72", &src, &stamp, 100).is_none(), "said today already");
        assert!(due("v1.1.72", &src, &stamp, 101).is_some(), "the next day again");
        assert!(due("v1.1.77", &src, &stamp, 102).is_none(), "not newer");
    }
}
