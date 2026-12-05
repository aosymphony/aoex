#!/usr/bin/env bash
# A SUITE IS THE UNION OF ITS MEMBERS (user 2026-12-04): `aoex obss` and
# `aoex vift` show their members — installed or not, with the command that
# installs one — and their commands by task (the groups of suites.yaml);
# `aoex <suite> <member> <command> …` is the member's call; the short form
# goes to the one member that has the command, the suite's own command
# first, and names the choices when two have it; a command of a member that
# is not installed names that member and how to install it. The installed
# estate is a sandbox: the registry and suites.yaml of the ao checkout, the
# members' command specs from their checkouts, stand-in binaries.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
fleet="$(cd "$root/../.." && pwd)"
ao="$fleet/op/ao"
[ -f "$ao/specs/catalogs/suites.yaml" ] || { echo "SKIP: no op/ao with suites.yaml beside op/aoex"; exit 77; }
mkdir -p "$AO_HOME/ao/specs/catalogs"
cp "$ao/REPOS.toml" "$AO_HOME/ao/"
cp "$ao/specs/catalogs/suites.yaml" "$AO_HOME/ao/specs/catalogs/"
# install <family>: its command spec and a stand-in binary that says its call
install() {
    local f="$1" d
    for d in "$fleet/op/$f" "$fleet/cl/$f"; do
        [ -f "$d/specs/run/cli/cli.yaml" ] || continue
        mkdir -p "$AO_HOME/$f/specs/run/cli"
        cp "$d/specs/run/cli/cli.yaml" "$AO_HOME/$f/specs/run/cli/"
        break
    done
    printf '#!/bin/sh\necho "%s: $*"\n' "$f" > "$AO_PLUGIN_DIR/aoex-$f"
    chmod +x "$AO_PLUGIN_DIR/aoex-$f"
}
uninstall() { rm -rf "$AO_HOME/$1" "$AO_PLUGIN_DIR/aoex-$1"; }

# ── obss with moni and ntfr installed, obsv not ─────────────────────────────
install moni; install ntfr
aoex obss > "$tmp/obss.txt"
grep -q '^obss — Observability, a suite' "$tmp/obss.txt"
grep -qE '^  moni +product +installed ' "$tmp/obss.txt"
grep -qE '^  obsv +product +not installed .*install: `aoex install obsv`' "$tmp/obss.txt"
grep -qE '^  prbl +substrate +installed .*no commands of its own' "$tmp/obss.txt"
for t in 'Watch: ' 'Investigate: ' 'Alert: ' 'Report: ' 'Configure: '; do grep -q "^$t" "$tmp/obss.txt"; done
grep -qE '^  moni +.*check run' "$tmp/obss.txt"
grep -q '^  obsv   (not installed — `aoex install obsv`)' "$tmp/obss.txt"
! grep -q '^Other' "$tmp/obss.txt" || { echo "a command in no group"; exit 1; }
# help and the JSON form are the same listing
aoex obss help | cmp - "$tmp/obss.txt"
aoex obss --output json > "$tmp/obss.json"
test "$(jq -r '.groups | map(.name) | join(",")' "$tmp/obss.json")" = "watch,investigate,alert,report,configure"
test "$(jq -r '.members[] | select(.family == "obsv") | .install' "$tmp/obss.json")" = "aoex install obsv"
test "$(jq -r '.members[] | select(.family == "moni") | .installed' "$tmp/obss.json")" = true
# the member named: always its call
test "$(aoex obss moni check run --now)" = "moni: check run --now"
test "$(aoex obss ntfr routes)" = "ntfr: routes"
# the short form: the one member with the command
test "$(aoex obss check run)" = "moni: check run"
test "$(aoex obss send --to x)" = "ntfr: send --to x"
# two members have it: refused, both named
rc=0; aoex obss get policy > "$tmp/two.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'a command of moni and ntfr — name the member: `aoex obss moni get policy …` or `aoex obss ntfr get policy …`' "$tmp/two.txt"
# a command of the member not installed: named, with its install command
rc=0; aoex obss read metric > "$tmp/missing.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'aoex obss read metric: a command of obsv, not installed here — `aoex install obsv`' "$tmp/missing.txt"
# installed now: the short form reaches it
install obsv
test "$(aoex obss read metric --name x)" = "obsv: read metric --name x"
aoex obss > "$tmp/obss2.txt"
grep -qE '^  obsv +product +installed ' "$tmp/obss2.txt"
grep -qE '^  obsv +.*read metric' "$tmp/obss2.txt"

# ── vift: its own commands first; vvft installed, vcft not ──────────────────
install vift; install vvft
aoex vift > "$tmp/vift.txt"
grep -qE '^  vift +own +installed ' "$tmp/vift.txt"
grep -qE '^  vcft +product +not installed .*`aoex install vcft`' "$tmp/vift.txt"
grep -q '^Hosts and capacity: ' "$tmp/vift.txt"
grep -qE '^  vift +.*capacity' "$tmp/vift.txt"
grep -qE '^  vvft +.*start vm' "$tmp/vift.txt"
aoex vift --help | cmp - "$tmp/vift.txt"
# the suite's own command wins over a member's of the same words
test "$(aoex vift list hosts)" = "vift: list hosts"
test "$(aoex vift capacity)" = "vift: capacity"
test "$(aoex vift list vms)" = "vvft: list vms"
test "$(aoex vift vvft list hosts)" = "vvft: list hosts"
# the object first: the member's spec decides
test "$(aoex vift vm start x)" = "vvft: vm start x"
rc=0; aoex vift start container x > "$tmp/vc.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'a command of vcft, not installed here — `aoex install vcft`' "$tmp/vc.txt"
install vcft
test "$(aoex vift start container x)" = "vcft: start container x"
# a member removed again: listed, nothing breaks
uninstall vvft
aoex vift > "$tmp/vift2.txt"
grep -qE '^  vvft +product +not installed ' "$tmp/vift2.txt"
test "$(aoex vift list hosts)" = "vift: list hosts"
echo "ok: suites obss and vift"
