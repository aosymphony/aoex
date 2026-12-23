//! WHO ASKS, AND WHAT THEY SEE.
//!
//! THE CALLER — asked of ao-user exactly as the REST API asks it
//! (`command_spec::rest::auth`): `aoex-usrm authorize` for `read` on the
//! command `aoex mcp serve`, with the caller's session:
//!
//! * over STDIO the session is the process's own (`AO_SESSION`, which the
//!   dispatcher fills from the `aoex usrm login` session file) — the server
//!   runs as the account that started it, like a command typed at its shell;
//! * over HTTP it is the request's `Authorization: Bearer <session>`, and
//!   ALWAYS a session: no request is served for the server's own account,
//!   an OS account or the floor role (401), a refused one is 403.
//!
//! WHAT THEY SEE — the rights table (`rights.json`, `command_spec::rights`):
//! a tool is listed and called only when the caller holds the permission
//! the router will ask for its command on `ao:<family>:command:<path>`. An
//! estate without accounts is open; an estate with accounts but no table
//! shows nothing (fail closed). The family's own check still runs when the
//! command runs (the router's S4 question), so a tool shown in error is
//! still refused there.

use std::sync::{Arc, Mutex};

use command_spec::rest::auth::{self, AoexUser, Authorizer, Caller, Denied, Question};
use command_spec::rights::{Cache, Index, RUN_AREA};

/// The question that admits a caller to the server.
pub fn question(token: Option<&str>) -> Question {
    Question {
        family: "aoex".into(),
        verbs: vec!["mcp".into(), "serve".into()],
        permission: "read".into(),
        token: token.map(str::to_string),
        ..Question::default()
    }
}

/// THE STDIO CALLER: the process's own session, OS account or floor role.
pub fn stdio_caller(authz: &dyn Authorizer) -> Result<Caller, String> {
    let token = std::env::var("AO_SESSION").ok().filter(|t| !t.trim().is_empty());
    match authz.authorize(&question(token.as_deref())) {
        Ok(a) if a.allowed => Ok(caller(a.user, a.via)),
        Ok(a) => Err(format!("access refused: {}", a.reason)),
        Err(e) => Err(format!("access check unavailable — {e}")),
    }
}

/// A CALLER as ao-user named it: `user`, admitted `via`. Made through
/// [`auth::decide`], never as a literal: whatever else a [`Caller`] carries
/// (the REST API's roles and organisation of the runs' visibility) stays at
/// "unknown" here — what depends on it is then refused, never allowed.
pub fn caller(user: impl Into<String>, via: impl Into<String>) -> Caller {
    let answer = command_spec::access::Answer { allowed: true, user: user.into(), via: "session".into(), reason: String::new() };
    let mut c = auth::decide(Ok(answer), true).expect("an allowed session is admitted");
    c.via = via.into();
    c
}

/// THE HTTP CALLER: the request's session, always ([`auth::decide`]).
pub fn http_caller(authz: &dyn Authorizer, token: Option<&str>) -> Result<Caller, Denied> {
    let Some(t) = token.filter(|t| !t.trim().is_empty()) else {
        return Err(Denied::Unauthenticated("a signed-in session is needed — `aoex usrm login`, then Authorization: Bearer <token>".into()));
    };
    match auth::admit(authz, &question(Some(t)))? {
        c if c.via == "session" || c.via == "service" => Ok(c),
        // the open estate has no sessions: never served over the network
        _ => Err(Denied::Unauthenticated("no accounts are enrolled on this estate — the HTTP listener serves signed-in sessions only".into())),
    }
}

/// The default authorizer: ao-user's binary.
pub fn default_authorizer() -> Arc<dyn Authorizer> {
    Arc::new(AoexUser::default())
}

/// THE RIGHTS, as one look sees them.
#[derive(Clone)]
pub enum View {
    /// No accounts are enrolled: every tool.
    Open,
    /// The table.
    Table(Arc<Index>),
    /// Accounts without a table (or one that does not read): nothing.
    Closed(String),
}

impl View {
    /// May `user` do `perm` on `object`?
    pub fn allows(&self, user: &str, perm: &str, object: &str) -> bool {
        match self {
            View::Open => true,
            View::Table(i) => i.check(user, perm, object, Some(RUN_AREA)).allowed,
            View::Closed(_) => false,
        }
    }

    /// Why not, in words.
    pub fn why_not(&self, user: &str, perm: &str, object: &str) -> String {
        match self {
            View::Open => String::new(),
            View::Table(i) => i.check(user, perm, object, Some(RUN_AREA)).why,
            View::Closed(why) => why.clone(),
        }
    }
}

/// The table, cached (one `stat` per look).
pub struct Rights {
    cache: Mutex<Cache>,
}

impl Rights {
    pub fn here() -> Rights {
        Rights { cache: Mutex::new(Cache::at(command_spec::rights::rights_path_here())) }
    }

    pub fn at(path: std::path::PathBuf) -> Rights {
        Rights { cache: Mutex::new(Cache::at(path)) }
    }

    /// The rights now.
    pub fn view(&self) -> View {
        if !auth::enrolled() {
            return View::Open;
        }
        match self.cache.lock().unwrap_or_else(|e| e.into_inner()).get() {
            Ok(i) => View::Table(i),
            Err(e) => View::Closed(format!("the rights table cannot be read ({e}) — `aoex usrm compile access`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use command_spec::access::Answer;

    struct Fixed(Result<Answer, String>);
    impl Authorizer for Fixed {
        fn authorize(&self, q: &Question) -> Result<Answer, String> {
            assert_eq!((q.family.as_str(), q.verbs.join(" ").as_str(), q.permission.as_str()), ("aoex", "mcp serve", "read"));
            self.0.clone()
        }
    }
    fn ans(allowed: bool, user: &str, via: &str) -> Fixed {
        Fixed(Ok(Answer { allowed, user: user.into(), via: via.into(), reason: "why".into() }))
    }

    #[test]
    fn http_needs_a_session_always() {
        assert_eq!(http_caller(&ans(true, "ann", "session"), None).unwrap_err().status(), 401);
        assert_eq!(http_caller(&ans(true, "ann", "session"), Some("t")).unwrap(), caller("ann", "session"));
        assert_eq!(http_caller(&ans(false, "ann", "session"), Some("t")).unwrap_err().status(), 403);
        // the OS account, the floor role, the open estate: never over HTTP
        assert_eq!(http_caller(&ans(true, "bs29", "os"), Some("t")).unwrap_err().status(), 401);
        assert_eq!(http_caller(&ans(true, "bs29", "open-estate"), Some("t")).unwrap_err().status(), 401);
        assert_eq!(http_caller(&Fixed(Err("no aoex-usrm".into())), Some("t")).unwrap_err().status(), 503);
    }

    #[test]
    fn stdio_runs_as_the_account_that_started_it() {
        assert_eq!(stdio_caller(&ans(true, "bs29", "os")).unwrap().user, "bs29");
        assert!(stdio_caller(&ans(false, "bs29", "os")).unwrap_err().contains("refused"));
        assert!(stdio_caller(&Fixed(Err("x".into()))).unwrap_err().contains("unavailable"));
    }

    #[test]
    fn the_table_decides_what_a_caller_sees() {
        let table = r#"{"format":"ao-rights/1","version":3,"permissions":["read","run","change"],
          "principals":{"ann":{"rules":[{"scope":"ao:obsv","allow":["read","run"],"deny":[],"from":"role viewer"}]}}}"#;
        let v = View::Table(Arc::new(Index::new(command_spec::rights::Table::parse(table).unwrap())));
        assert!(v.allows("ann", "run", "ao:obsv:command:query/signals"));
        assert!(!v.allows("ann", "change", "ao:obsv:command:delete/rule"));
        assert!(!v.allows("ann", "read", "ao:moni:command:list/checks"));
        assert!(!v.allows("bob", "read", "ao:obsv:command:show/trace"));
        assert!(View::Open.allows("anyone", "change", "ao:x:command:y"));
        assert!(!View::Closed("no table".into()).allows("ann", "read", "ao:obsv"));
    }
}
