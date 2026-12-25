#!/usr/bin/env bash
# THE NOTICE OF A NEWER RELEASE: at a terminal (a pseudo-terminal by
# script(1)) a newer release in the source file is said once a day after the
# command; not in a pipe, not in agent mode, not with aoex.notice.enabled=false.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
command -v script > /dev/null || { echo "SKIP: script(1) (util-linux) not installed"; exit 77; }
plugin prot
mkdir -p "$AO_HOME/config/aoex"
echo v999.0.0 > "$AO_HOME/config/aoex/newest-release"
export AO_NOTICE_STAMP="$tmp/stamp"

aoex prot list 2> "$tmp/pipe.txt" > /dev/null
! grep -q 'is available' "$tmp/pipe.txt" || exit 1          # not at a terminal
test ! -e "$AO_NOTICE_STAMP"
script -qec "AO_AOEX_NOTICE_ENABLED=false aoex prot list" /dev/null > "$tmp/off.txt"
! grep -q 'is available' "$tmp/off.txt" || exit 1
script -qec "AO_MODE=agent aoex prot list" /dev/null > "$tmp/agent.txt"
! grep -q 'is available' "$tmp/agent.txt" || exit 1
script -qec "aoex prot list" /dev/null > "$tmp/tty1.txt"
grep -q 'the release v999.0.0 is available' "$tmp/tty1.txt"
script -qec "aoex prot list" /dev/null > "$tmp/tty2.txt"
! grep -q 'is available' "$tmp/tty2.txt" || exit 1          # once a day
grep -q 'prot list' "$tmp/tty2.txt"
