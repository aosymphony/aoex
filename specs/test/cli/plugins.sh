#!/usr/bin/env bash
# `aoex list plugins` names every resolvable family binary with its source and
# path, in both syntax orders; `aoex plugin path` resolves one family as
# dispatch would, and a family without a binary is exit 127.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
plugin moni
printf 'not executable\n' > "$AO_PLUGIN_DIR/aoex-flat"
mkdir -p "$tmp/onpath"
printf '#!/bin/sh\necho path\n' > "$tmp/onpath/aoex-pkmg"; chmod +x "$tmp/onpath/aoex-pkmg"
export PATH="$PATH:$tmp/onpath"

aoex list plugins > "$tmp/list.txt"
grep -qx "prot	env	$AO_PLUGIN_DIR/aoex-prot" "$tmp/list.txt"
grep -qx "moni	env	$AO_PLUGIN_DIR/aoex-moni" "$tmp/list.txt"
grep -qx "pkmg	path	$tmp/onpath/aoex-pkmg" "$tmp/list.txt"
! grep -q '^flat' "$tmp/list.txt" || exit 1
test "$(wc -l < "$tmp/list.txt")" = 3
# the other order is the same command
aoex plugin list > "$tmp/list2.txt"
diff "$tmp/list.txt" "$tmp/list2.txt"

got="$(aoex plugin path prot)"
test "$got" = "$AO_PLUGIN_DIR/aoex-prot"
got="$(aoex plugin path pkmg)"
test "$got" = "$tmp/onpath/aoex-pkmg"
rc=0; aoex plugin path nosuch > "$tmp/nosuch.txt" 2>&1 || rc=$?
test "$rc" = 127
grep -q 'plugin not found: aoex-nosuch' "$tmp/nosuch.txt"
rc=0; aoex plugin path > "$tmp/usage.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'usage: aoex plugin path' "$tmp/usage.txt"
