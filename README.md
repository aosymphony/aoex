# ao-aoctl — the AO family executor (`aoctl`)

**One entrypoint for the whole family: `aoctl <verb> [args…]`.** `aoctl`
is a kubectl-style dispatcher — it resolves the verb to an `aoctl-<verb>`
plugin binary and execs it with the remaining args passed through
verbatim. It carries **zero product dependencies**: the verbs (`obsv`,
`wfen`, `inpk`, `disc`, `extr`, …) are separate binaries discovered on disk,
so the executor never has to know about, or compile against, any product.
This is the spine of the AO family — `ao` is the family, `aoctl` is how
you drive it.

> **Executor** · surfaces: **CLI** (`aoctl`) + **library**

## Surfaces

- **CLI** — the `aoctl` binary: `aoctl <verb> …` dispatches; `aoctl plugin
  list` shows discovered + well-known verbs; `aoctl plugin path <verb>`
  prints the resolved binary. Agent mode (JSON help/output) is
  auto-detected via the shared `base-cli-common` conventions.
- **Library** — the `aoctl` crate exposes the resolution API
  (`resolve`, `Env`, `Source`, `list_plugins`, `WELL_KNOWN_PLUGINS`) so a
  product can build a **nested** dispatcher of its own (e.g. `ao-disc`'s
  `aoctl-disc-dispatch`).

## Resolution order

`aoctl <verb>` looks for `aoctl-<verb>` (`.exe` on Windows), first match wins:

1. **`$AO_PLUGIN_DIR/aoctl-<verb>`** — env override (dev/test).
2. **Platform install dir** — `/opt/ao/bin` (Linux/macOS) /
   `%ProgramFiles%\AOmation\AO\bin` (Windows).
3. **The running `aoctl`'s own directory** — kubectl-style "look next to
   me" (so `./target/debug/aoctl wfen` finds `./target/debug/aoctl-wfen`).
4. **`$PATH`.**

## Layout

Layout follows [`../ao-ao/LAYOUT-conventions.md`](../ao-ao/LAYOUT-conventions.md).
Kind: **Executor** — so it carries only a minimal `specs/deploy/docker/` image
(the dispatcher binary) and no committed `man/`: the dispatcher parses argv
by hand (kubectl-style), so there is no clap command tree for `clap_mangen`
to render.

```
ao-aoctl/
├── Cargo.toml         single-crate workspace
├── Makefile           build / test / install / fmt / clippy / examples
├── src/lib.rs         resolution API (resolve / Env / Source / list_plugins)
├── src/bin/aoctl.rs   the aoctl dispatcher binary
├── tests/dispatch.rs  integration tests (temp plugin binaries)
├── deploy/
│   └── docker/Dockerfile  minimal dispatcher-binary image
├── scripts/
│   ├── install.sh     install the aoctl binary → $PREFIX/bin
│   └── install-bin.sh install a prebuilt aoctl binary → $PREFIX/bin
└── specs/example/
    └── 01-dispatch-introspect.sh   standalone dispatcher commands (smoke test)
```

## Dependencies / Dependents

This repo (the AO family executor — `aoctl` dispatches every family's
CLI but is not a product family itself) sits in two dependency graphs.
Edge convention in both: an edge points dependency → dependent, so
dependencies are in-neighbours and dependents out-neighbours.

**The Rust graph** — repos (families) importing each other's crates by
git tag:

- **rust-dependencies:** `ao-base` only — `base-cli-common` (shared
  agent-mode / JSON-help CLI conventions). No product or domain
  dependencies.
- **rust-dependents:** `ao-disc` (the `disc` family — its plugin
  crates reuse the resolution API to build a nested per-product
  dispatcher).

Not part of the workflow graph as a node — every `aoctl <verb> …` edge
in that graph runs *through* this dispatcher; the repo itself
integrates through the Rust graph only.

## Build / test

```sh
cargo build --workspace
cargo test  --workspace
```

## Polyrepo integration

HOW the Rust graph above is wired mechanically: `ao-aoctl` resolves
`base-cli-common` from `ao-base` by git tag; a gitignored
`.cargo/config.toml` `[patch]` redirects it at the working
`../ao-base` checkout for co-development (standalone clones fetch the
tag). Split out of `ao-base` on 2026-06-06 so the executor is its own
repo rather than a binary buried in a Library.
