# ao-aoex — the AO family executor (`aoex`)

**One entrypoint for the whole family: `aoex <verb> [args…]`.** `aoex`
is a kubectl-style dispatcher — it resolves the verb to an `aoex-<verb>`
plugin binary and runs it with the remaining args passed through
verbatim — as a child that receives the SIGTERM/SIGINT/SIGHUP sent to
`aoex` and, on Linux, dies with `aoex` (PR_SET_PDEATHSIG), so killing
`aoex` never leaves a family command running. It carries **zero product dependencies**: the verbs (`obsv`,
`wfen`, `pkmg`, `disc`, `extr`, …) are separate binaries discovered on disk,
so the executor never has to know about, or compile against, any product.
This is the spine of the AO family — `ao` is the family, `aoex` is how
you drive it.

> **substrate · platform** · surfaces: **CLI** (`aoex`) + **library**

## Surfaces

- **CLI** — the `aoex` binary: `aoex <verb> …` dispatches; `aoex list
  plugins` shows discovered + well-known verbs; `aoex plugin path <verb>`
  prints the resolved binary. Agent mode (JSON help/output) is
  auto-detected via the shared `base-cli-common` conventions. The
  provider form (D17): `aoex <family> prvd …` is
  rewritten to `aoex-prvd <family> …` before dispatch — the family's
  providers, one implementation (`aoex-prvd`); a family named like a
  prvd verb (`list`, `check`, …) is refused.
- **Renamed families** — a renamed family is refused by its old name
  (exit 2, "renamed to <new>"), with the new command; nothing runs. The
  old names:
  - `dvop` (now `sdlc`)
  - `vmcs` (now `vift`)
  - `vmmg` (now `vvft`)
  - `csmg` (now `vcft`)
  - `ilcm` (now `iclc`)
  - `iasm` (now `icas`)
  - `isvm` (now `icsv`)
  - `isvf` (now `ifsv`)
  - `iasf` (now `ifas`)
  - `ictp` (now `ictm`)
- **Estate verbs** — `aoex install <family>
  [category…]`, and `uninstall`, `update`, `verify` the same way:
  `aoex install prot` runs the sdlc family's `install` card
  (`specs/run/wf/base/install.yaml`, found under `$AO_HOME/sdlc`, else
  `$AO_FLEET_ROOT/sdlc`)
  through the workflow engine — `aoex wfen
  workflow run --file <card> --param FAMILY=prot --param
  DEPLOY_CATEGORY=host` — so the run is recorded like every engine run;
  the card calls the family's deploy driver. The family must be one of
  the fleet registry (`REPOS.toml`; retired and embedded families are
  not installable). **`aoex install ao` is refused** (exit 2): the
  platform family is installed from its checkout, with the driver's
  verb-first form `scripts/aoex.sh install ao` — which takes every
  family, ao included. No family may be named like an estate verb (a
  test gates it, as it gates the prvd verbs).
  **Several families in one call**: `aoex install pkmg prot wfen [category…]` — every leading
  word that names a family is one, the rest is the category — or
  `aoex install --all`; one card per family in dependency order
  (`family-deps.yaml`, reversed for `uninstall`), stopping at the first
  failure unless `--keep-going`, with a summary line (ok / failed / not
  run). Each family still brings its own closure (the driver's
  `--install-deps`, default true).
- **The install module's words** — `aoex families …` and `aoex licence …`
  run `aoex-sdlc families|licence …` (the sdlc family), and so do the
  install gate of `aoex install` and the on-demand install of a family
  that is not installed (`aoex-sdlc install admit | on-demand`).
- **The router's words of every family** — `aoex <family> list | show | open | delete results`, `set | get policy`, `run benchmark [all | <name>…] [--dry-run] [KEY=VALUE…]` and `list benchmarks` are answered by the family binary's shared router (ao-clap `command_spec`), so `aoex` passes them on like any call. `run benchmark` runs the family's `specs/bench/<name>.yaml` through the workflow engine (`aoex ao run benchmark storage --dry-run`).
- **Library** — the `aoex` crate exposes the resolution API
  (`resolve`, `Env`, `Source`, `list_plugins`, `WELL_KNOWN_PLUGINS`) so a
  product can build a **nested** dispatcher of its own (e.g. `ao-disc`'s
  `aoex-disc-dispatch`).

## Resolution order

`aoex <verb>` looks for `aoex-<verb>` (`.exe` on Windows), first match wins:

1. **`$AO_PLUGIN_DIR/aoex-<verb>`** — env override (dev/test).
2. **Platform install dir** — `/opt/ao/bin` (Linux/macOS) /
   `%ProgramFiles%\AOmation\AO\bin` (Windows).
3. **The running `aoex`'s own directory** — kubectl-style "look next to
   me" (so `./target/debug/aoex wfen` finds `./target/debug/aoex-wfen`).
4. **`$PATH`.**

## Suites

A suite is a collection of products; its commands are the merge of all its products' commands (user 2026-11-12):

- `aoex <suite> <command> …` runs the product that has the command; `aoex <suite> <product> <command> …` names the product.
- A suite in the suite is followed down to its products.
- A command two products have is refused, naming both.
- `aoex <suite>` lists the merged commands with their products.
- A suite that still has a command of its own (an old install, a suite that holds code) keeps its own commands; the others go to its products.
- `aoex <suite> list products` (or `products list`) is the router's word of every suite, a suite with a command of its own included: the suite's member products — from the registry, never a list kept anywhere — with their short text, edition, class (open, open + closed part, closed), installed or not and the version, their daemons, their dashboard health and their GUI port; `--json` for a program. The GUI daemon answers it (`aoex fgui list products --suite <suite>`): the same rows the suite's Products view shows.
- The benchmarks (`run benchmark`, `list benchmarks`, in either order and number) are the router's words of every family (ao-clap `command_spec::bench`), never a product's `run` or `list`: a suite with a command of its own answers them itself; otherwise they are refused, and the refusal names `aoex <suite> <product> run benchmark` for each product.
- Membership is the registry's (`offering = "suite"`, the members' `suite =` in `REPOS.toml`); a product's commands are its spec's (`specs/run/cli/cli.yaml`).

## Layout

Layout follows [`../ao/LAYOUT-conventions.md`](../ao/LAYOUT-conventions.md).
Kind: **Executor** — so it carries only a minimal `specs/deploy/docker/` image
(the dispatcher binary) and no committed `man/`: the dispatcher parses argv
by hand (kubectl-style), so there is no clap command tree for `clap_mangen`
to render.

```
ao-aoex/
├── Cargo.toml         single-crate workspace
├── Makefile           build / test / install / fmt / clippy / examples
├── src/lib.rs         resolution API (resolve / Env / Source / list_plugins)
├── src/bin/aoex.rs   the aoex dispatcher binary
├── tests/dispatch.rs  integration tests (temp plugin binaries)
├── deploy/
│   └── docker/Dockerfile  minimal dispatcher-binary image
├── scripts/
│   ├── install.sh     install the aoex binary → $PREFIX/bin
│   └── install-bin.sh install a prebuilt aoex binary → $PREFIX/bin
└── specs/example/
    └── 01-dispatch-introspect.sh   standalone dispatcher commands (smoke test)
```

## Dependencies / Dependents

This repo (the AO family executor — `aoex` dispatches every family's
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

Not part of the workflow graph as a node — every `aoex <verb> …` edge
in that graph runs *through* this dispatcher; the repo itself
integrates through the Rust graph only.

## Build / test

```sh
cargo build --workspace
cargo test  --workspace
```

## Polyrepo integration

HOW the Rust graph above is wired mechanically: `ao-aoex` resolves
`base-cli-common` from `ao-base` by git tag; a gitignored
`.cargo/config.toml` `[patch]` redirects it at the working
`../base` checkout for co-development (standalone clones fetch the
tag). The executor is its own repo rather than a binary buried in a
Library.
