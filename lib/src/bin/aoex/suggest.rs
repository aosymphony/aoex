//! "DID YOU MEAN" (gap A21): a mistyped family or command word answered with
//! the nearest names the dispatcher knows — the families it resolves, its own
//! commands, and a family's command words from its own command line (the
//! cached gen-specs-cli of `complete.rs`).
//!
//! The distance is the optimal-string-alignment distance (a swap of two
//! neighbours counts one); a name is offered when it is at most 1 away (a
//! word of up to 3 letters) or 2 away (longer), or when the typed word is a
//! prefix of it of at least 3 letters. At most three, nearest first.

use serde_yaml::Value;

/// the optimal-string-alignment distance of two words
pub fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[n][m]
}

/// THE NAMES NEAR `typed` among `known`: at most three, nearest first
pub fn near(typed: &str, known: &[String]) -> Vec<String> {
    let limit = if typed.chars().count() <= 3 { 1 } else { 2 };
    let mut scored: Vec<(usize, &String)> = known
        .iter()
        .filter(|k| k.as_str() != typed)
        .filter_map(|k| {
            let d = distance(typed, k);
            if d <= limit {
                Some((d, k))
            } else if typed.chars().count() >= 3 && k.starts_with(typed) {
                Some((limit + 1, k))
            } else {
                None
            }
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|(_, k)| k.clone()).collect()
}

/// the line said under the error: `did you mean: aoex prot?`
pub fn line(prefix: &str, names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("did you mean `{prefix}{one}`?")),
        more => Some(format!("did you mean one of: {}?", more.iter().map(|n| format!("`{prefix}{n}`")).collect::<Vec<_>>().join(", "))),
    }
}

/// A FAMILY CALL THAT FAILED AS A USAGE ERROR: the first word of the line its
/// command tree does not know, with the words before it and the names near
/// it — None when every command word is known (the error is the family's).
pub fn unknown_word(spec: &Value, words: &[&str]) -> Option<(Vec<String>, String, Vec<String>)> {
    let mut node = spec;
    let mut path = Vec::new();
    for w in words {
        if w.starts_with('-') {
            return None;
        }
        let Some(cmds) = node.get("commands").and_then(|c| c.as_mapping()) else { return None };
        if cmds.is_empty() {
            return None;
        }
        match node.get("commands").and_then(|c| c.get(*w)) {
            Some(n) => {
                node = n;
                path.push(w.to_string());
            }
            None => {
                let known: Vec<String> = cmds.keys().filter_map(|k| k.as_str().map(str::to_string)).collect();
                let names = near(w, &known);
                return (!names.is_empty()).then(|| (path, w.to_string(), names));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_distance_counts_a_swap_once() {
        assert_eq!(distance("prot", "prot"), 0);
        assert_eq!(distance("prto", "prot"), 1);
        assert_eq!(distance("pro", "prot"), 1);
        assert_eq!(distance("wfne", "wfen"), 1);
        assert_eq!(distance("abc", "xyz"), 3);
    }

    #[test]
    fn near_names_are_offered_nearest_first() {
        let known = s(&["prot", "pkmg", "moni", "mobs", "wfen", "wlen", "translate"]);
        assert_eq!(near("prto", &known), ["prot"]);
        assert_eq!(near("wfem", &known), ["wfen", "wlen"]);
        assert_eq!(near("trans", &known), ["translate"], "a prefix of three letters or more");
        assert!(near("zzzz", &known).is_empty());
        assert!(near("prot", &known).is_empty(), "the word itself is no suggestion");
        assert_eq!(line("aoex ", &s(&["prot"])).unwrap(), "did you mean `aoex prot`?");
        assert!(line("aoex ", &[]).is_none());
    }

    #[test]
    fn an_unknown_command_word_is_found_through_the_spec() {
        let spec: Value = serde_yaml::from_str("commands:\n  list:\n    commands:\n      accounts: {}\n      groups: {}\n  add:\n    commands:\n      account: {}\n").unwrap();
        let (path, w, names) = unknown_word(&spec, &["lsit", "accounts"]).unwrap();
        assert!(path.is_empty());
        assert_eq!(w, "lsit");
        assert_eq!(names, ["list"]);
        let (path, _, names) = unknown_word(&spec, &["list", "acounts"]).unwrap();
        assert_eq!(path, ["list"]);
        assert_eq!(names, ["accounts"]);
        assert!(unknown_word(&spec, &["list", "accounts", "--x"]).is_none(), "every word known");
        assert!(unknown_word(&spec, &["list", "--all"]).is_none(), "a flag ends the words");
        assert!(unknown_word(&spec, &["qqqq"]).is_none(), "nothing near");
    }
}
