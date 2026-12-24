//! WHAT THE SERVER READS OF THE ESTATE: the installed families' command
//! specs and MCP files, the dry-run registry, and the settings of
//! `aoex.mcp.*` — the files, under `$AO_HOME` (`fndn_prim::place`).

use std::path::{Path, PathBuf};

use crate::catalog::{family_tools, Overlay, Registry, ToolDef};

/// The estate's roots now.
pub fn roots() -> fndn_prim::place::Roots {
    fndn_prim::place::Roots::now()
}

/// A family's installed cli spec.
pub fn spec_path(ao_home: &Path, family: &str) -> PathBuf {
    ao_home.join(family).join("specs/run/cli/cli.yaml")
}

/// A family's MCP file (the tools it describes for an assistant, its resources).
pub fn overlay_path(ao_home: &Path, family: &str) -> PathBuf {
    ao_home.join(family).join("specs/run/mcp/tools.yaml")
}

/// THE DRY-RUN REGISTRY: the installed platform family's, else that of the
/// fleet checkout `$AO_FLEET_ROOT` (`op/ao`).
pub fn registry_path(ao_home: &Path) -> Option<PathBuf> {
    let installed = ao_home.join("ao/specs/catalogs/dry-run.yaml");
    if installed.is_file() {
        return Some(installed);
    }
    let fleet = std::env::var_os("AO_FLEET_ROOT").map(PathBuf::from)?;
    [fleet.join("op/ao/specs/catalogs/dry-run.yaml"), fleet.join("ao/specs/catalogs/dry-run.yaml")].into_iter().find(|p| p.is_file())
}

/// The families whose commands are offered: the installed ones (each with a
/// cli spec), narrowed to `only` when it names any.
pub fn families(ao_home: &Path, only: &[String]) -> Vec<String> {
    let mut fams: Vec<String> = match command_spec::rights::installed_families(ao_home) {
        Some(f) => f,
        // nothing installed (a development estate): every family with a spec
        None => std::fs::read_dir(ao_home).map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default(),
    };
    fams.retain(|f| spec_path(ao_home, f).is_file() && (only.is_empty() || only.contains(f)));
    fams.sort();
    fams.dedup();
    fams
}

/// THE TOOLS OF THE ESTATE, with what could not be read (one line each).
pub fn tools(ao_home: &Path, only: &[String]) -> (Vec<ToolDef>, Vec<String>) {
    let mut faults = Vec::new();
    let reg = registry_path(ao_home).and_then(|p| match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| Registry::parse(&t)) {
        Ok(r) => Some(r),
        Err(e) => {
            faults.push(format!("{}: {e}", p.display()));
            None
        }
    });
    let mut out = Vec::new();
    for f in families(ao_home, only) {
        let spec = match command_spec::CommandSpec::load_path(&spec_path(ao_home, &f)) {
            Ok(s) => s,
            Err(e) => {
                faults.push(format!("{}: {e}", spec_path(ao_home, &f).display()));
                continue;
            }
        };
        let overlay = overlay(ao_home, &f, &mut faults);
        let perm = |p: &[String]| command_spec::access::declared_permission(ao_home, &f, p);
        out.extend(family_tools(&spec, overlay.as_ref(), reg.as_ref(), &perm));
    }
    (out, faults)
}

/// A family's MCP file, parsed (`None`: it has none).
pub fn overlay(ao_home: &Path, family: &str, faults: &mut Vec<String>) -> Option<Overlay> {
    let p = overlay_path(ao_home, family);
    let text = std::fs::read_to_string(&p).ok()?;
    match Overlay::parse(&text) {
        Ok(o) => Some(o),
        Err(e) => {
            faults.push(format!("{}: {e}", p.display()));
            None
        }
    }
}

// ── THE SETTINGS (catalogue: specs/configs/settings.yaml) ──────────────

/// The file of the `aoex.mcp.*` settings, under `$AO_HOME`.
pub const SETTINGS_FILE: &str = "config/aoex/mcp.env";

/// `aoex.mcp.changes`: `deny` (default) | `allow`.
pub const CHANGES_ENV: &str = "AO_AOEX_MCP_CHANGES";
/// `aoex.mcp.families`: the families offered (blank-separated; empty = all).
pub const FAMILIES_ENV: &str = "AO_AOEX_MCP_FAMILIES";
/// `aoex.mcp.tls-cert`, `aoex.mcp.tls-key`: the HTTP listener's certificate chain and key.
pub const TLS_CERT_ENV: &str = "AO_AOEX_MCP_TLS_CERT";
pub const TLS_KEY_ENV: &str = "AO_AOEX_MCP_TLS_KEY";
/// `aoex.mcp.timeout`: the seconds a tool's command may take.
pub const TIMEOUT_ENV: &str = "AO_AOEX_MCP_TIMEOUT";

/// A setting: the environment, else its line in the settings file.
pub fn setting(ao_home: &Path, env: &str) -> Option<String> {
    if let Some(v) = std::env::var(env).ok().filter(|v| !v.trim().is_empty()) {
        return Some(v.trim().to_string());
    }
    let text = std::fs::read_to_string(ao_home.join(SETTINGS_FILE)).ok()?;
    fndn_prim::envfile::value(&text, env).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Are change commands offered (`aoex.mcp.changes = allow`)? Anything else is `deny`.
pub fn changes_allowed(ao_home: &Path) -> bool {
    setting(ao_home, CHANGES_ENV).is_some_and(|v| v == "allow")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_from_the_file_and_the_environment_wins() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("config/aoex")).unwrap();
        std::fs::write(d.path().join(SETTINGS_FILE), "AO_AOEX_MCP_FAMILIES=\"obsv moni\"\nAO_AOEX_MCP_TIMEOUT=30\n").unwrap();
        assert_eq!(setting(d.path(), FAMILIES_ENV).as_deref(), Some("obsv moni"));
        assert_eq!(setting(d.path(), "AO_AOEX_MCP_NOSUCH"), None);
        assert!(!changes_allowed(d.path()), "deny unless the setting says allow");
    }

    #[test]
    fn the_tools_of_an_estate_from_its_installed_specs() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        std::fs::create_dir_all(h.join("obsv/specs/run/cli")).unwrap();
        std::fs::create_dir_all(h.join("obsv/specs/run/mcp")).unwrap();
        std::fs::write(spec_path(h, "obsv"), "family: obsv\nbinary: aoex-obsv\ncommands:\n  show:\n    about: Show\n    commands:\n      trace:\n        about: One trace\n").unwrap();
        std::fs::write(overlay_path(h, "obsv"), "tools:\n- command: show trace\n  description: A trace as a tree.\n").unwrap();
        std::fs::create_dir_all(h.join("moni/specs/run/cli")).unwrap();
        std::fs::write(spec_path(h, "moni"), "family: moni\nbinary: aoex-moni\ncommands:\n  list:\n    about: List\n    commands:\n      checks:\n        about: The checks\n").unwrap();
        std::fs::create_dir_all(h.join("nospec")).unwrap();
        assert_eq!(families(h, &[]), ["moni", "obsv"]);
        assert_eq!(families(h, &["obsv".into()]), ["obsv"]);
        let (t, faults) = tools(h, &[]);
        assert!(faults.is_empty(), "{faults:?}");
        let names: Vec<&str> = t.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["moni_list_checks", "obsv_show_trace"]);
        assert!(t[1].description.starts_with("A trace as a tree."));
    }
}
