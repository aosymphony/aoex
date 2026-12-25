#!/usr/bin/env bash
# `aoex mcp serve` — the MCP server of every family — driven by a scripted MCP
# client over stdio and over streamable HTTP (TLS, a signed-in session): the
# installed family's commands are its tools by the caller's rights (a read is
# listed and runs, a change is not listed while aoex.mcp.changes is deny; with
# allow it runs as a dry run first and only its confirm token runs it), the
# family's MCP file describes the first tools and serves the query language as
# a resource, a refused tenant comes back as the tool's error, and over HTTP a
# request without a session that verifies is 401.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"

# THE SERVER'S BINARY beside the dispatcher under test (built once, like aoex)
mcpbin="${AO_MCP_BIN:-$(dirname "$bin")/ao-mcp}"
if [ ! -x "$mcpbin" ]; then
    (cd "$root" && cargo build -q -p aoex-mcp)
    mcpbin="$(dirname "$bin")/ao-mcp"
fi
cp "$mcpbin" "$tmp/lone/ao-mcp"; unset AO_MCP_BIN

# AN ESTATE WITH ACCOUNTS: ann may read and run obsv's commands
mkdir -p "$AO_DATA/ao" "$AO_HOME/obsv/specs/run/cli" "$AO_HOME/obsv/specs/run/mcp" "$AO_HOME/obsv/docs/md"
# the account store is usrm's: the scenario points the estate at a scratch
# store of its own (AO_USERS_FILE, read by usrl_lib::users_file_in) and writes
# one account into it — nothing here reads the store
export AO_USERS_FILE="$tmp/accounts.store"
printf '[[users]]\nname = "ann"\n' > "$AO_USERS_FILE"
# the rights table: with AO_USERS_FILE set, the estate reads it BESIDE that
# store (command_spec::rights::rights_path), no longer <AO_DATA>/ao/rights.json —
# the scenario names it (AO_RIGHTS_FILE) so the server reads exactly this one
export AO_RIGHTS_FILE="$tmp/rights.json"
rights() {  # rights <permissions of ann on ao:obsv, JSON list>
    cat > "$AO_RIGHTS_FILE" <<JSON
{"format":"ao-rights/1","version":$RANDOM,"permissions":["read","run","change"],
 "principals":{"ann":{"rules":[{"scope":"ao:obsv","allow":$1,"from":"role test"},
                               {"scope":"ao:aoex","allow":["read"],"from":"role test"}]}}}
JSON
}
rights '["read","run"]'
cat > "$AO_HOME/obsv/specs/run/cli/cli.yaml" <<'YAML'
family: obsv
binary: aoex-obsv
commands:
  query:
    about: Query
    commands:
      signals:
        about: ONE QUERY LANGUAGE
        parameters:
          query: {help: the query, type: string, required: true}
          tenant: {help: the tenant, type: string}
  delete:
    about: Delete
    commands:
      rule:
        about: Delete a rule by name
        parameters:
          rule: {help: the rule, type: string, required: true}
  ingest:
    about: Ingest
    commands:
      serve:
        about: Run the listener
YAML
cat > "$AO_HOME/obsv/specs/run/mcp/tools.yaml" <<'YAML'
tools:
  - command: query signals
    title: Query logs, spans and metrics
    description: THE way to ask obsv's store anything.
resources:
  - name: query-language
    description: The query language.
    file: docs/md/commands.md
    section: "3c."
YAML
printf '# obsv\n## 3b. before\nno\n## 3c. The query language\nselections and stages\n## 3d. after\nno\n' > "$AO_HOME/obsv/docs/md/commands.md"

# the family's stand-in: its call, its session, the dry-run latch; a tenant
# ann may not read is refused as obsv refuses it (exit 3)
cat > "$AO_PLUGIN_DIR/aoex-obsv" <<'SH'
#!/bin/sh
case " $* " in *" --tenant acme "*) echo "aoex obsv: access refused: ann may not read the tenant acme" >&2; exit 3;; esac
echo "obsv $* session=${AO_SESSION:-none} latch=${AO_DRY_RUN:-0} access=${AO_ACCESS_CLI:-estate}"
SH
# ao-user's stand-in: the session tok-ann is ann's; no session is the OS account
cat > "$AO_PLUGIN_DIR/aoex-usrm" <<'SH'
#!/bin/sh
case "${AO_SESSION:-}" in
  tok-ann) printf '{"allowed":true,"user":"ann","via":"session","reason":"ann holds read"}\n'; exit 0;;
  "") printf '{"allowed":true,"user":"ann","via":"os","reason":"the OS account"}\n'; exit 0;;
  *) printf '{"allowed":false,"user":"","via":"none","reason":"the session does not verify"}\n'; exit 3;;
esac
SH
chmod +x "$AO_PLUGIN_DIR/aoex-obsv" "$AO_PLUGIN_DIR/aoex-usrm"

# THE CLIENT: newline-delimited JSON-RPC over the server's stdio
cat > "$tmp/client.py" <<'PY'
import json, subprocess, sys
steps = json.loads(sys.argv[1])
p = subprocess.Popen(["aoex", "mcp", "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
def send(m):
    p.stdin.write(json.dumps(m) + "\n"); p.stdin.flush()
def answer(i):
    while True:
        line = p.stdout.readline()
        if not line:
            sys.exit("the server closed its stdout")
        m = json.loads(line)
        if m.get("id") == i:
            return m
send({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "scenario", "version": "1"}}})
init = answer(0)
send({"jsonrpc": "2.0", "method": "notifications/initialized"})
out = {"initialize": init}
for n, (method, params) in enumerate(steps, 1):
    send({"jsonrpc": "2.0", "id": n, "method": method, "params": params})
    out[str(n)] = answer(n)
p.stdin.close(); p.wait(timeout=20)
print(json.dumps(out))
PY
mcp() { AO_SESSION=tok-ann python3 "$tmp/client.py" "$1"; }
q() { python3 -c "import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1]))" "$1"; }

# ── stdio: initialize, tools/list, tools/call, a refused tenant, a resource
mcp '[["tools/list", {}],
      ["tools/call", {"name": "obsv_query_signals", "arguments": {"query": "disk full"}}],
      ["tools/call", {"name": "obsv_query_signals", "arguments": {"query": "x", "tenant": "acme"}}],
      ["tools/call", {"name": "obsv_delete_rule", "arguments": {"rule": "r1"}}],
      ["resources/read", {"uri": "ao://obsv/query-language"}]]' > "$tmp/stdio.json"
test "$(q 'd["initialize"]["result"]["serverInfo"]["name"]' < "$tmp/stdio.json")" = ao
names="$(q '" ".join(t["name"] for t in d["1"]["result"]["tools"])' < "$tmp/stdio.json")"
test "$names" = "obsv_query_signals"   # the read; the change is not offered, the listener is no tool
test "$(q 'd["1"]["result"]["tools"][0]["annotations"]["readOnlyHint"]' < "$tmp/stdio.json")" = True
out="$(q 'd["1"]["result"]["tools"][0]["description"]' < "$tmp/stdio.json")"
grep -q "^THE way to ask obsv" <<<"$out"
test "$(q 'd["2"]["result"].get("isError", False)' < "$tmp/stdio.json")" = False
out="$(q 'd["2"]["result"]["content"][0]["text"]' < "$tmp/stdio.json")"
grep -q "^obsv query signals --query disk full session=tok-ann latch=0" <<<"$out"
test "$(q 'd["3"]["result"]["isError"]' < "$tmp/stdio.json")" = True
out="$(q 'd["3"]["result"]["content"][0]["text"]' < "$tmp/stdio.json")"
grep -q "access refused: ann may not read the tenant acme" <<<"$out"
out="$(q 'd["4"]["result"]["content"][0]["text"]' < "$tmp/stdio.json")"
grep -q "aoex.mcp.changes is deny" <<<"$out"
out="$(q 'd["5"]["result"]["contents"][0]["text"]' < "$tmp/stdio.json")"
grep -q "^## 3c. The query language" <<<"$out"
out="$(q 'd["5"]["result"]["contents"][0]["text"]' < "$tmp/stdio.json")"
! grep -q "3d." <<<"$out" || exit 1

# `list tools`: what the caller would see
AO_SESSION=tok-ann aoex mcp list tools > "$tmp/list.txt"
grep -qx "obsv_query_signals	read	run	aoex obsv query signals" "$tmp/list.txt"
test "$(wc -l < "$tmp/list.txt")" = 1

# without the right to run, ann sees no tool and a call is refused
rights '["read"]'
mcp '[["tools/list", {}], ["tools/call", {"name": "obsv_query_signals", "arguments": {"query": "x"}}]]' > "$tmp/none.json"
test "$(q 'len(d["1"]["result"]["tools"])' < "$tmp/none.json")" = 0
out="$(q 'd["2"]["result"]["content"][0]["text"]' < "$tmp/none.json")"
grep -q "access refused" <<<"$out"

# ── changes allowed: a dry run first, its token runs it once
rights '["read","run","change"]'
mkdir -p "$AO_HOME/config/aoex"; echo 'AO_AOEX_MCP_CHANGES=allow' > "$AO_HOME/config/aoex/mcp.env"
cat > "$tmp/change.py" <<'PY'
import json, subprocess, sys
p = subprocess.Popen(["aoex", "mcp", "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
n = 0
def call(method, params):
    global n; n += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params}) + "\n"); p.stdin.flush()
    while True:
        m = json.loads(p.stdout.readline())
        if m.get("id") == n:
            return m["result"]
call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "scenario", "version": "1"}})
listed = [t["name"] for t in call("tools/list", {})["tools"]]
dry = call("tools/call", {"name": "obsv_delete_rule", "arguments": {"rule": "r1"}})
tok = dry["structuredContent"]["confirm"]
other = call("tools/call", {"name": "obsv_delete_rule", "arguments": {"rule": "r2", "confirm": tok}})
real = call("tools/call", {"name": "obsv_delete_rule", "arguments": {"rule": "r1", "confirm": tok}})
again = call("tools/call", {"name": "obsv_delete_rule", "arguments": {"rule": "r1", "confirm": tok}})
p.stdin.close(); p.wait(timeout=20)
print(json.dumps({"listed": listed, "dry": dry, "other": other, "real": real, "again": again}))
PY
AO_SESSION=tok-ann python3 "$tmp/change.py" > "$tmp/change.json"
test "$(q '" ".join(sorted(d["listed"]))' < "$tmp/change.json")" = "obsv_delete_rule obsv_query_signals"
out="$(q 'd["dry"]["content"][0]["text"]' < "$tmp/change.json")"
grep -q "^DRY RUN — nothing was changed." <<<"$out"
out="$(q 'd["dry"]["content"][0]["text"]' < "$tmp/change.json")"
grep -q "obsv delete rule --rule r1 --dry-run true session=tok-ann latch=1" <<<"$out"
out="$(q 'd["other"]["content"][0]["text"]' < "$tmp/change.json")"
grep -q "belongs to another call" <<<"$out"
out="$(q 'd["real"]["content"][0]["text"]' < "$tmp/change.json")"
grep -qx "obsv delete rule --rule r1 session=tok-ann latch=0 access=estate" <<<"$out"
test "$(q 'd["again"]["isError"]' < "$tmp/change.json")" = True
rm -f "$AO_HOME/config/aoex/mcp.env"

# ── streamable HTTP: TLS only, a session on every request
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj /CN=localhost \
    -addext subjectAltName=DNS:localhost,IP:127.0.0.1 -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null
rc=0; aoex mcp serve --transport http --listen 127.0.0.1:1 > "$tmp/notls.txt" 2>&1 || rc=$?
test "$rc" = 2; grep -q "TLS only" "$tmp/notls.txt"
port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
aoex mcp serve --transport http --listen "127.0.0.1:$port" --tls-cert "$tmp/cert.pem" --tls-key "$tmp/key.pem" 2> "$tmp/http.log" &
srv=$!
trap 'kill $srv 2>/dev/null || true' EXIT
for _ in $(seq 100); do grep -q "serving https://" "$tmp/http.log" && break; sleep 0.1; done
grep -q "serving https://127.0.0.1:$port/mcp" "$tmp/http.log"
post() {  # post <session or -> <json body>; prints the HTTP status, then the body
    auth=(); [ "$1" = - ] || auth=(-H "Authorization: Bearer $1")
    curl -sS --cacert "$tmp/cert.pem" -o "$tmp/body" -w '%{http_code}\n' "${auth[@]}" \
        -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
        --data "$2" "https://localhost:$port/mcp"
    cat "$tmp/body"
}
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"scenario","version":"1"}}}'
test "$(post - "$init" | sed -n 1p)" = 401
test "$(post tok-bad "$init" | sed -n 1p)" = 401
test "$(post tok-ann "$init" | sed -n 1p)" = 200
post tok-ann '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' > "$tmp/h-list.txt"
test "$(head -1 "$tmp/h-list.txt")" = 200
out="$(tail -n +2 "$tmp/h-list.txt" | q '" ".join(t["name"] for t in d["result"]["tools"])')"
grep -qx "obsv_query_signals" <<<"$out"
post tok-ann '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"obsv_query_signals","arguments":{"query":"up"}}}' > "$tmp/h-call.txt"
out="$(tail -n +2 "$tmp/h-call.txt" | q 'd["result"]["content"][0]["text"]')"
grep -q "^obsv query signals --query up session=tok-ann latch=0 access=enforce" <<<"$out"
post tok-ann '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"obsv_query_signals","arguments":{"query":"x","tenant":"acme"}}}' > "$tmp/h-acme.txt"
out="$(tail -n +2 "$tmp/h-acme.txt" | q 'd["result"]["isError"]')"
grep -qx True <<<"$out"
kill "$srv"; wait "$srv" 2>/dev/null || true
trap - EXIT

# an estate without accounts has no sessions: the HTTP listener does not start
rm -f "$AO_USERS_FILE"
rc=0; aoex mcp serve --transport http --listen "127.0.0.1:$port" --tls-cert "$tmp/cert.pem" --tls-key "$tmp/key.pem" > "$tmp/open.txt" 2>&1 || rc=$?
test "$rc" = 1; grep -q "signed-in sessions only" "$tmp/open.txt"
echo "mcp: ok"
