//! THE TOOLS — derived, never written per family: every installed family's
//! command spec (`$AO_HOME/<family>/specs/run/cli/cli.yaml`) made into the
//! activity catalog the REST API is made of (`command_spec::rest::catalog`),
//! each runnable activity one tool:
//!
//! * its NAME `<family>_<word>_<word>` (`obsv_query_signals`);
//! * its CLASS — a READ or a CHANGE — by the dry-run registry's record of the
//!   command (`class: read|change`, ao `specs/catalogs/dry-run.yaml`), else
//!   by the router's own classifier (`command_spec::dry_run::is_read`); a
//!   command that is no run (`serve`, `watch`, a generator) is no tool;
//! * its PERMISSION — what the router asks of the caller for it: the
//!   family's declaration (`command_spec::access::declared_permission`),
//!   else `read` for a read-only path and `run` otherwise;
//! * its DRY RUN — the registry's `how` (`own`, `generic`, `pending`,
//!   `none`); a change without one (`none`) is never offered;
//! * its DESCRIPTION — the family's MCP file (`specs/run/mcp/tools.yaml`:
//!   the tools an assistant should reach for first, said for an assistant),
//!   else the command's own help;
//! * its INPUT SCHEMA — the command's parameters as JSON Schema (types,
//!   choices, musts); the family-wide options (`--profile`, `--kv-path`, …)
//!   and the router's `--dry-run` are left out.
//!
//! Pure: the files are read by the caller ([`crate::estate`]).

use std::collections::BTreeMap;

use command_spec::rest::catalog::{Activity, Catalog, NoCards, Param};
use command_spec::CommandSpec;
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// A tool's class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Changes nothing: offered by default, runs directly.
    Read,
    /// Changes state: offered only with `aoex.mcp.changes = allow`, and then
    /// always as a dry run first.
    Change,
}

impl Class {
    pub fn word(self) -> &'static str {
        match self {
            Class::Read => "read",
            Class::Change => "change",
        }
    }
}

/// How a change previews itself (the dry-run registry's `how`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DryRun {
    /// The command declares `--dry-run` and implements it.
    Own,
    /// The router's `--dry-run` previews it (also `pending`).
    Generic,
    /// No dry run makes sense: never offered as a tool.
    None,
}

/// The name of the confirm argument of a change tool.
pub const CONFIRM: &str = "confirm";

/// One tool.
#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub family: String,
    pub path: Vec<String>,
    pub class: Class,
    pub permission: String,
    pub dry_run: DryRun,
    pub destructive: bool,
    /// Named in the family's MCP file: listed first.
    pub featured: bool,
    pub title: String,
    pub description: String,
    pub schema: Map<String, Value>,
    pub activity: Activity,
}

impl ToolDef {
    /// The command line as typed: `aoex obsv query signals`.
    pub fn command(&self) -> String {
        format!("aoex {} {}", self.family, self.path.join(" "))
    }

    /// The rights object of the command (`ao:<family>:command:<a>/<b>`).
    pub fn object(&self) -> String {
        command_spec::rights::command_object(&self.family, &self.path)
    }
}

/// THE DRY-RUN REGISTRY, the part read here: its command records.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub commands: Vec<Record>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Record {
    pub family: String,
    pub command: String,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub how: Option<String>,
}

impl Registry {
    pub fn parse(text: &str) -> Result<Registry, String> {
        serde_yaml::from_str(text).map_err(|e| e.to_string())
    }

    /// The record of `family`'s command `path` (words; two words in either order).
    pub fn record(&self, family: &str, path: &[String]) -> Option<&Record> {
        let fwd = path.join(" ");
        let rev = (path.len() == 2).then(|| format!("{} {}", path[1], path[0]));
        self.commands.iter().find(|r| {
            let c = r.command.split_whitespace().collect::<Vec<_>>().join(" ");
            r.family == family && (c == fwd || rev.as_deref() == Some(c.as_str()))
        })
    }
}

/// A FAMILY'S MCP FILE (`specs/run/mcp/tools.yaml`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Overlay {
    #[serde(default)]
    pub tools: Vec<OverlayTool>,
    #[serde(default)]
    pub resources: Vec<OverlayResource>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OverlayTool {
    /// The command's words (`query signals`).
    pub command: String,
    #[serde(default)]
    pub title: Option<String>,
    pub description: String,
}

/// A resource: a section of an installed document, or a read command's answer.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OverlayResource {
    /// The resource's name (`query-language`): its URI is `ao://<family>/<name>`.
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    pub description: String,
    /// A file below the family's installed tree (`docs/md/commands.md`) …
    #[serde(default)]
    pub file: Option<String>,
    /// … from the heading that starts with this text to the next heading of
    /// its level (the whole file without it).
    #[serde(default)]
    pub section: Option<String>,
    /// Or a READ command of the family (`list metrics`), run for the caller.
    #[serde(default)]
    pub command: Option<String>,
    /// The command's arguments (`["--output", "json"]`).
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub mime: Option<String>,
}

impl Overlay {
    pub fn parse(text: &str) -> Result<Overlay, String> {
        serde_yaml::from_str(text).map_err(|e| e.to_string())
    }

    fn tool(&self, path: &[String]) -> Option<(usize, &OverlayTool)> {
        let p = path.join(" ");
        self.tools.iter().enumerate().find(|(_, t)| t.command.split_whitespace().collect::<Vec<_>>().join(" ") == p)
    }
}

/// The families never offered: the dispatcher's own surface (its words are
/// top-level, `aoex install …`) and the platform family's.
pub const NOT_OFFERED: &[&str] = &["aoex", "ao", "mcp"];

/// The tool name of `family`'s command `path`.
pub fn tool_name(family: &str, path: &[String]) -> String {
    let mut n = String::from(family);
    for w in path {
        n.push('_');
        n.push_str(w);
    }
    n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

/// The class of a command: the registry's record, else the router's classifier;
/// `None` = no run (a standing service, a generator) — no tool.
pub fn class_of(family: &str, path: &[String], reg: Option<&Registry>) -> Option<Class> {
    use command_spec::dry_run::{is_read, verb_class, Class as V};
    if verb_class(path) == V::NotARun || path.iter().any(|w| LIVE.contains(&w.as_str())) {
        return None;
    }
    if let Some(c) = reg.and_then(|r| r.record(family, path)).and_then(|r| r.class.as_deref()) {
        return Some(if c.trim() == "read" { Class::Read } else { Class::Change });
    }
    Some(if is_read(family, path) { Class::Read } else { Class::Change })
}

/// The words of a command that follows live until stopped (`tail logs`):
/// no tool — a tool's call ends with its answer.
pub const LIVE: &[&str] = &["tail", "follow"];

/// How a change previews itself.
pub fn dry_run_of(family: &str, path: &[String], reg: Option<&Registry>) -> DryRun {
    match reg.and_then(|r| r.record(family, path)).and_then(|r| r.how.as_deref()).map(str::trim) {
        Some("own") => DryRun::Own,
        Some("none") => DryRun::None,
        _ => DryRun::Generic,
    }
}

/// The words that destroy (a tool's `destructiveHint`).
const DESTROYS: &[&str] = &["delete", "remove", "purge", "drop", "prune", "uninstall", "wipe", "destroy", "erase", "reset", "dispose", "retire"];

/// The JSON Schema of one parameter.
fn param_schema(p: &Param) -> Value {
    let one = |ty: &str| -> Value {
        let mut s = Map::new();
        match ty {
            "switch" | "bool" => {
                s.insert("type".into(), json!("boolean"));
            }
            "int" | "count" => {
                s.insert("type".into(), json!("integer"));
            }
            "uint" => {
                s.insert("type".into(), json!("integer"));
                s.insert("minimum".into(), json!(0));
            }
            "float" | "number" => {
                s.insert("type".into(), json!("number"));
            }
            _ => {
                s.insert("type".into(), json!("string"));
                if !p.possible_values.is_empty() {
                    s.insert("enum".into(), json!(p.possible_values));
                }
            }
        }
        Value::Object(s)
    };
    let mut s = if p.values.len() > 1 {
        json!({"type": "array", "items": {"type": "string"}, "minItems": p.values.len(), "maxItems": p.values.len()})
    } else if p.repeatable && p.ty != "switch" {
        json!({"type": "array", "items": one(&p.ty)})
    } else {
        one(&p.ty)
    };
    let mut d = p.help.clone().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(def) = &p.default {
        if !d.is_empty() {
            d.push(' ');
        }
        d.push_str(&format!("(default: {def})"));
    }
    if p.values.len() > 1 {
        d.push_str(&format!(" Values in order: {}.", p.values.join(" ")));
    }
    if !d.trim().is_empty() {
        s["description"] = json!(d.trim());
    }
    s
}

/// The family-wide options and the router's own flags: no tool parameter.
fn left_out(p: &Param) -> bool {
    p.from == "family" || matches!(p.name.as_str(), "dry-run" | "help" | "version" | "elapsed" | "agent" | "human")
}

/// THE INPUT SCHEMA of an activity (and the confirm of a change).
pub fn input_schema(a: &Activity, class: Class) -> Map<String, Value> {
    let mut props = Map::new();
    let mut required: Vec<String> = Vec::new();
    for p in a.params.iter().filter(|p| !left_out(p)) {
        props.insert(p.name.clone(), param_schema(p));
        if p.must && p.from != "card" {
            required.push(p.name.clone());
        }
    }
    for p in &a.positionals {
        let item = json!({"type": "string"});
        let mut s = if p.repeatable { json!({"type": "array", "items": item}) } else { item };
        if let Some(h) = &p.help {
            s["description"] = json!(h.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        props.insert(p.name.clone(), s);
        if p.must {
            required.push(p.name.clone());
        }
    }
    if class == Class::Change {
        props.insert(
            command_spec::rest::call::APPROVAL_KEY.into(),
            json!({"type": "string", "description": "A four-eyes command's approval: the id another account granted for exactly this call."}),
        );
        props.insert(
            CONFIRM.into(),
            json!({"type": "string", "description": "Leave out on the first call: the command then runs as a DRY RUN and the answer carries a confirm token. Give that token, with the same arguments, to run it for real."}),
        );
    }
    let mut s = Map::new();
    s.insert("type".into(), json!("object"));
    s.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        s.insert("required".into(), json!(required));
    }
    s.insert("additionalProperties".into(), json!(false));
    s
}

fn squeeze(t: &str) -> String {
    t.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// THE TOOLS OF ONE FAMILY. `permission` answers the family's declared
/// permission of a command (`None`: the router's default).
pub fn family_tools(
    spec: &CommandSpec,
    overlay: Option<&Overlay>,
    reg: Option<&Registry>,
    permission: &dyn Fn(&[String]) -> Option<String>,
) -> Vec<ToolDef> {
    let family = spec.family.clone();
    if NOT_OFFERED.contains(&family.as_str()) {
        return Vec::new();
    }
    let cat = Catalog::build(spec, &NoCards);
    let mut out = Vec::new();
    // a group of commands is no tool, its commands are
    let is_group = |path: &[String]| {
        let mut n = &spec.commands;
        for w in path {
            match n.subcommands.get(w) {
                Some(c) => n = c,
                None => return false,
            }
        }
        !n.subcommands.is_empty()
    };
    for a in cat.activities.into_iter().filter(|a| a.runnable && a.children.is_empty() && !is_group(&a.path)) {
        let Some(class) = class_of(&family, &a.path, reg) else { continue };
        let dry_run = dry_run_of(&family, &a.path, reg);
        let perm = permission(&a.path).unwrap_or_else(|| command_spec::access::card_needs(None, &a.path, &[]).permission);
        let featured = overlay.and_then(|o| o.tool(&a.path));
        let about = a.about.clone().map(|t| squeeze(&t)).unwrap_or_default();
        let mut description = match featured {
            Some((_, t)) => squeeze(&t.description),
            None => squeeze(a.about_long.as_deref().unwrap_or(&about)),
        };
        if description.chars().count() > 2000 {
            description = description.chars().take(2000).collect::<String>() + " …";
        }
        description.push_str(&format!("\n\nAO command: `aoex {family} {}`.", a.path.join(" ")));
        if class == Class::Change {
            description.push_str(" It CHANGES state: the first call is a dry run that says what would change and returns a confirm token; call again with the same arguments and `confirm` to run it.");
        }
        let title = featured.and_then(|(_, t)| t.title.clone()).unwrap_or_else(|| about.lines().next().unwrap_or("").to_string());
        let destructive = class == Class::Change && a.path.iter().any(|w| DESTROYS.contains(&w.as_str()));
        out.push(ToolDef {
            name: tool_name(&family, &a.path),
            family: family.clone(),
            path: a.path.clone(),
            class,
            permission: perm,
            dry_run,
            destructive,
            featured: featured.is_some(),
            title,
            description,
            schema: input_schema(&a, class),
            activity: a,
        });
    }
    // the family's featured tools first, in its file's order; then by name
    let rank: BTreeMap<String, usize> = overlay
        .map(|o| o.tools.iter().enumerate().map(|(i, t)| (t.command.split_whitespace().collect::<Vec<_>>().join(" "), i)).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| {
        let ra = rank.get(&a.path.join(" ")).copied().unwrap_or(usize::MAX);
        let rb = rank.get(&b.path.join(" ")).copied().unwrap_or(usize::MAX);
        ra.cmp(&rb).then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// The section of a markdown text that starts at the heading beginning with
/// `start` (after its `#`s), up to the next heading of the same or a higher
/// level; `None` when no heading starts so.
pub fn md_section(text: &str, start: &str) -> Option<String> {
    let level = |l: &str| l.chars().take_while(|c| *c == '#').count();
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| level(l) > 0 && l.trim_start_matches('#').trim().starts_with(start.trim()))?;
    let lv = level(lines[at]);
    let end = lines[at + 1..].iter().position(|l| (1..=lv).contains(&level(l))).map_or(lines.len(), |i| at + 1 + i);
    Some(lines[at..end].join("\n").trim_end().to_string() + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &str = r#"
family: obsv
binary: aoex-obsv
parameters:
  profile:
    help: a profile
    type: string
    global: true
commands:
  query:
    about: 'Query'
    commands:
      signals:
        about: ONE QUERY LANGUAGE
        parameters:
          query:
            help: the query
            type: string
            required: true
          range:
            help: how far back
            type: string
            default: 1h
          newest:
            help: newest first
            type: bool
            possible_values: ['true', 'false']
          dry-run:
            help: no
  apply:
    about: Apply
    commands:
      retention:
        about: Apply the retention
        parameters:
          tenant:
            type: string
  delete:
    about: Delete
    commands:
      rule:
        about: Delete a rule
        parameters:
          rule:
            type: string
            required: true
  ingest:
    about: Ingest
    commands:
      serve:
        about: Run the listener
  map:
    about: Map
    commands:
      services:
        about: The service map
"#;

    fn spec() -> CommandSpec {
        CommandSpec::load_str(SPEC).unwrap()
    }

    fn tools(overlay: Option<&Overlay>, reg: Option<&Registry>) -> Vec<ToolDef> {
        family_tools(&spec(), overlay, reg, &|p: &[String]| (p == ["delete", "rule"]).then(|| "change".to_string()))
    }

    fn find<'a>(t: &'a [ToolDef], name: &str) -> &'a ToolDef {
        t.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", t.iter().map(|t| &t.name).collect::<Vec<_>>()))
    }

    #[test]
    fn a_command_is_a_tool_named_by_family_and_words() {
        let t = tools(None, None);
        let q = find(&t, "obsv_query_signals");
        assert_eq!(q.path, ["query", "signals"]);
        assert_eq!(q.command(), "aoex obsv query signals");
        assert_eq!(q.object(), "ao:obsv:command:query/signals");
        assert_eq!(tool_name("obsv", &["poll".into(), "job-runs".into()]), "obsv_poll_job-runs");
    }

    #[test]
    fn a_standing_service_and_a_live_tail_are_no_tools() {
        let t = tools(None, None);
        assert!(t.iter().all(|t| t.path != ["ingest", "serve"] && t.path != ["ingest"]), "nor the group above it");
        assert_eq!(class_of("obsv", &["tail".into(), "logs".into()], None), None);
        assert_eq!(class_of("obsv", &["list".into(), "traces".into()], None), Some(Class::Read));
    }

    #[test]
    fn reads_and_changes_by_the_routers_classifier_and_the_registry() {
        let t = tools(None, None);
        assert_eq!(find(&t, "obsv_query_signals").class, Class::Read);
        assert_eq!(find(&t, "obsv_apply_retention").class, Class::Change);
        assert_eq!(find(&t, "obsv_delete_rule").class, Class::Change);
        assert!(find(&t, "obsv_delete_rule").destructive);
        // `map` is no read word: the registry's record says it is one
        assert_eq!(find(&t, "obsv_map_services").class, Class::Change);
        let reg = Registry::parse("commands:\n- {family: obsv, command: map services, class: read, how: generic}\n- {family: obsv, command: apply retention, how: none}\n").unwrap();
        let t = tools(None, Some(&reg));
        assert_eq!(find(&t, "obsv_map_services").class, Class::Read);
        assert_eq!(find(&t, "obsv_apply_retention").dry_run, DryRun::None);
        assert_eq!(find(&t, "obsv_delete_rule").dry_run, DryRun::Generic);
    }

    #[test]
    fn the_permission_is_the_routers() {
        let t = tools(None, None);
        // declared by the family
        assert_eq!(find(&t, "obsv_delete_rule").permission, "change");
        // the default: `query` is no read-only word of the router → run
        assert_eq!(find(&t, "obsv_query_signals").permission, "run");
        assert_eq!(find(&t, "obsv_map_services").permission, "run");
    }

    #[test]
    fn the_schema_says_types_musts_and_leaves_the_routers_flags_out() {
        let t = tools(None, None);
        let s = &find(&t, "obsv_query_signals").schema;
        let props = s["properties"].as_object().unwrap();
        assert_eq!(props["query"]["type"], "string");
        assert_eq!(props["newest"]["type"], "boolean");
        assert!(props["range"]["description"].as_str().unwrap().contains("(default: 1h)"));
        assert!(!props.contains_key("dry-run"), "the router's flag");
        assert!(!props.contains_key("profile"), "a family-wide option");
        assert!(!props.contains_key(CONFIRM), "a read has no confirm");
        assert_eq!(s["required"], json!(["query"]));
        assert_eq!(s["additionalProperties"], json!(false));
        let c = &find(&t, "obsv_apply_retention").schema["properties"];
        assert!(c.get(CONFIRM).is_some() && c.get("approval").is_some());
    }

    #[test]
    fn the_familys_file_describes_and_orders_its_tools() {
        let o = Overlay::parse("tools:\n- command: map services\n  title: Service map\n  description: |\n    Who calls whom.\n- command: query signals\n  description: The one query language.\n").unwrap();
        let t = tools(Some(&o), None);
        assert_eq!(t[0].name, "obsv_map_services");
        assert_eq!(t[1].name, "obsv_query_signals");
        assert!(t[0].featured && t[1].featured && !t[2].featured);
        assert_eq!(t[0].title, "Service map");
        assert!(t[1].description.starts_with("The one query language."));
        assert!(t[1].description.contains("`aoex obsv query signals`"));
        // without the file: the command's own help
        let t = tools(None, None);
        assert!(find(&t, "obsv_query_signals").description.starts_with("ONE QUERY LANGUAGE"));
    }

    #[test]
    fn the_dispatchers_own_surface_is_not_offered() {
        let s = CommandSpec::load_str("family: aoex\nbinary: aoex\ncommands:\n  list:\n    about: x\n    commands:\n      plugins:\n        about: y\n").unwrap();
        assert!(family_tools(&s, None, None, &|_: &[String]| None).is_empty());
    }

    #[test]
    fn a_markdown_section_up_to_the_next_heading_of_its_level() {
        let md = "# T\n## 3b. other\nb\n## 3c. The query language\nthe text\n### sub\nmore\n## 3d. next\nno\n";
        let s = md_section(md, "3c.").unwrap();
        assert!(s.starts_with("## 3c. The query language\nthe text\n### sub\nmore"));
        assert!(!s.contains("3d."));
        assert!(md_section(md, "9z.").is_none());
    }
}
