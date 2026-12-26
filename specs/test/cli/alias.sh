#!/usr/bin/env bash
# USER ALIASES: `aoex alias set` keeps a command line under a short name in
# the account's preferences (a dry run keeps nothing); `aoex <alias> …` runs
# it with the words after it; a name of aoex's own commands, of a resolvable
# family or of a registry family is refused (2); a family resolvable by the
# alias's name wins over it; `delete` removes it.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
prefs="$AO_DATA/ao/guip-prefs"

out=$(aoex alias set pl --command "prot list jobs --state 'not done'" --dry-run true); grep -q 'DRY RUN' <<<"$out"
test ! -d "$prefs"
out=$(aoex alias set pl --command "prot list jobs --state 'not done'"); grep -q '^alias pl = aoex prot list jobs' <<<"$out"
grep -q '"aoex.aliases"' "$prefs"/*.json
test "$(stat -c %a "$prefs"/*.json)" = 600
out=$(aoex alias list); grep -q "^pl	prot list jobs" <<<"$out"
test "$(aoex pl --limit 5)" = "prot list jobs --state not done --limit 5"

for n in prot list install context; do
    rc=0; aoex alias set "$n" --command "prot list" 2> "$tmp/e.txt" || rc=$?
    test "$rc" = 2
    grep -q 'would shadow' "$tmp/e.txt"
done
rc=0; aoex alias set 'Bad/Name' --command "prot list" 2> /dev/null || rc=$?
test "$rc" = 2

# an alias in an alias is not followed
aoex alias set pp --command "pl" > /dev/null
rc=0; aoex pp > /dev/null 2>&1 || rc=$?
test "$rc" = 127
# a family installed later under the alias's name wins
aoex alias set zz --command "prot list" > /dev/null
plugin zz
test "$(aoex zz x)" = "zz x"

out=$(aoex alias delete pl --dry-run true); grep -q 'DRY RUN' <<<"$out"
out=$(aoex alias delete pl); grep -q 'deleted' <<<"$out"
out=$(aoex alias list) || true; ! grep -q '^pl	' <<<"$out" || exit 1
rc=0; aoex alias delete pl 2> /dev/null || rc=$?
test "$rc" = 2
