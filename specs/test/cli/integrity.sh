#!/usr/bin/env bash
# PLUGIN INTEGRITY: `aoex plugin record` writes the SHA-256 digests of the
# family binaries (a dry run writes nothing), `aoex plugin verify` says ok,
# changed (exit 1), unrecorded (exit 1 only with --strict true); with the
# setting aoex.plugins.verify=dispatch a changed binary is refused at
# dispatch (126) and an unrecorded one runs; the default never checks.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
plugin moni
m="$AO_HOME/config/aoex/plugins.sha256"

out=$(aoex plugin record --dry-run true); grep -q 'DRY RUN' <<<"$out"
test ! -e "$m"
out=$(aoex plugin record --family prot); grep -q 'recorded 1 digest' <<<"$out"
grep -q '  aoex-prot$' "$m"
(cd "$AO_PLUGIN_DIR" && sha256sum -c --quiet "$m")   # the sha256sum format
aoex plugin verify > "$tmp/v1.txt"
grep -q "^prot	ok	" "$tmp/v1.txt"
grep -q "^moni	unrecorded	" "$tmp/v1.txt"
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
plugin pkmg
test "$(aoex pkmg list)" = "pkmg list"                   # unrecorded runs
aoex plugin record --family prot > /dev/null
test "$(aoex prot list)" = tampered
