//! THE CATALOGUE SEARCH (gap A5): `aoex families search <word>… [--class
//! <offering>] [--output json]` — the installable families of the fleet
//! registry (`REPOS.toml`, the one `aoex families` and the estate verbs read)
//! whose name, short name, description, suite, class, edition or kind holds
//! every word (case ignored), with whether each is installed here. The rest
//! of `aoex families …` stays the install module's (sdlc).

use fndn_prim::fleet::{Registry, Repo};

/// one hit
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Hit {
    pub family: String,
    pub class: String,
    pub edition: String,
    pub suite: String,
    pub what: String,
    pub installed: bool,
}

fn haystack(r: &Repo) -> String {
    [r.family.as_str(), &r.short, &r.what, &r.suite, &r.offering, &r.edition, &r.kind].join(" ").to_lowercase()
}

/// THE HITS: every installable family that holds every word, by name
pub fn search(reg: &Registry, words: &[&str], class: Option<&str>, installed: &dyn Fn(&str) -> bool) -> Vec<Hit> {
    let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let mut v: Vec<Hit> = reg
        .live()
        .filter(|r| r.installable())
        .filter(|r| class.is_none_or(|c| r.offering.eq_ignore_ascii_case(c)))
        .filter(|r| {
            let h = haystack(r);
            words.iter().all(|w| h.contains(w.as_str()))
        })
        .map(|r| Hit {
            family: r.family.clone(),
            class: r.offering.clone(),
            edition: r.edition.clone(),
            suite: r.suite.clone(),
            what: r.what.clone(),
            installed: installed(&r.family),
        })
        .collect();
    v.sort_by(|a, b| a.family.cmp(&b.family));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const REG: &str = r#"
[repo.prot]
offering = "product"
edition = "community"
what = "Protect — backup/restore/recover/archive"
[repo.moni]
offering = "product"
edition = "enterprise"
suite = "mobs"
what = "Monitoring of hosts"
[repo.base]
position = ["embedded"]
what = "backup helpers"
[repo.gone]
retired = true
what = "backup of old"
"#;

    #[test]
    fn every_word_must_match_and_only_installable_families_show() {
        let reg = Registry::parse(REG).unwrap();
        let none = |_: &str| false;
        let hits = search(&reg, &["BACKUP"], None, &none);
        assert_eq!(hits.iter().map(|h| h.family.as_str()).collect::<Vec<_>>(), ["prot"], "embedded and retired are not installable");
        assert_eq!(search(&reg, &["mobs"], None, &none)[0].family, "moni");
        assert!(search(&reg, &["backup", "hosts"], None, &none).is_empty(), "every word");
        assert_eq!(search(&reg, &[], Some("product"), &|f| f == "moni").iter().filter(|h| h.installed).count(), 1);
        assert!(search(&reg, &[], Some("suite"), &none).is_empty());
    }
}
