# aoex — the AO family executor (`aoex`)

**One entrypoint for the whole family: `aoex <family> [args…]`.** `aoex`
is a kubectl-style dispatcher — it resolves the family to its `aoex-<family>`
plugin binary and runs it with the remaining args passed through
verbatim, as a child that receives the SIGTERM/SIGINT/SIGHUP sent to
`aoex` and, on Linux, dies with `aoex` (PR_SET_PDEATHSIG), so killing
`aoex` never leaves a family command running. It carries **zero product dependencies**: the commands (`obsv`,
`wfen`, `pkgm`, `disc`, `extr`, …) are separate binaries discovered on disk,
so the executor never has to know about, or compile against, any product.
This is the spine of the AO family — `ao` is the family, `aoex` is how
you drive it.

> **substrate · platform** · surfaces: **CLI** (`aoex`) + **library**

## Surfaces

- **CLI** — the `aoex` binary: `aoex <family> …` dispatches; `aoex list
  plugins` shows discovered + well-known commands; `aoex plugin path <family>`
  prints the resolved binary. Agent mode (JSON help/output) is
  auto-detected via the shared `base-cli-common` conventions. The
  provider form (D17): `aoex <family> prvd …` is
  rewritten to `aoex-prvd <family> …` before dispatch — the family's
  providers, one implementation (`aoex-prvd`); a family named like a
  prvd command (`list`, `check`, …) is refused.
- **Renamed families** — a renamed family is refused by its old name
  (exit 2, "renamed to <new>"), with the new command; nothing runs. The
  old names:
  - `dvop` (now `sdlc`), `user` (now `usrm`), `fgui` (now `guip`), `pkmg` (now `pkgm`), `ctnr` (now `pkct`), `uars` and `idas` (now `iams`)
  - a family renamed most recently still runs under its old name, with a notice that names the new one
- **Estate commands** — `aoex <family> install [--category <category>]` and
  `aoex <family> uninstall`; `aoex update --family <family>`, and `verify`, `rebuild`, `build` the same way:
  `aoex prot install` runs the sdlc family's `install` card
  (`specs/run/wf/base/install.yaml`, found under `$AO_HOME/sdlc`, else
  `$AO_FLEET_ROOT/sdlc`)
  through the workflow engine — `aoex wfen
  workflow run --file <card> --param FAMILY=prot --param
  DEPLOY_CATEGORY=host` — so the run is recorded like every engine run;
  the card calls the family's deploy driver. `--category` names the
  deploy category (default `host`), `--component` a component of it
  (repeated for more); the driver's own options come last and are handed on.
  The family must be one of
  the fleet registry (`REPOS.toml`; retired and embedded families are
  not installable). **`aoex install --family ao` is refused** (exit 2): the
  platform family is installed from its checkout, with the driver's
  action-first form `scripts/aoex.sh install ao` — which takes every
  family, ao included. No family may be named like an estate command (a
  test gates it, as it gates the prvd commands).
  **One family, three equal forms**: `aoex prot install` = `aoex install prot` =
  `aoex install --family prot`, and the same for `uninstall`. They are one call, with the
  same options: the right, the approval and the recorded run are the same.
  Use the first one for one family, `--family` repeated for several, `--all true` for every family.
  The families `sdlc` and `prvd` have commands of these names themselves, so they are named by `--family` only.
  `update`, `verify`, `rebuild` and `build` always take `--family`: `aoex <family> verify` may be
  a command of the family itself.
  **From an artifact repository**: `aoex install --install-from package --repository <address> --release <tag>`,
  also on an empty server; afterwards `aoex update --all true --release <tag>` for the whole installation,
  the platform included, and `--family <family>` for one. No engine carries these calls.
  **Several families in one call**: `aoex install --family pkgm --family prot --family wfen [--category <category>]` — or
  `aoex install --all true`; one card per family in dependency order
  (`family-deps.yaml`, reversed for `uninstall`), stopping at the first
  failure unless `--keep-going true`, with a summary line (ok / failed / not
  run). Each family still brings its own closure (the driver's
  `--install-deps`, default true).
  **The former form** — several families or the category as positional words, a switch
  without its value — is refused with a message that names today's
  form (`specs/run/cli/former.yaml`).
- **The install module's words** — `aoex families …` and `aoex licence …`
  run `aoex-sdlc families|licence …` (the sdlc family), and so do the
  install gate of `aoex install` and the on-demand install of a family
  that is not installed (`aoex-sdlc check admission | install on-demand`).
- **The router's words of every family** — `aoex <family> list | show | open | delete results` and `set | get policy` are answered by the family binary's shared router (clap `command_spec`), so `aoex` passes them on like any call. The benchmarks are the family bnch's: `aoex bnch run --benchmark <name> --family <family>`, `aoex bnch list`.
- **The MCP server** — `aoex mcp serve [--transport stdio|http]` runs `ao-mcp`
  (crate `mcp/`, installed beside `aoex`): one MCP server for every family, the
  installed families' commands as tools by the caller's rights; read commands
  by default, change commands only with the setting `aoex.mcp.changes = allow`
  and then always as a dry run first; HTTP only over TLS and for signed-in
  sessions. `aoex mcp list tools` shows what the caller would see
  ([`docs/md/mcp.md`](docs/md/mcp.md)).
- **Library** — the `aoex` crate exposes the resolution API
  (`resolve`, `Env`, `Source`, `list_plugins`, `WELL_KNOWN_PLUGINS`) so a
  product can build a **nested** dispatcher of its own.

## Query

- `aoex --query <expression> <family> <command> …` asks the family for JSON (`AO_OUTPUT=json`), reads what it prints — one JSON document, or JSON lines as their list — and prints what the expression selects, as JSON on one line: every family at once, through the dispatcher.
- The expression is a JMESPath subset (the language of `az --query` and `aws --query`): `a.b.c`, `"quoted"`, `@`, `[0]`, `[-1]`, `[*]`, `[]` (flatten), `*` (object values), `[?cond]` (filter), `[a, b]`, `{x: a, y: b}`, `|` (ends a projection).
- Conditions: `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`, `( )`; literals `'text'`, `` `json` ``, numbers.
- Functions: `length`, `keys`, `values`, `sort`, `join`, `contains`, `starts_with`, `max`, `min`, `sum`, `to_string`.
- An expression that does not parse is exit 2 before anything runs; a failed command's output is printed unchanged with its exit code; output that is no JSON is exit 1.
- Example: `aoex --query "changes[?kind=='node'].name" estm list changes`.

## Shell completion

- `aoex completion bash|zsh|fish|powershell` writes the shell's tab completion script to stdout.
- bash: `source <(aoex completion bash)`, or the output saved as `/etc/bash_completion.d/aoex`.
- zsh: `source <(aoex completion zsh)`, or saved as `_aoex` in `$fpath`.
- fish: `aoex completion fish > ~/.config/fish/completions/aoex.fish`.
- PowerShell: `aoex completion powershell | Out-String | Invoke-Expression`, or the output in `$PROFILE`.
- The script hands the typed words to the hidden `aoex __complete <words…>`, which prints one candidate per line.
- The first word: aoex's own commands and every family the dispatcher resolves (and the shipped well-known names).
- aoex's own commands complete their words: `list plugins`, `plugin list|path <family>`, `completion <shell>`, the estate commands' flags, the family after `install` and `uninstall`, a `--family` value, a `--category` value.
- A family completes from its own command line, read from the binary's hidden `gen-specs-cli` (the seam `--ask` reads): its command words, then its flags, after a flag its enumeration.
- The family's command line is cached per binary version (size and modification time) in `$AO_HOME/cache/completion/<family>-<size>-<mtime>.yaml`; a new binary replaces the old cache file.
- Completion never runs a family command; a family that does not describe itself completes nothing and the shell falls back to file names.

## Did you mean

- A family that is neither resolvable nor installable on demand is still exit 127 with the searched places, and the line under it names the nearest families and aoex commands: `did you mean `aoex prot`?`.
- A family command that fails as a usage error (exit 2) on a command word its command tree does not know gets a line naming the nearest words of that level: `did you mean `aoex demo list accounts`?`; the family's own error stays above it.
- The command tree is the family's own (its `gen-specs-cli`, the cache of the completion).
- Near: the optimal-string-alignment distance (a swap of two neighbours counts one) at most 1 for a word of up to three letters, at most 2 for a longer one, or the word a prefix of at least three letters; at most three names, nearest first.
- JSON errors (agent mode, `AO_ERRORS=json`) get no prose line.

## Plugin integrity

- `aoex plugin record [--family <family>]… [--dry-run true]` writes the SHA-256 digest of every resolvable family binary — or of the ones named, merged with the others already recorded — to `$AO_HOME/config/aoex/plugins.sha256`, one `<hex>  aoex-<family>` line each (the `sha256sum` format).
- `aoex plugin verify [--family <family>]… [--strict true]` prints one line per plugin: name, `ok` · `changed` · `unrecorded` · `missing`, path; exit 1 when one is changed, or unrecorded with `--strict true`. A line on stderr counts them (`84 plugin(s): 84 ok, 0 changed, 0 unrecorded, 0 missing`). When no binary was compared with a recorded digest — nothing is recorded — it says `NOTHING IS VERIFIED` and exits 1: a check that checked nothing is no success; `aoex plugin record` records the digests.
- The setting `aoex.plugins.verify` (`AO_AOEX_PLUGINS_VERIFY`, or `$AO_HOME/config/aoex/plugins.env`): `command` (default — only `aoex plugin verify` checks) or `dispatch` (every dispatch checks the family binary first; a changed one is refused, exit 126; an unrecorded one runs).
- With the default nothing is checked at dispatch.

## Catalogue search

- `aoex families search <word>… [--class suite|product|substrate|commons|utility] [--output json]` lists the installable families of the fleet registry (`REPOS.toml`, retired, embedded and fleet tooling left out) whose name, short name, description, suite, class, edition or kind holds every word, case ignored.
- One line per family: name, class, edition, suite, `installed` or `-`, description; `--output json` (or agent mode) gives the same as a JSON list.
- `aoex <family> install` installs a hit; the other `aoex families` words stay the install module's (sdlc).

## User aliases

- `aoex alias set <name> --command "<family> <command> …"` keeps a command line under a short name for the account; `aoex <name> [more words]` runs `aoex <command> [more words]`.
- The aliases are the account's preferences (cfgs: `$AO_DATA/ao/guip-prefs/<account>.json`, key `aoex.aliases`, mode 0600); the account is the session's, or the operating-system user on an estate without accounts.
- An alias never shadows: `set` refuses aoex's own commands, a family the dispatcher resolves or knows by name, and every family of the registry; at dispatch a resolvable family wins over an alias of the same name.
- An alias expands once: an alias in an alias is not followed.
- `aoex alias list`, `aoex alias delete <name>`; every change takes `--dry-run true`.

## Named contexts

- A context names an estate (`AO_HOME`), its data (`AO_DATA`), a session file (`AO_SESSION_FILE`) and a fleet root (`AO_FLEET_ROOT`) together — kubectl's contexts, the AWS profiles.
- Each is a file `<name>.env` (mode 0600) in `AO_CONTEXTS_DIR`, else `~/.ao/contexts` — per person, beside the command-line session file `~/.ao/session`.
- The current context is named in the file `current` there, or by `AO_CONTEXT=<name>` for one call (`AO_CONTEXT=none`: none).
- At every call the dispatcher sets the current context's keys the environment does not carry — a value in the environment wins — before it reads the estate's `config/ao.env`; a plugin sees that estate, its data and its session.
- `aoex context list` (current marked `*`), `aoex context show [<name>]` (a key the environment overrides is said), `aoex context use <name>|none`, `aoex context add <name> --home <dir> [--data <dir>] [--session-file <file>] [--fleet-root <dir>]`, `aoex context remove <name>`.
- Every change takes `--dry-run true`; a context name is letters, digits, `.`, `_`, `-`.

## Notice of a newer release

- After a command, once a day, at a terminal (stderr) and never in agent mode, the dispatcher says when a newer AO release than its own is available.
- The newest release is the first line of a file, never read from the network: `aoex.notice.source` (`AO_AOEX_NOTICE_SOURCE`, or `$AO_HOME/config/aoex/notice.env`), default `$AO_HOME/config/aoex/newest-release`, written by `aoex sdlc verify repository` (the newest release that is signed and whole), the estate's release rollout or a mirror.
- `aoex.notice.enabled` (`AO_AOEX_NOTICE_ENABLED`): `true` (default) or `false`.
- The day it was said is remembered per person in `~/.ao/notice-day` (`AO_NOTICE_STAMP`).

## Resolution order

`aoex <family>` looks for `aoex-<family>` (`.exe` on Windows), first match wins:

1. **`$AO_PLUGIN_DIR/aoex-<family>`** — env override (dev/test).
2. **The install dir** — `$AO_HOME/bin`; without `AO_HOME`, `/opt/ao/bin`
   (Linux/macOS) or `%ProgramFiles%\AOmation\AO\bin` (Windows).
3. **The running `aoex`'s own directory** — kubectl-style "look next to
   me" (so `./target/debug/aoex wfen` finds `./target/debug/aoex-wfen`).
4. **`$PATH`.**

## Suites

A suite's commands are the union of its members' commands — its products, substrates and tools — grouped by task:

- The members: the families whose `suite` in `REPOS.toml` names the suite, the substrates that are operations of those, the suite itself when it has a command of its own (vift, acds), and the members `op/ao/specs/catalogs/suites.yaml` lists with the reason each belongs.
- `aoex <suite>` (also `help`, `--help`) shows the members — installed or not, with `aoex install --family <member>` for one that is not — then every group (the task: for mobs watch, investigate, alert, report, configure) with each member's commands in it.
- `aoex <suite> --output json` is the same listing as JSON; the suite's GUI window reads it.
- `aoex <suite> <member> <command> …` runs the member's command, always.
- A member's name that is also the first word of another member's command (in eams the member work, and wlph's `work done`, `work history`): where the words after the name are no command of the named member and the words with the name are the command of exactly one other member, that member's command runs (`aoex eams work done …` is wlph's; `aoex eams work create order …` stays work's).
- `aoex <suite> <command> …` runs the one member that has the command; the suite's own command comes first; the longest command decides.
- A command two members have is refused, naming both forms (`aoex mobs moni get policy …` or `aoex mobs ntfr get policy …`).
- A command of a member that is not installed is refused with that member and its install command.
- The two syntax orders (`aoex vift vm start …`) and the other number of the object go to the product whose spec has the command.
- A suite in the suite is followed down to its products.
- Commands of a member that no group takes are shown under "Other": nothing is lost; the gate check-suites keeps that list empty.
- `aoex <suite> list products` (or `products list`) is the router's word of every suite: the suite's member products — with their short text, edition, class, installed or not and the version, their daemons, their dashboard health and their GUI port; `--json` for a program. The GUI daemon answers it (`aoex guip list products --suite <suite>`).
- `aoex <suite> list policies` (or `policies list`) is the router's word of every suite too: one view of the rules every member keeps — each installed member that has `get policy` answers it, one section per member; `--output json` gives one object (the member → its answer); reading only, a change stays the member's own `set policy`.
- A suite has no benchmark words: the benchmarks are the family bnch's (`aoex bnch run | list --family <product>`).
- The grouping is computed by `fndn_prim::suites`, one reader for aoex, the GUI and the gate.

## Platforms

- The dispatcher resolves Windows paths and `.exe` names; the child's death with the dispatcher (PR_SET_PDEATHSIG) is Linux only; the fleet runs on RHEL 10.
- No run on Windows or macOS is recorded yet; it is prepared as the CI job `platforms` (`.github/workflows/ci.yml`, started by hand: workflow_dispatch): build and `cargo test -p aoex` on `macos-latest` and `windows-latest`, the bash scenarios on macOS, the log kept as the run's artifact `platform-run-<os>`.
- The integration tests `lib/tests/dispatch.rs` and `lib/tests/signals.rs` are Unix only; a Windows run builds and runs the unit tests.
- A Windows build needs the dependencies to build there: `cfgs-lib` sets Unix file modes without a `cfg(unix)` guard (`stores.rs`, `save_prefs`) — the first Windows run names every such place.

## Layout

Layout follows [`../ao/LAYOUT-conventions.md`](../ao/LAYOUT-conventions.md).
Kind: **Executor** — so it carries only a minimal `specs/deploy/docker/` image
(the dispatcher binary). The dispatcher parses argv by hand (kubectl-style),
so its man pages (`lib/man/`) do not come from a clap command tree.

```
ao-aoex/
├── Cargo.toml         workspace: lib/ (the dispatcher) and mcp/ (the MCP server ao-mcp)
├── Makefile           build / test / install / fmt / clippy / examples
├── lib/src/lib.rs     resolution API (resolve / Env / Source / list_plugins)
├── lib/src/bin/aoex.rs  the dispatcher; its parts in lib/src/bin/aoex/
├── lib/man/           the man pages
├── lib/tests/         integration tests (temp plugin binaries, signals)
├── mcp/               the MCP server
├── scripts/aoex.sh    the driver: build, test, install, verify
└── specs/             settings, command line, deploy, examples, tests
```

## Dependencies / Dependents

This repo (the AO family executor — `aoex` dispatches every family's
CLI but is not a product family itself) sits in two dependency graphs.
Edge convention in both: an edge points dependency → dependent, so
dependencies are in-neighbours and dependents out-neighbours.

**The Rust graph** — repos (families) importing each other's crates by
git tag:

- **rust-dependencies:** `base` (`base-cli-common`: agent mode, JSON help),
  `clap` (`command-spec`), `cfgs` (the layers of a setting), `fndn`
  (`fndn-prim`, `fndn-tls`) and `usrl` (the session file). No product
  dependencies.
- **rust-dependents:** none.

Not part of the workflow graph as a node — every `aoex <family> …` edge
in that graph runs *through* this dispatcher; the repo itself
integrates through the Rust graph only.

## Build / test

```sh
cargo build --workspace
cargo test  --workspace
```

## Polyrepo integration

HOW the Rust graph above is wired mechanically: `ao-aoex` resolves
its dependencies by git tag; a gitignored
`.cargo/config.toml` `[patch]` redirects them at the working
sibling checkouts for co-development (standalone clones fetch the
tags). The executor is its own repo rather than a binary buried in a
Library.

## Diagrams

- Every picture below is generated by `aoex diag` from a source AO holds — never drawn by hand; `aoex diag export --docs` on this page redraws them, and the fleet gate check-doc-diagrams fails on a stale one.
- The terms: a DAG (directed acyclic graph) has arrows one way and no path that comes back — a card, a build order, a chain; a DG (directed graph) may have one — the families' needs, a network, a state machine.

- As a UML component: what it uses, what uses it, the daemons it ships.

<!-- diag:view uml_component_aoex -->
![UML: aoex — components](docs/diagrams/types/uml_component_aoex.svg)
