#!/usr/bin/env bash
# `aoex translate` hands every option to the ao plane's driver (`scripts/
# aoex.sh ao translate …`, AO_REPO_ROOT = the plane) and returns its exit
# code; without the ao plane or its driver the call is refused (2). The
# driver is a stand-in: nothing is translated, no engine is asked.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
rc=0; aoex translate --estimate > "$tmp/none.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'the `translate` card (ao) is not found' "$tmp/none.txt"

mkdir -p "$AO_HOME/ao/specs/run/wf/base" "$AO_HOME/ao/scripts"
printf '[repo.ao-ao]\noffering = "product"\n' > "$AO_HOME/ao/REPOS.toml"
printf 'name: translate\n' > "$AO_HOME/ao/specs/run/wf/base/translate.yaml"
rc=0; aoex translate --estimate > "$tmp/nodrv.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'the ao driver .*/ao/scripts/aoex.sh is missing' "$tmp/nodrv.txt"

cat > "$AO_HOME/ao/scripts/aoex.sh" <<'SH'
echo "driver root=$AO_REPO_ROOT args=$*"
case "$*" in *--budget-chars\ 0*) exit 4;; esac
SH
aoex translate --estimate --set all --kind messages > "$tmp/t.txt"
grep -qx "driver root=$AO_HOME/ao args=ao translate --estimate --set all --kind messages" "$tmp/t.txt"
aoex translate --status --lang de,fr > "$tmp/s.txt"
grep -qx "driver root=$AO_HOME/ao args=ao translate --status --lang de,fr" "$tmp/s.txt"
rc=0; aoex translate --yes --budget-chars 0 > "$tmp/b.txt" 2>&1 || rc=$?
test "$rc" = 4
