#!/usr/bin/env bash
# DID YOU MEAN: a mistyped family is still 127 and names the nearest families
# and aoex commands; a family's usage error (2) on a command word its command
# tree does not know names the nearest words of that level; nothing near —
# nothing said; JSON errors (agent mode) get no prose line.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
cat > "$AO_PLUGIN_DIR/aoex-demo" <<'SH'
#!/bin/sh
if [ "$1" = gen-specs-cli ]; then
    printf 'family: demo\ncommands:\n  list:\n    commands:\n      accounts: {}\n      groups: {}\n' > "$3"; exit 0
fi
case "$1 $2" in "list accounts"|"list groups") echo "demo $*"; exit 0 ;; esac
echo "error: unrecognized subcommand" >&2; exit 2
SH
chmod +x "$AO_PLUGIN_DIR/aoex-demo"

rc=0; aoex prto list > /dev/null 2> "$tmp/e1.txt" || rc=$?
test "$rc" = 127
grep -q 'did you mean `aoex prot`?' "$tmp/e1.txt"
rc=0; aoex zzzzzz 2> "$tmp/e2.txt" || rc=$?
test "$rc" = 127
! grep -q 'did you mean' "$tmp/e2.txt" || exit 1

rc=0; aoex demo lsit accounts 2> "$tmp/e3.txt" || rc=$?
test "$rc" = 2
grep -q 'did you mean `aoex demo list`?' "$tmp/e3.txt"
rc=0; aoex demo list acounts 2> "$tmp/e4.txt" || rc=$?
test "$rc" = 2
grep -q 'did you mean `aoex demo list accounts`?' "$tmp/e4.txt"
test "$(aoex demo list groups)" = "demo list groups"

rc=0; AO_ERRORS=json aoex demo lsit accounts 2> "$tmp/e5.txt" || rc=$?
test "$rc" = 2
! grep -q 'did you mean' "$tmp/e5.txt" || exit 1
