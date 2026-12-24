---
kind: reference
topic: mcp
---

# The MCP server — `aoex mcp serve`

One MCP server for every family, in the shared router: the installed families' commands are its tools, shown and callable as far as the caller's rights reach.
It is the binary `ao-mcp`, installed beside `aoex`; the dispatcher runs it for `aoex mcp …` (the dispatcher itself carries no async runtime).
It is built on the official Rust MCP SDK, `rmcp` (Apache-2.0), without its default features (no `chrono`, no macros).

## Commands

| command | what it does |
|---|---|
| `aoex mcp serve [--transport stdio]` | serves MCP over stdio, as the account that starts it (its `aoex usrm login` session, else its OS account) |
| `aoex mcp serve --transport http [--listen ADDR] --tls-cert FILE --tls-key FILE [--allowed-host HOST]…` | serves streamable HTTP at `https://ADDR/mcp`: TLS only, every request with a signed-in session |
| `aoex mcp serve … --family FAMILY…` | offers only these families' commands |
| `aoex mcp list tools [--family FAMILY…] [--output text\|json]` | the tools the caller would see: name, class, permission, command |

Exit codes: 0 done, 2 a call that is no command (or the HTTP listener without its TLS files), 3 access refused, 1 the server could not run.

## The tools

- Every runnable command of an installed family's `specs/run/cli/cli.yaml` is a tool, named `<family>_<command words>` (`obsv_query_signals`, `obsv_poll_job-runs`).
- The dispatcher's own surface (`aoex`), the platform family (`ao`) and a command that is no run (`serve`, `watch`, a generator) are no tools.
- A tool's input schema is the command's parameters as JSON Schema: types, choices, musts; the family-wide options (`--profile`, `--kv-path`, …) and the router's `--dry-run` are left out.
- A tool's description is the family's MCP file's (below), else the command's own help; it always ends with the command line it runs.
- A tool runs as its command through the dispatcher — `aoex <family> <words> --param value …`, in the agent mode, without a terminal — and answers with its output and exit code (`isError` when the exit is not 0); JSON output is also the answer's structured content.
- A command may take `aoex.mcp.timeout` seconds (default 300); then it is stopped (exit 124).

## Reads and changes

- A tool is a READ or a CHANGE: the dry-run registry's record of the command (`class:` in ao `specs/catalogs/dry-run.yaml`), else the router's classifier (`command_spec::dry_run`, by the command's verb).
- Reads are offered by default.
- Changes are offered only with the setting `aoex.mcp.changes = allow`, and never one whose dry run is `how: none`.
- A change ALWAYS runs as a dry run first: the first call runs the command with `--dry-run true` under the dry-run latch (`AO_DRY_RUN=1`) and answers with what would change and a CONFIRM TOKEN.
- The same call (same tool, same arguments) with `"confirm": "<token>"` runs it for real — once, within 600 s, for the same caller; a token of another call, another caller, used or expired is refused.
- A four-eyes command takes its approval as the argument `approval`.

## Who sees what

- The caller is asked of ao-user exactly as the REST API asks it: `aoex-usrm authorize` for `read` on the command `aoex mcp serve`, with the caller's session.
- Over stdio the session is the process's own (`AO_SESSION`; the dispatcher fills it from the session file).
- Over HTTP it is the request's `Authorization: Bearer <session>`, always: no session or one that does not verify is 401, a refused one 403, ao-user not reachable 503; the server's own account, an OS account and the floor role never stand in.
- A tool is listed and called only when the rights table (`rights.json`) gives the caller the permission the router will ask for its command on `ao:<family>:command:<words>` (the family's declared permission, else `read` for a read-only path and `run` otherwise).
- An estate without accounts is open over stdio; an estate with accounts but no readable table shows nothing.
- When a tool runs, the family's router asks ao-user again (the S4 check); over HTTP with the request's session, no session file, no service key and the access check enforcing.
- A family's own rights per data set still decide what an answer holds (obsv's tenants: a refused tenant is the tool's error).

## The HTTP listener

- TLS only, from AO's TLS provider (`fndn_tls`: rustls on aws-lc-rs, X25519MLKEM768 first), with the certificate chain and key of `--tls-cert`/`--tls-key`, else the settings `aoex.mcp.tls-cert`/`aoex.mcp.tls-key`; there is no plain-text mode.
- The endpoint is `/mcp`; answers are JSON (stateless streamable HTTP).
- `--listen` defaults to aoex's port in the port map (`$AO_DATA/ao/fgui-ports.map`) plus 100.
- A request's `Host` must be a loopback name, the listen address or an `--allowed-host`.
- An admitted session is trusted for 30 s before ao-user is asked again.
- An estate without accounts has no sessions: the listener does not start (exit 1).

## A family's MCP file

`specs/run/mcp/tools.yaml` of a family (installed under `$AO_HOME/<family>/`) says what an assistant should reach for first:

| key | what it is |
|---|---|
| `tools[].command` | the command's words (`query signals`) |
| `tools[].title`, `tools[].description` | the tool's title and its description for an assistant; these tools are listed first, in the file's order |
| `resources[].name` | the resource's name: its URI is `ao://<family>/<name>` |
| `resources[].file`, `resources[].section` | a file of the family's installed tree and the markdown section that starts with this heading text |
| `resources[].command`, `resources[].args` | or a READ command of the family, run for the caller (listed only for whom the command is a visible read) |

obsv's file is the first: its query tools (`obsv_query_signals`, `obsv_list_traces`, `obsv_show_trace`, `obsv_show_service`, `obsv_map_services`, `obsv_explain_entity`, `obsv_report_slos`, `obsv_detect_anomalies`, …) and the resources `ao://obsv/query-language`, `ao://obsv/metrics`, `ao://obsv/labels`.

## Settings

| key | env | default | what it says |
|---|---|---|---|
| `aoex.mcp.changes` | `AO_AOEX_MCP_CHANGES` | `deny` | `allow` offers change commands (dry run first) |
| `aoex.mcp.families` | `AO_AOEX_MCP_FAMILIES` | empty (all) | the families offered, blank-separated |
| `aoex.mcp.tls-cert` | `AO_AOEX_MCP_TLS_CERT` | empty | the HTTP listener's certificate chain (PEM) |
| `aoex.mcp.tls-key` | `AO_AOEX_MCP_TLS_KEY` | empty | its private key (PEM) |
| `aoex.mcp.timeout` | `AO_AOEX_MCP_TIMEOUT` | `300` | the seconds one tool's command may take |

They live in `$AO_HOME/config/aoex/mcp.env`; the environment wins.

## Open

- Natural-language questions answered by the server itself (R14 of the obsv gap analysis) are not part of it: the assistant writes the query, the resources tell it how.
- The fgui AI window does not use the server yet.
- An assistant's client session over HTTP is the user's `aoex usrm login` session token; an OAuth flow for MCP clients is not built.
