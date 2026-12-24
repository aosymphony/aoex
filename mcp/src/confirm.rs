//! A CHANGE RUNS ONLY AFTER ITS DRY RUN: the dry run of a change tool
//! leaves a CONFIRM TOKEN, bound to exactly that call (the tool, its
//! arguments) and that caller, good for one run within [`TTL`]. The real
//! run needs it; a token of another call, another caller, used or expired
//! is refused, and the assistant has to dry-run again.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

/// How long a dry run's token is good.
pub const TTL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
struct Pending {
    tool: String,
    args: String,
    user: String,
    until: Instant,
}

/// The pending tokens of one server.
#[derive(Debug, Default)]
pub struct Store {
    map: Mutex<HashMap<String, Pending>>,
}

/// The arguments as one canonical text (keys sorted; `confirm` left out).
pub fn canonical(args: &Map<String, Value>) -> String {
    let sorted: std::collections::BTreeMap<&String, &Value> = args.iter().filter(|(k, _)| k.as_str() != crate::catalog::CONFIRM).collect();
    serde_json::to_string(&sorted).unwrap_or_default()
}

/// 128 random bits as hex: the kernel's, else the clock's and the process's.
fn token() -> String {
    use std::io::Read;
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in b.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
            h.write_u32(std::process::id());
            h.write_usize(i);
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Store {
    /// A token for the call just dry-run.
    pub fn issue(&self, tool: &str, args: &Map<String, Value>, user: &str) -> String {
        let t = token();
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        m.retain(|_, p| p.until > now);
        m.insert(t.clone(), Pending { tool: tool.into(), args: canonical(args), user: user.into(), until: now + TTL });
        t
    }

    /// Take the token for this call: `Ok` once, when it matches.
    pub fn take(&self, token: &str, tool: &str, args: &Map<String, Value>, user: &str) -> Result<(), String> {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let again = "call the tool again without `confirm` for a new dry run";
        let Some(p) = m.get(token.trim()).cloned() else {
            return Err(format!("the confirm token is unknown, used or expired — {again}"));
        };
        if p.until <= Instant::now() {
            m.remove(token.trim());
            return Err(format!("the confirm token expired ({} s after its dry run) — {again}", TTL.as_secs()));
        }
        if p.tool != tool || p.user != user || p.args != canonical(args) {
            return Err(format!("the confirm token belongs to another call — the same tool with the same arguments as its dry run; {again}"));
        }
        m.remove(token.trim());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn a_token_runs_its_own_call_once() {
        let s = Store::default();
        let a = args(json!({"rule": "r1", "tenant": "t"}));
        let t = s.issue("obsv_delete_rule", &a, "ann");
        assert_eq!(t.len(), 32);
        // the same arguments in another order, with the confirm itself
        let b = args(json!({"tenant": "t", "confirm": t, "rule": "r1"}));
        assert!(s.take(&t, "obsv_delete_rule", &b, "ann").is_ok());
        assert!(s.take(&t, "obsv_delete_rule", &b, "ann").unwrap_err().contains("unknown, used"));
    }

    #[test]
    fn a_token_of_another_call_or_caller_is_refused() {
        let s = Store::default();
        let a = args(json!({"rule": "r1"}));
        let t = s.issue("obsv_delete_rule", &a, "ann");
        assert!(s.take(&t, "obsv_delete_rule", &args(json!({"rule": "r2"})), "ann").unwrap_err().contains("another call"));
        assert!(s.take(&t, "obsv_delete_view", &a, "ann").is_err());
        assert!(s.take(&t, "obsv_delete_rule", &a, "bob").is_err());
        assert!(s.take("nosuch", "obsv_delete_rule", &a, "ann").is_err());
        // a refused try does not use the token up
        assert!(s.take(&t, "obsv_delete_rule", &a, "ann").is_ok());
    }

    #[test]
    fn tokens_differ() {
        let s = Store::default();
        let a = Map::new();
        assert_ne!(s.issue("x", &a, "u"), s.issue("x", &a, "u"));
    }
}
