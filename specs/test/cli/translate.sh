#!/usr/bin/env bash
# `aoex translate` hands every option to the ao plane's driver (`scripts/
# aoex.sh ao translate …`, AO_REPO_ROOT = the plane) and returns its exit
# code; without the ao plane or its driver the call is refused (2). The
# driver is a stand-in: nothing is translated, no engine is asked. A switch takes true or
# false (the driver is handed the switch alone); without its value it is a former form.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
rc=0; aoex translate --estimate true > "$tmp/none.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'the `translate` card (ao) is not found' "$tmp/none.txt"

mkdir -p "$AO_HOME/ao/specs/run/wf/base" "$AO_HOME/ao/scripts"
printf '[repo.ao-ao]\noffering = "product"\n' > "$AO_HOME/ao/REPOS.toml"
printf 'name: translate\n' > "$AO_HOME/ao/specs/run/wf/base/translate.yaml"
rc=0; aoex translate --estimate true > "$tmp/nodrv.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'the ao driver .*/ao/scripts/aoex.sh is missing' "$tmp/nodrv.txt"

cat > "$AO_HOME/ao/scripts/aoex.sh" <<'SH'
echo "driver root=$AO_REPO_ROOT args=$*"
case "$*" in *--budget-chars\ 0*) exit 4;; esac
SH
# judged as the release before the refusal unless a line names another: an old form still runs, with its warning
export AO_FORMER_AS_OF=1.1.70
aoex translate --estimate true --set all --kind messages > "$tmp/t.txt" 2> "$tmp/t.err"
grep -qx "driver root=$AO_HOME/ao args=ao translate --estimate --set all --kind messages" "$tmp/t.txt"
test "$(grep -c 'old form' "$tmp/t.err" || true)" = 0
aoex translate --status true --review false --lang de,fr > "$tmp/s.txt"
grep -qx "driver root=$AO_HOME/ao args=ao translate --status --lang de,fr" "$tmp/s.txt"
aoex translate --estimate --set all > "$tmp/o.txt" 2> "$tmp/o.err"     # former-form: keep
grep -qx "driver root=$AO_HOME/ao args=ao translate --estimate --set all" "$tmp/o.txt"
grep -qx 'warning: --estimate without a value is an old form — write --estimate true (the old one is refused from v1.1.71)' "$tmp/o.err"
rc=0; AO_FORMER_AS_OF=1.1.71 aoex translate --estimate --set all > "$tmp/o2.txt" 2>&1 || rc=$?   # former-form: keep
test "$rc" = 2; grep -q 'error: --estimate without a value is an old form, refused since v1.1.71 — write --estimate true' "$tmp/o2.txt"
rc=0; aoex translate --yes true --budget-chars 0 > "$tmp/b.txt" 2>&1 || rc=$?
test "$rc" = 4
