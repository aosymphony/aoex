//! USER ALIASES (gap A14): a short name of the account for a longer command
//! line — `aoex alias set pl --command "prot list jobs --state running"`,
//! then `aoex pl --limit 5` runs `aoex prot list jobs --state running --limit 5`.
//!
//! * The aliases are the account's preferences (cfgs, `$AO_DATA/ao/guip-prefs/
//!   <account>.json`, the key `aoex.aliases`: name → command line), so they
//!   follow the account in the GUI's Configuration window too.
//! * An alias never shadows: its name may not be one of aoex's own commands,
//!   a family the dispatcher resolves or knows, or a family of the registry
//!   (refused at `set`); at dispatch a resolvable family always wins over an
//!   alias of the same name, and an alias expands once (no alias in an alias).

use serde_json::{Map, Value};

/// the preference key
pub const KEY: &str = "aoex.aliases";

/// an alias name: lower-case letters, digits, `-`, `_`; 1–32
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') && !n.starts_with('-')
}

/// the aliases of the account's preferences
pub fn of(prefs: &Map<String, Value>) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = prefs
        .get(KEY)
        .and_then(|a| a.as_object())
        .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// the command line as words: blanks split, '…' and "…" keep blanks, \ escapes
pub fn split(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    have = true;
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                have = true;
            }
            (None, c) if c.is_whitespace() => {
                if have {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            (None, c) => {
                cur.push(c);
                have = true;
            }
        }
    }
    if quote.is_some() {
        return Err("an unclosed quote".into());
    }
    if have {
        out.push(cur);
    }
    Ok(out)
}

/// THE EXPANSION: the alias's words, then the words typed after it
pub fn expand(command: &str, rest: &[&str]) -> Result<Vec<String>, String> {
    let mut w = split(command)?;
    if w.is_empty() {
        return Err("the alias is empty".into());
    }
    w.extend(rest.iter().map(|s| s.to_string()));
    Ok(w)
}

/// the preferences with one alias set (Some) or removed (None)
pub fn with(prefs: &Map<String, Value>, name: &str, command: Option<&str>) -> Value {
    let mut o = prefs.get(KEY).and_then(|a| a.as_object()).cloned().unwrap_or_default();
    match command {
        Some(c) => {
            o.insert(name.to_string(), Value::String(c.to_string()));
        }
        None => {
            o.remove(name);
        }
    }
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        assert!(valid_name("pl"));
        assert!(valid_name("my-jobs_2"));
        assert!(!valid_name("PL"));
        assert!(!valid_name("-x"));
        assert!(!valid_name("a/b"));
    }

    #[test]
    fn the_line_is_split_like_a_shell() {
        assert_eq!(split("prot list jobs").unwrap(), ["prot", "list", "jobs"]);
        assert_eq!(split("prot set note --text 'two words' --x \"a b\"").unwrap(), ["prot", "set", "note", "--text", "two words", "--x", "a b"]);
        assert_eq!(split("a\\ b ''").unwrap(), ["a b", ""]);
        assert!(split("a 'b").is_err());
    }

    #[test]
    fn an_alias_expands_with_the_words_after_it() {
        assert_eq!(expand("prot list jobs", &["--limit", "5"]).unwrap(), ["prot", "list", "jobs", "--limit", "5"]);
        assert!(expand("  ", &[]).is_err());
    }

    #[test]
    fn alias_set_list_and_delete_keep_the_accounts_preference() {
        let mut m = Map::new();
        m.insert("other".into(), Value::Bool(true));
        let v = with(&m, "pl", Some("prot list jobs"));
        m.insert(KEY.into(), v);
        assert_eq!(of(&m), vec![("pl".to_string(), "prot list jobs".to_string())]);
        let v = with(&m, "pl", None);
        m.insert(KEY.into(), v);
        assert!(of(&m).is_empty());
        assert_eq!(m.get("other"), Some(&Value::Bool(true)), "the other preferences stay");
    }
}
