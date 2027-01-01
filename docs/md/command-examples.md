---
kind: reference
title: AOEX — examples of every command
---

# AOEX: examples of every command

24 commands, 59 examples. Find the task in the list, copy the call, change the names.

Names, paths and addresses are examples (`example.com`, `192.0.2.x`, `/srv/demo`). A secret is always a reference (`safe://…`, `file:…`, `env:…`), never a value.

What stands behind an example:

- **tested in** a scenario: the test suite runs a call with these parameters; names and paths are replaced here. *Needs the real system* means the scenario runs only where that system is present.
- **checked against the command's parameters**: every name and value is accepted, but nobody ran this call in a test.

Every parameter of a command: `aoex aoex <command> --help`. The tests: [`tests.md`](tests.md).

## Find a task

**Look** (see, changing nothing)

| You want to | Command |
|---|---|
| List the account's aliases | [`alias list`](#aoex-alias-list) |
| List the contexts, the current one marked | [`context list`](#aoex-context-list) |
| Show a context's keys | [`context show`](#aoex-context-show) |
| The tools the caller would see, one line each | [`mcp list tools`](#aoex-mcp-list-tools) |
| List the resolvable family plugins with source and maturity | [`list plugins`](#aoex-list-plugins) |

**Check** (judge whether it is right)

| You want to | Command |
|---|---|
| Verify a family on this host's AO estate | [`verify`](#aoex-verify) |

**Run** (start or steer work)

| You want to | Command |
|---|---|
| Serve the families' commands as MCP tools | [`mcp serve`](#aoex-mcp-serve) |

**Make & delete** (AO makes something new, or deletes it)

| You want to | Command |
|---|---|
| Delete an alias | [`alias delete`](#aoex-alias-delete) |
| Build a family on this host's AO estate | [`build`](#aoex-build) |
| Rebuild a family on this host's AO estate | [`rebuild`](#aoex-rebuild) |
| Generate a signing keypair for a package | [`keygen`](#aoex-keygen) |
| Translate the fleet's texts | [`translate`](#aoex-translate) |

**Add & remove** (an existing thing in or out of a list)

| You want to | Command |
|---|---|
| Add or replace a context | [`context add`](#aoex-context-add) |
| Remove a context | [`context remove`](#aoex-context-remove) |

**Change** (change something that exists)

| You want to | Command |
|---|---|
| Set an alias | [`alias set`](#aoex-alias-set) |

**Install** (put software in place or take it away)

| You want to | Command |
|---|---|
| Install a family on this host's AO estate | [`install`](#aoex-install) |
| Uninstall a family on this host's AO estate | [`uninstall`](#aoex-uninstall) |
| Update a family on this host's AO estate | [`update`](#aoex-update) |

**Settings & reference** (read or set the setup)

| You want to | Command |
|---|---|
| Make a context the current one | [`context use`](#aoex-context-use) |
| Print the resolved path of one plugin | [`plugin path`](#aoex-plugin-path) |
| Record the SHA-256 digests of the family binaries | [`plugin record`](#aoex-plugin-record) |
| The installable families holding every word, installed or not | [`families search`](#aoex-families-search) |
| Check every family binary against its recorded SHA-256 digest | [`plugin verify`](#aoex-plugin-verify) |
| Write the tab completion script of a shell | [`completion`](#aoex-completion) |

## Look

### aoex alias list

**List the account's aliases**

```sh
aoex alias list
```

Tested in [`alias`](../../specs/test/cli/alias.sh).

### aoex context list

**List the contexts, the current one marked**

```sh
aoex context list
```

Tested in [`context`](../../specs/test/cli/context.sh).

### aoex context show

**Show a context's keys**

```sh
aoex context show
```

Tested in [`context`](../../specs/test/cli/context.sh).

### aoex mcp list tools

**The tools the caller would see, one line each**

```sh
aoex mcp list tools
```

Tested in [`mcp`](../../specs/test/cli/mcp.sh).

**The answer as JSON, for a script**

```sh
aoex mcp list tools --output json
```

Shows: `--output json`. Checked against the command's parameters.

### aoex list plugins

**List the resolvable family plugins with source and maturity**

```sh
aoex list plugins
```

Tested in [`plugins`](../../specs/test/cli/plugins.sh).

## Check

### aoex verify

**Verify a family on this host's AO estate**

```sh
aoex verify --family parq
```

Shows: `--family`. Tested in `sdlc:module-and-estate-verbs`.

**The deploy category; A component of the category**

```sh
aoex verify --family prot --category host --component all
```

Shows: `--category`, `--component`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**See what would happen, and change nothing**

```sh
aoex verify --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Checked against the command's parameters.

## Run

### aoex mcp serve

**Serve the families' commands as MCP tools**

```sh
aoex mcp serve
```

Checked against the command's parameters.

**For transport `http`; PORT of the HTTP listener**

```sh
aoex mcp serve \
  --transport http \
  --listen 127.0.0.1:8080 \
  --tls-cert /srv/demo/cert.pem \
  --tls-key /srv/demo/key.pem
```

Shows: `--transport http`, `--listen`, `--tls-cert`, `--tls-key`. Result: The text `serving https://`. Tested in [`mcp`](../../specs/test/cli/mcp.sh).

**For transport `stdio`: default**

```sh
aoex mcp serve --transport stdio
```

Shows: `--transport stdio`. Checked against the command's parameters.

## Make & delete

### aoex alias delete

**Delete an alias**

```sh
aoex alias delete demo
```

Checked against the command's parameters.

**See what would happen, and change nothing**

```sh
aoex alias delete pl --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`alias`](../../specs/test/cli/alias.sh).

### aoex build

**Build a family on this host's AO estate**

```sh
aoex build --family parq
```

Shows: `--family`. Result: The text `stub: build`. Tested in `sdlc:module-and-estate-verbs`.

**See what would happen, and change nothing**

```sh
aoex build --family prot --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**The deploy category**

```sh
aoex build --family ao-prot --category host
```

Shows: `--category`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

### aoex rebuild

**Rebuild a family on this host's AO estate**

```sh
aoex rebuild --family parq
```

Shows: `--family`. Result: The text `stub: rebuild`. Tested in `sdlc:module-and-estate-verbs`.

**The deploy category**

```sh
aoex rebuild --family prot --family pkgm --category host
```

Shows: `--category`. Result: The text `2 families — ok: pkgm prot`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**See what would happen, and change nothing**

```sh
aoex rebuild --family prot --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

### aoex keygen

**Generate a signing keypair for a package**

```sh
aoex keygen --package demo
```

Checked against the command's parameters.

### aoex translate

**Translate the fleet's texts**

```sh
aoex translate --status true --review false --lang de,fr
```

Shows: `--status true`, `--lang`. Result: `--estimate true` prints the cost per kind, language and engine and sends nothing; without `--yes true` a run stops after the estimate. Tested in [`translate`](../../specs/test/cli/translate.sh).

**Print the cost per kind, language and engine; for kind `messages`**

```sh
aoex translate --estimate true --set all --kind messages
```

Shows: `--estimate true`, `--set`, `--kind messages`. Result: The text `old form`. Tested in [`translate`](../../specs/test/cli/translate.sh).

**See what would happen, and change nothing**

```sh
aoex translate --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Checked against the command's parameters.

**For kind `gui`**

```sh
aoex translate --kind gui
```

Shows: `--kind gui`. Checked against the command's parameters.

**For kind `docs`**

```sh
aoex translate --kind docs
```

Shows: `--kind docs`. Checked against the command's parameters.

**For kind `all`**

```sh
aoex translate --kind all
```

Shows: `--kind all`. Checked against the command's parameters.

## Add & remove

### aoex context add

**Add or replace a context**

```sh
aoex context add prod --home /srv/demo/home
```

Tested in [`context`](../../specs/test/cli/context.sh).

**See what would happen, and change nothing**

```sh
aoex context add lab --home /srv/demo/home --data /srv/demo/data --dry-run true
```

Shows: `--data`, `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`context`](../../specs/test/cli/context.sh).

**The session file of this context**

```sh
aoex context add lab --home /srv/demo/home --data /srv/demo/data --session-file /srv/demo/session
```

Shows: `--session-file`. Tested in [`context`](../../specs/test/cli/context.sh).

### aoex context remove

**Remove a context**

```sh
aoex context remove lab
```

Tested in [`context`](../../specs/test/cli/context.sh).

**See what would happen, and change nothing**

```sh
aoex context remove lab --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`context`](../../specs/test/cli/context.sh).

## Change

### aoex alias set

**Set an alias**

```sh
aoex alias set pl --command 'prot list jobs --state '\''not done'\'''
```

Tested in [`alias`](../../specs/test/cli/alias.sh).

**See what would happen, and change nothing**

```sh
aoex alias set pl --command 'prot list jobs --state '\''not done'\''' --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`alias`](../../specs/test/cli/alias.sh).

## Install

### aoex install

**Install a family on this host's AO estate**

```sh
aoex install --family prot
```

Shows: `--family`. Result: The text `old form`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**The deploy category**

```sh
aoex install --family prot --family pkgm --category host
```

Shows: `--category`. Result: The text `2 families — ok: pkgm prot` and `old form`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**See what would happen, and change nothing**

```sh
aoex install --family prot --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**Install a family on this host's AO estate**

```sh
aoex install prot pkgm host '#' former-form: keep
```

Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**Its repositories, compiled here**

```sh
aoex install --install-from github
```

Shows: `--install-from github`. Checked against the command's parameters.

### aoex uninstall

**Uninstall a family on this host's AO estate**

```sh
aoex uninstall --all true
```

Shows: `--all true`. Result: The text `uninstall.yaml --param FAMILY=prot`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**See what would happen, and change nothing**

```sh
aoex uninstall --family parq --dry-run true
```

Shows: `--family`, `--dry-run true`. Result: The text `DRY RUN: nothing changed`. Tested in `sdlc:module-and-estate-verbs`.

**The deploy category**

```sh
aoex uninstall --category host
```

Shows: `--category`. Checked against the command's parameters.

### aoex update

**Update a family on this host's AO estate**

```sh
aoex update --family parq
```

Shows: `--family`. Result: The text `stub: update`. Tested in `sdlc:module-and-estate-verbs`.

**The deploy category**

```sh
aoex update --family ao-prot --category host
```

Shows: `--category`. Tested in [`estate-verbs`](../../specs/test/cli/estate-verbs.sh).

**See what would happen, and change nothing**

```sh
aoex update --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Checked against the command's parameters.

**Its repositories, compiled here**

```sh
aoex update --install-from github
```

Shows: `--install-from github`. Checked against the command's parameters.

**Finished programs from an artifact repository**

```sh
aoex update --install-from package
```

Shows: `--install-from package`. Checked against the command's parameters.

## Settings & reference

### aoex context use

**Make a context the current one**

```sh
aoex context use lab
```

Tested in [`context`](../../specs/test/cli/context.sh).

**See what would happen, and change nothing**

```sh
aoex context use lab --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`context`](../../specs/test/cli/context.sh).

### aoex plugin path

**Print the resolved path of one plugin**

```sh
aoex plugin path prot
```

Result: Resolve one family exactly as dispatch would and print the winning binary path — the quick answer to "which aoex-<fam> would actually run?". Tested in [`plugins`](../../specs/test/cli/plugins.sh).

### aoex plugin record

**Record the SHA-256 digests of the family binaries**

```sh
aoex plugin record
```

Result: Writes the digest of every resolvable family binary (or the ones named, merged with the others already recorded) to $AO_HOME/config/aoex/plugins.sha256 in the sha256sum format. Tested in [`integrity`](../../specs/test/cli/integrity.sh).

**Only one family**

```sh
aoex plugin record --family prot
```

Shows: `--family`. Tested in [`integrity`](../../specs/test/cli/integrity.sh).

**See what would happen, and change nothing**

```sh
aoex plugin record --dry-run true
```

Shows: `--dry-run true`. Result: What it would do; nothing is changed. Tested in [`integrity`](../../specs/test/cli/integrity.sh).

### aoex families search

**The installable families holding every word, installed or not**

```sh
aoex families search backup
```

Tested in [`catalogue`](../../specs/test/cli/catalogue.sh).

**The answer as JSON, for a script**

```sh
aoex families search backup --output json
```

Shows: `--output json`. Tested in [`catalogue`](../../specs/test/cli/catalogue.sh).

**For class `suite`**

```sh
aoex families search backup --class suite
```

Shows: `--class suite`. Tested in [`catalogue`](../../specs/test/cli/catalogue.sh).

### aoex plugin verify

**Check every family binary against its recorded SHA-256 digest**

```sh
aoex plugin verify --strict true
```

Shows: `--strict true`. Result: Exit 1 when one is changed (or, with --strict true, unrecorded). Tested in [`integrity`](../../specs/test/cli/integrity.sh).

**Only one family**

```sh
aoex plugin verify --family prot
```

Shows: `--family`. Checked against the command's parameters.

### aoex completion

**Write the tab completion script of a shell**

```sh
aoex completion bash
```

Tested in [`completion`](../../specs/test/cli/completion.sh).

## Without an example

None.
