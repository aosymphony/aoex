#!/usr/bin/env bash
# kinds: integration
# tests: set policy, get policy, delete policy
# The router's own commands `set policy`, `get policy` and `delete policy` —
# the same code in every family — through the dispatcher against three real
# families (moni, prot, sens): a dry run stores nothing; a set writes version 1, a second set
# version 2; get shows the newest by name, a kept version by name@version, one
# command's policies and the JSON form, in both syntax orders; a flag that is
# no parameter of the command, an unknown name and an unknown version are
# refused; a command takes the stored values with --policy; a dry run of
# delete deletes nothing, a delete takes the current file (get no longer
# finds it), its versions stay. Skips when a family's binary is not built.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tmp="${CASE_TMP:-$(mktemp -d)}"
# the real families: beside the built dispatcher, in AO_PLUGIN_DIR or on PATH
for d in ${CARGO_TARGET_DIR:+"$CARGO_TARGET_DIR/debug"} "$root/target/debug"; do
    [ -x "$d/aoex" ] && { PATH="$d:$PATH"; break; }
done
command -v aoex > /dev/null || { echo "SKIP: aoex is not built"; exit 77; }
for f in moni prot sens; do
    aoex plugin path "$f" > /dev/null 2>&1 || { echo "SKIP: aoex-$f is not built"; exit 77; }
done
export AO_DATA="$tmp/ao-data" AO_HOME="$tmp/ao-home" HOME="$tmp/user" AO_SESSION_FILE="$tmp/no-session" AO_MODE=human
unset AO_SESSION AO_DRY_RUN AO_FLEET_ROOT
mkdir -p "$AO_DATA" "$AO_HOME" "$HOME"
cd "$tmp"

# policy_round <family> <command> <param> <value 1> <value 2>
policy_round() {
    local fam="$1" cmd="$2" par="$3" v1="$4" v2="$5" o="$tmp/$1" rc
    # nothing stored: get is an error that names how to store one
    rc=0; aoex "$fam" get policy > "$o.none" 2>&1 || rc=$?
    test "$rc" != 0
    grep -q "no policy stored for $fam" "$o.none"
    # the dry run says the version it would write and stores nothing
    aoex "$fam" set policy --command "$cmd" --name central --description "the first" "--$par" "$v1" --dry-run true > "$o.dry"
    grep -q "DRY RUN — $cmd policy central would be set as version 1; nothing changed" "$o.dry"
    grep -q -- "--$par: (none) → $v1" "$o.dry"
    test ! -e "$AO_DATA/$fam/policies"
    # version 1, then version 2
    aoex "$fam" set policy --command "$cmd" --name central --description "the first" "--$par" "$v1" > "$o.set1"
    grep -qx "$cmd policy central set as version 1" "$o.set1"
    aoex "$fam" set policy --command "$cmd" --name central "--$par" "$v2" > "$o.set2"
    grep -qx "$cmd policy central set as version 2" "$o.set2"
    # by name: the newest; by name@version: the kept one
    aoex "$fam" get policy --name central > "$o.get"
    grep -q "^policy central@2 — a $cmd parameter policy of $fam" "$o.get"
    grep -qE -- "--$par +$v2\$" "$o.get"
    aoex "$fam" get policy --name central@1 > "$o.get1"
    grep -q '^policy central@1 ' "$o.get1"
    grep -qE -- "--$par +$v1\$" "$o.get1"
    grep -q '^description: the first' "$o.get1"
    # JSON, one command's policies; the other syntax order is the same command
    aoex "$fam" get policy --name central --command "$cmd" --output json > "$o.json"
    test "$(jq -r '.family' "$o.json")" = "$fam"
    test "$(jq -r '.policies | length' "$o.json")" = 1
    test "$(jq -r '.policies[0] | "\(.command)|\(.name)|\(.version)|\(.pinned)|\(.form)"' "$o.json")" = "$cmd|central|2|central@2|parameter"
    test "$(jq -r --arg p "$par" '.policies[0].parameters[$p]' "$o.json")" = "$v2"
    aoex "$fam" policy get --name central > "$o.swapped"
    cmp "$o.get" "$o.swapped"
    # refused: a flag that is no parameter of the command, an unknown name, an unknown version
    rc=0; aoex "$fam" set policy --command "$cmd" --name foreign --no-such-parameter 1 > "$o.foreign" 2>&1 || rc=$?
    test "$rc" != 0
    grep -q 'unknown key `no-such-parameter` — not a parameter of '"$cmd" "$o.foreign"
    rc=0; aoex "$fam" get policy --name foreign > "$o.unknown" 2>&1 || rc=$?
    test "$rc" != 0
    grep -q 'no policy `foreign` in '"$fam" "$o.unknown"
    rc=0; aoex "$fam" get policy --name central@9 > "$o.nover" 2>&1 || rc=$?
    test "$rc" != 0
    grep -q 'no policy `central@9`' "$o.nover"
    # the store: the head and both versions
    local dir="$AO_DATA/$fam/policies/${cmd// /.}"
    test -f "$dir/central.yaml"
    test -f "$dir/versions/central.1.yaml"
    test -f "$dir/versions/central.2.yaml"
}

policy_round moni "list problems" severity critical warning
policy_round prot "housekeeping plan" max-age-days 30 60
policy_round sens list kind role pattern

# a command takes the stored values: moni's list answers under the policy
aoex moni list problems --policy central > "$tmp/moni.run" 2>&1
grep -q '^0 open' "$tmp/moni.run"
# a family's policies are its own
aoex sens get policy --output json > "$tmp/sens.all"
test "$(jq -r '[.policies[].command] | join(",")' "$tmp/sens.all")" = list

# delete_round <family> <command>: the dry run deletes nothing; the delete
# takes the current file (get no longer finds the name), its versions stay
delete_round() {
    local fam="$1" cmd="$2" o="$tmp/$1" rc
    local dir="$AO_DATA/$fam/policies/${cmd// /.}"
    aoex "$fam" delete policy --name central --command "$cmd" --dry-run true > "$o.deldry"
    grep -q "^DRY RUN — $cmd policy central (version 2) would be deleted, restorable for [0-9]* days; nothing changed" "$o.deldry"
    test -f "$dir/central.yaml"
    aoex "$fam" delete policy --name central --command "$cmd" > "$o.del"
    grep -q "^$cmd policy central deleted (version 2; its versions stay) — restorable until " "$o.del"
    test ! -e "$dir/central.yaml"
    test -f "$dir/versions/central.2.yaml"
    rc=0; aoex "$fam" get policy --name central > "$o.gone" 2>&1 || rc=$?
    test "$rc" != 0
}

delete_round moni "list problems"
delete_round prot "housekeeping plan"
delete_round sens list
