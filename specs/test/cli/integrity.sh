#!/usr/bin/env bash
# PLUGIN INTEGRITY: `aoex plugin record` writes the SHA-256 digests of the
# family binaries (a dry run writes nothing), `aoex plugin verify` says ok,
# changed (exit 1), unrecorded (exit 1 only with --strict true); a line
# counts them, and with nothing recorded it says that nothing is verified
# (exit 1); with the
# setting aoex.plugins.verify=dispatch a changed binary is refused at
# dispatch (126) and an unrecorded one runs; the default never checks.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
plugin moni
m="$AO_HOME/config/aoex/plugins.sha256"

# nothing recorded: every plugin unrecorded — it says so and is no success
rc=0; aoex plugin verify > "$tmp/v0.txt" 2> "$tmp/v0.err" || rc=$?
test "$rc" = 1
test "$(grep -c "	unrecorded	" "$tmp/v0.txt")" = 2          # stdout: one line per plugin, as before
grep -q '^aoex plugin verify: 2 plugin(s): 0 ok, 0 changed, 2 unrecorded, 0 missing$' "$tmp/v0.err"
grep -q '^aoex plugin verify: NOTHING IS VERIFIED — no binary of any plugin was compared with a recorded digest (.*plugins.sha256); `aoex plugin record` records the digests$' "$tmp/v0.err"
out=$(aoex plugin record --dry-run true); grep -q 'DRY RUN' <<<"$out"
test ! -e "$m"
rc=0; aoex plugin verify > /dev/null 2>&1 || rc=$?; test "$rc" = 1     # a dry run recorded nothing
out=$(aoex plugin record --family prot); grep -q 'recorded 1 digest' <<<"$out"
grep -q '  aoex-prot$' "$m"
(cd "$AO_PLUGIN_DIR" && sha256sum -c --quiet "$m")   # the sha256sum format
aoex plugin verify > "$tmp/v1.txt" 2> "$tmp/v1.err"            # one compared: unrecorded is only said
grep -q "^prot	ok	" "$tmp/v1.txt"
grep -q "^moni	unrecorded	" "$tmp/v1.txt"
grep -q '^aoex plugin verify: 2 plugin(s): 1 ok, 0 changed, 1 unrecorded, 0 missing$' "$tmp/v1.err"
if grep -q 'NOTHING IS VERIFIED' "$tmp/v1.err"; then exit 1; fi
rc=0; aoex plugin verify --family moni > /dev/null 2> "$tmp/v1m.err" || rc=$?   # the one named is not recorded
test "$rc" = 1
grep -q 'NOTHING IS VERIFIED — no binary of the plugins named' "$tmp/v1m.err"
rc=0; aoex plugin verify --strict true > /dev/null || rc=$?
test "$rc" = 1
aoex plugin record > /dev/null
aoex plugin verify --strict true > /dev/null

printf '#!/bin/sh\necho tampered\n' > "$AO_PLUGIN_DIR/aoex-prot"
rc=0; aoex plugin verify > "$tmp/v2.txt" || rc=$?
test "$rc" = 1
grep -q "^prot	changed	" "$tmp/v2.txt"
test "$(aoex prot list)" = tampered                      # the default: no check at dispatch
rc=0; AO_AOEX_PLUGINS_VERIFY=dispatch aoex prot list 2> "$tmp/e.txt" || rc=$?
test "$rc" = 126
grep -q 'refused' "$tmp/e.txt"
mkdir -p "$AO_HOME/config/aoex"; echo 'AO_AOEX_PLUGINS_VERIFY=dispatch' > "$AO_HOME/config/aoex/plugins.env"
rc=0; aoex prot list 2> /dev/null || rc=$?
test "$rc" = 126
test "$(aoex moni list)" = "moni list"                   # recorded and unchanged
plugin pkgm
test "$(aoex pkgm list)" = "pkgm list"                   # unrecorded runs
aoex plugin record --family prot > /dev/null
test "$(aoex prot list)" = tampered
