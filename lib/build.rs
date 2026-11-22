//! THE RELEASE THE DISPATCHER WAS BUILT FROM (`aoex --version`): the cohort
//! tag of its checkout (`v1.0.86` → `1.0.86`; a build past the tag says how
//! far: `1.0.86-3-g1a2b3c4`). An installation builds from a checkout at the
//! cohort tag (deploy/host/fetch-family.sh); no git, no tag: the crate's own
//! version. Exported as AO_RELEASE.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let dir = std::env::var("CARGO_MANIFEST_DIR").ok()?;
    let out = Command::new("git").arg("-C").arg(&dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn main() {
    let release = git(&["describe", "--tags", "--match", "v[0-9]*"])
        .map(|t| t.trim_start_matches('v').to_string())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=AO_RELEASE={release}");
    println!("cargo:rerun-if-env-changed=AO_RELEASE");
    // a new commit or tag changes the answer
    if let Some(gd) = git(&["rev-parse", "--absolute-git-dir"]) {
        println!("cargo:rerun-if-changed={gd}/HEAD");
        println!("cargo:rerun-if-changed={gd}/logs/HEAD");
    }
    if let Some(common) = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]) {
        println!("cargo:rerun-if-changed={common}/packed-refs");
        println!("cargo:rerun-if-changed={common}/refs/tags");
    }
}
