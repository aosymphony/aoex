//! THE MCP SERVER: tools (the commands), resources (what a family offers an
//! assistant to read — obsv's query language, its metrics and labels).
//!
//! * `tools/list` — the tools the caller may call ([`Shared::visible`]):
//!   every read the rights table lets them run; with `aoex.mcp.changes =
//!   allow` also every change that has a dry run.
//! * `tools/call` — a read runs; a change runs as a DRY RUN and answers
//!   with a confirm token ([`crate::confirm`]); the same call with that
//!   token runs it for real.
//! * `resources/list`, `resources/read` — `ao://<family>/<name>`, from the
//!   family's MCP file: a section of an installed document, or a read
//!   command of the family run for the caller (only when they may run it).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use command_spec::rest::auth::{Authorizer, Caller};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource, ResourceContents,
    ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{json, Map, Value};

use crate::access::{Rights, View};
use crate::catalog::{Class, DryRun, ToolDef, CONFIRM};
use crate::exec::{self, Session};

/// What the server was started with.
#[derive(Debug, Clone)]
pub struct Options {
    pub ao_home: PathBuf,
    /// The families offered (empty: every installed one).
    pub families: Vec<String>,
    /// `aoex.mcp.changes = allow`.
    pub changes: bool,
    /// The seconds a command may take.
    pub timeout: Duration,
}

/// How long the tools read from the estate are kept before they are read again.
const CATALOG_TTL: Duration = Duration::from_secs(60);

/// What every connection shares.
pub struct Shared {
    pub opts: Options,
    pub rights: Rights,
    pub confirms: crate::confirm::Store,
    pub authz: Arc<dyn Authorizer>,
    catalog: Mutex<Option<(Instant, Arc<Vec<ToolDef>>)>>,
}

impl Shared {
    pub fn new(opts: Options, rights: Rights, authz: Arc<dyn Authorizer>) -> Shared {
        Shared { opts, rights, confirms: Default::default(), authz, catalog: Mutex::new(None) }
    }

    /// The estate's tools (read again after [`CATALOG_TTL`]).
    pub fn tools(&self) -> Arc<Vec<ToolDef>> {
        let mut g = self.catalog.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, t)) = g.as_ref() {
            if at.elapsed() < CATALOG_TTL {
                return t.clone();
            }
        }
        let (t, faults) = crate::estate::tools(&self.opts.ao_home, &self.opts.families);
        for f in faults {
            eprintln!("aoex mcp: {f} — left out");
        }
        let t = Arc::new(t);
        *g = Some((Instant::now(), t.clone()));
        t
    }

    /// Is the tool offered at all (its class, the setting, its dry run)?
    pub fn offered(&self, t: &ToolDef) -> bool {
        match t.class {
            Class::Read => true,
            Class::Change => self.opts.changes && t.dry_run != DryRun::None,
        }
    }

    /// THE TOOLS `user` SEES.
    pub fn visible(&self, user: &str, view: &View) -> Vec<ToolDef> {
        self.tools().iter().filter(|t| self.offered(t) && view.allows(user, &t.permission, &t.object())).cloned().collect()
    }
}

/// One connection's server: shared state, and whose it is.
#[derive(Clone)]
pub struct AoMcp {
    shared: Arc<Shared>,
    /// Over stdio: the caller, fixed when the server started.
    stdio: Option<Caller>,
}

/// What the HTTP gate admitted a request with (in its extensions).
#[derive(Debug, Clone)]
pub struct Admitted {
    pub caller: Caller,
    pub token: String,
}

impl AoMcp {
    pub fn stdio(shared: Arc<Shared>, caller: Caller) -> AoMcp {
        AoMcp { shared, stdio: Some(caller) }
    }

    pub fn http(shared: Arc<Shared>) -> AoMcp {
        AoMcp { shared, stdio: None }
    }

    /// Who asks, and with which session.
    fn who(&self, ctx: &RequestContext<RoleServer>) -> Result<(Caller, Session), ErrorData> {
        if let Some(c) = &self.stdio {
            return Ok((c.clone(), Session::Inherit));
        }
        ctx.extensions
            .get::<axum::http::request::Parts>()
            .and_then(|p| p.extensions.get::<Admitted>())
            .map(|a| (a.caller.clone(), Session::Token(a.token.clone())))
            .ok_or_else(|| ErrorData::invalid_request("no admitted session on this request", None))
    }
}

fn text(t: impl Into<String>) -> ContentBlock {
    ContentBlock::text(t)
}

/// The rmcp tool of a tool definition.
pub fn mcp_tool(t: &ToolDef) -> Tool {
    let mut ann = ToolAnnotations::new().read_only(t.class == Class::Read).idempotent(t.class == Class::Read).open_world(false);
    if t.class == Class::Change {
        ann = ann.destructive(t.destructive);
    }
    let mut tool = Tool::new(t.name.clone(), t.description.clone(), Arc::new(t.schema.clone())).with_annotations(ann);
    if !t.title.is_empty() {
        tool = tool.with_title(t.title.clone());
    }
    tool
}

/// The answer of a run, for the assistant.
fn answer(t: &ToolDef, o: &exec::Outcome, dry: bool, confirm: Option<&str>) -> CallToolResult {
    let mut body = String::new();
    if dry {
        body.push_str("DRY RUN — nothing was changed.\n");
    }
    body.push_str(&o.stdout);
    if !o.stderr.trim().is_empty() {
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body.push_str(&o.stderr);
    }
    if o.code != 0 {
        body.push_str(&format!("\n(`{}` ended with exit {})", t.command(), o.code));
    }
    if let Some(c) = confirm {
        body.push_str(&format!("\nTo run it for real: call {} again with the same arguments and \"confirm\": \"{c}\" (good for {} s, once).", t.name, crate::confirm::TTL.as_secs()));
    }
    let mut r = if o.code == 0 { CallToolResult::success(vec![text(body)]) } else { CallToolResult::error(vec![text(body)]) };
    let mut s = Map::new();
    s.insert("command".into(), json!(t.command()));
    s.insert("exit".into(), json!(o.code));
    s.insert("dry_run".into(), json!(dry));
    if let Some(c) = confirm {
        s.insert(CONFIRM.into(), json!(c));
    }
    if let Ok(v @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(o.stdout.trim()) {
        s.insert("output".into(), v);
    }
    r.structured_content = Some(Value::Object(s));
    r
}

fn refused(why: impl Into<String>) -> CallToolResponse {
    CallToolResult::error(vec![text(why)]).into()
}

impl AoMcp {
    /// A CALL: find the tool the caller may call, build its command line, run it.
    pub async fn call(&self, name: &str, args: Map<String, Value>, caller: &Caller, session: &Session) -> CallToolResponse {
        let view = self.shared.rights.view();
        let tools = self.shared.tools();
        let Some(t) = tools.iter().find(|t| t.name == name) else {
            return refused(format!("no tool {name} on this server (tools/list names them)"));
        };
        if !self.shared.offered(t) {
            return refused(match t.class {
                Class::Change if !self.shared.opts.changes => format!("{name} changes state: change commands are not offered here (the setting aoex.mcp.changes is deny)"),
                _ => format!("{name} has no dry run: it is not offered as a tool"),
            });
        }
        if !view.allows(&caller.user, &t.permission, &t.object()) {
            return refused(format!("access refused: {}", view.why_not(&caller.user, &t.permission, &t.object())));
        }
        let confirm = args.get(CONFIRM).and_then(Value::as_str).map(str::to_string);
        let body: Map<String, Value> = args.iter().filter(|(k, _)| k.as_str() != CONFIRM).map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut call = match command_spec::rest::call::build(&t.family, &t.activity, &Value::Object(body.clone())) {
            Ok(c) => c,
            Err(e) => return refused(format!("{name}: {}", e.message())),
        };
        let missing = command_spec::rest::call::missing(&t.activity, &call, &[]);
        if !missing.is_empty() {
            return refused(format!("{name}: missing {}", missing.join(", ")));
        }
        call.hand_on_approval(&t.activity);
        let timeout = self.shared.opts.timeout;
        match (t.class, confirm) {
            (Class::Read, _) => answer(t, &exec::run(&t.family, &call.argv, false, session, timeout).await, false, None).into(),
            (Class::Change, None) => {
                let o = exec::run(&t.family, &call.argv, true, session, timeout).await;
                let token = (o.code == 0).then(|| self.shared.confirms.issue(&t.name, &body, &caller.user));
                answer(t, &o, true, token.as_deref()).into()
            }
            (Class::Change, Some(c)) => match self.shared.confirms.take(&c, &t.name, &body, &caller.user) {
                Ok(()) => answer(t, &exec::run(&t.family, &call.argv, false, session, timeout).await, false, None).into(),
                Err(why) => refused(why),
            },
        }
    }

    /// THE RESOURCES the caller may read: `(uri, family, resource)`.
    fn resources(&self, user: &str, view: &View) -> Vec<(String, String, crate::catalog::OverlayResource)> {
        let home = &self.shared.opts.ao_home;
        let visible = self.shared.visible(user, view);
        let mut out = Vec::new();
        for f in crate::estate::families(home, &self.shared.opts.families) {
            let Some(o) = crate::estate::overlay(home, &f, &mut Vec::new()) else { continue };
            for r in o.resources {
                let ok = match &r.command {
                    // a command's answer: only for whom the command is a visible read
                    Some(c) => {
                        let words: Vec<String> = c.split_whitespace().map(str::to_string).collect();
                        visible.iter().any(|t| t.family == f && t.path == words && t.class == Class::Read)
                    }
                    // a document of the family: whoever may read the family
                    None => view.allows(user, "read", &format!("ao:{f}")),
                };
                if ok {
                    out.push((format!("ao://{f}/{}", r.name), f.clone(), r));
                }
            }
        }
        out
    }
}

impl ServerHandler for AoMcp {
    fn get_info(&self) -> ServerConfig {
        let changes = if self.shared.opts.changes {
            "Change commands are offered: each runs first as a dry run that answers with a confirm token; the same call with that token runs it."
        } else {
            "Only read commands are offered (the setting aoex.mcp.changes is deny)."
        };
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new("ao", env!("AO_RELEASE")).with_title("AO — the families' commands"))
            .with_instructions(format!(
                "Every tool is an AO command (`aoex <family> <command> --param value`), shown as far as your rights reach. {changes} \
                 For observability start with obsv_query_signals (one query language over logs, spans and metrics; the resource \
                 ao://obsv/query-language explains it, ao://obsv/metrics and ao://obsv/labels name what the store holds)."
            ))
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, ctx: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        let (caller, _) = self.who(&ctx)?;
        let view = self.shared.rights.view();
        Ok(ListToolsResult::with_all_items(self.shared.visible(&caller.user, &view).iter().map(mcp_tool).collect()))
    }

    async fn call_tool(&self, request: CallToolRequestParams, ctx: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        let (caller, session) = self.who(&ctx)?;
        Ok(self.call(&request.name, request.arguments.unwrap_or_default(), &caller, &session).await)
    }

    async fn list_resources(&self, _request: Option<PaginatedRequestParams>, ctx: RequestContext<RoleServer>) -> Result<ListResourcesResult, ErrorData> {
        let (caller, _) = self.who(&ctx)?;
        let view = self.shared.rights.view();
        let items = self
            .resources(&caller.user, &view)
            .into_iter()
            .map(|(uri, _, r)| {
                let mut res = Resource::new(uri, r.name.clone()).with_description(r.description.trim().to_string());
                if let Some(t) = &r.title {
                    res = res.with_title(t.clone());
                }
                res.with_mime_type(r.mime.clone().unwrap_or_else(|| if r.command.is_some() { "application/json".into() } else { "text/markdown".into() }))
            })
            .collect();
        Ok(ListResourcesResult::with_all_items(items))
    }

    async fn read_resource(&self, request: ReadResourceRequestParams, ctx: RequestContext<RoleServer>) -> Result<ReadResourceResponse, ErrorData> {
        let (caller, session) = self.who(&ctx)?;
        let view = self.shared.rights.view();
        let Some((uri, family, r)) = self.resources(&caller.user, &view).into_iter().find(|(u, _, _)| *u == request.uri) else {
            return Err(ErrorData::resource_not_found(format!("no resource {} for you (resources/list names them)", request.uri), None));
        };
        let body = match (&r.command, &r.file) {
            (Some(c), _) => {
                let mut call: Vec<String> = c.split_whitespace().map(str::to_string).collect();
                call.extend(r.args.iter().cloned());
                let o = exec::run(&family, &call, false, &session, self.shared.opts.timeout).await;
                if o.code != 0 {
                    return Err(ErrorData::internal_error(format!("`aoex {family} {}` ended with exit {}: {}", call.join(" "), o.code, o.stderr.trim()), None));
                }
                o.stdout
            }
            (None, Some(file)) => {
                let path = self.shared.opts.ao_home.join(&family).join(file);
                let text = std::fs::read_to_string(&path).map_err(|e| ErrorData::internal_error(format!("{}: {e}", path.display()), None))?;
                match &r.section {
                    Some(s) => crate::catalog::md_section(&text, s).ok_or_else(|| ErrorData::internal_error(format!("{}: no section {s}", path.display()), None))?,
                    None => text,
                }
            }
            (None, None) => return Err(ErrorData::internal_error(format!("{uri}: the family's MCP file names neither a file nor a command"), None)),
        };
        Ok(ReadResourceResult::new(vec![ResourceContents::text(body, uri)]).into())
    }
}
