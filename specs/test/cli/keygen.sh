#!/usr/bin/env bash
# `aoex keygen --package <family>` hands the call to the family's own keygen
# with every other argument unchanged and returns its exit code; without
# --package it is refused (2), a family without a binary is 127.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin pkmg
plugin fail 7

aoex keygen --package pkmg --algorithm ed25519 --out "$tmp/key" > "$tmp/k.txt"
grep -qx "pkmg keygen --algorithm ed25519 --out $tmp/key" "$tmp/k.txt"
# the repo spelling and -p name the same family
aoex keygen -p ao-pkmg --algorithm ml-dsa-65 > "$tmp/k2.txt"
grep -qx 'pkmg keygen --algorithm ml-dsa-65' "$tmp/k2.txt"
# the family's exit code is the call's
rc=0; aoex keygen --package fail > "$tmp/k3.txt" 2>&1 || rc=$?
test "$rc" = 7
rc=0; aoex keygen --algorithm ed25519 > "$tmp/k4.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q -- '--package <family> is required' "$tmp/k4.txt"
rc=0; aoex keygen --package nosuch > "$tmp/k5.txt" 2>&1 || rc=$?
test "$rc" = 127
grep -q 'plugin not found: aoex-nosuch' "$tmp/k5.txt"
