#!/usr/bin/env bash
# A SUITE IS THE UNION OF ITS MEMBERS (user 2026-12-04): `aoex mobs` and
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
        [ ! -f "$d/specs/run/cli/objects.yaml" ] || cp "$d/specs/run/cli/objects.yaml" "$AO_HOME/$f/specs/run/cli/"
        break
    done
    printf '#!/bin/sh\necho "%s: $*"\n' "$f" > "$AO_PLUGIN_DIR/aoex-$f"
    chmod +x "$AO_PLUGIN_DIR/aoex-$f"
}
uninstall() { rm -rf "$AO_HOME/$1" "$AO_PLUGIN_DIR/aoex-$1"; }

# ── mobs with moni and ntfr installed, obsv not ─────────────────────────────
install moni; install ntfr
aoex mobs > "$tmp/mobs.txt"
grep -q '^mobs — Monitoring and Observability, a suite' "$tmp/mobs.txt"
grep -qE '^  moni +product +installed ' "$tmp/mobs.txt"
grep -qE '^  obsv +product +not installed .*install: `aoex install --family obsv`' "$tmp/mobs.txt"
grep -qE '^  prbl +substrate +not installed .*install: `aoex install --family prbl`' "$tmp/mobs.txt"
# a library member (usrl of iams) is compiled into the others: always there, no commands
aoex iams > "$tmp/iams.txt"
grep -qE '^  usrl +substrate +installed .*no commands of its own' "$tmp/iams.txt"
for t in 'Watch: ' 'Investigate: ' 'Alert: ' 'Report: ' 'Configure: '; do grep -q "^$t" "$tmp/mobs.txt"; done
grep -qE '^  moni +.*check run' "$tmp/mobs.txt"
grep -q '^  obsv   (not installed — `aoex install --family obsv`)' "$tmp/mobs.txt"
! grep -q '^Other' "$tmp/mobs.txt" || { echo "a command in no group"; exit 1; }
# help and the JSON form are the same listing
aoex mobs help | cmp - "$tmp/mobs.txt"
aoex mobs --output json > "$tmp/mobs.json"
test "$(jq -r '.groups | map(.name) | join(",")' "$tmp/mobs.json")" = "watch,investigate,alert,report,configure"
test "$(jq -r '.members[] | select(.family == "obsv") | .install' "$tmp/mobs.json")" = "aoex install --family obsv"
test "$(jq -r '.members[] | select(.family == "moni") | .installed' "$tmp/mobs.json")" = true
# THE TASKS ARE THE CATALOGUE'S, IN ITS ORDER, IN BOTH FORMS (user 2026-12-06:
# "the commands of a suite must be grouped according the grouping in commands
# by tasks"): the text's headings are the JSON's group titles, one after the
# other — the listing every window of the suite's GUI is made from
tasks() { grep -E '^[A-Z][^:]*: ' "$1" | grep -v -e '^Other' -e '^Usage: ' | sed 's/: .*//' | paste -sd, -; }
test "$(tasks "$tmp/mobs.txt")" = "$(jq -r '.groups | map(.title) | join(",")' "$tmp/mobs.json")"
test "$(tasks "$tmp/mobs.txt")" = "Watch,Investigate,Alert,Report,Configure"
# a member's declared objects go with it (its commands window's rows, in the suite's windows too)
test "$(jq -c '.members[] | select(.family == "moni") | .objects' "$tmp/mobs.json")" = '["check"]'
test "$(jq -c '.members[] | select(.family == "obsv") | .objects' "$tmp/mobs.json")" = '[]'
# every command of a member stands in exactly one task
test "$(jq -r '[.groups[].members[] | select(.family == "moni") | .commands[]] | length' "$tmp/mobs.json")" = "$(jq -r '[.groups[].members[] | select(.family == "moni") | .commands[]] | unique | length' "$tmp/mobs.json")"
test "$(jq -r '.other | length' "$tmp/mobs.json")" = 0
# the member named: always its call
test "$(aoex mobs moni check run --now)" = "moni: check run --now"
test "$(aoex mobs ntfr routes)" = "ntfr: routes"
# the short form: the one member with the command
test "$(aoex mobs check run)" = "moni: check run"
test "$(aoex mobs send --to x)" = "ntfr: send --to x"
# two members have it: refused, both named
rc=0; aoex mobs get policy > "$tmp/two.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'a command of moni and ntfr — name the member: `aoex mobs moni get policy …` or `aoex mobs ntfr get policy …`' "$tmp/two.txt"
# a command of the member not installed: named, with its install command
rc=0; aoex mobs read metric > "$tmp/missing.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'aoex mobs read metric: a command of obsv, not installed here — `aoex install --family obsv`' "$tmp/missing.txt"
# installed now: the short form reaches it
install obsv
test "$(aoex mobs read metric --name x)" = "obsv: read metric --name x"
# the old name obss runs as mobs for one release and says the new name
test "$(aoex obss check run 2>"$tmp/alias.txt")" = "moni: check run"
grep -q "the family obss is now mobs" "$tmp/alias.txt"
# so do the families idnt (idpr now) and iris (idra now) — user 2026-12-05
install idpr; install idra
test "$(aoex idnt show config 2>"$tmp/alias.txt")" = "idpr: show config"
grep -q "the family idnt is now idpr — \`aoex idpr show config\`" "$tmp/alias.txt"
test "$(aoex iris show baseline 2>"$tmp/alias.txt")" = "idra: show baseline"
grep -q "the family iris is now idra" "$tmp/alias.txt"
uninstall idpr; uninstall idra
# so do the five parts of the suite icts under their old names (user 2026-12-16)
# and the asset families and the estate inventory (user 2026-12-20); icas and ifas run as the names of today
for pair in icas:asim icsv:icsm ifas:asfm ifsv:icsf iclc:iclm pasm:aspm uasm:asum icam:asim icaf:asfm sprm:asrm invt:estm fgui:guip pkmg:pkgm ctnr:pkct; do was=${pair%%:*}; now=${pair##*:}   # RENAME-KEEP
    install "$now"
    test "$(aoex "$was" show config 2>"$tmp/alias.txt")" = "$now: show config"
    grep -q "the family $was is now $now — \`aoex $now show config\`" "$tmp/alias.txt"
    uninstall "$now"
done
# the GUI family fgui is guip (user 2026-12-22); while only the old program is there, the old name runs itself   # RENAME-KEEP
old=fgui; install "$old"   # RENAME-KEEP
test "$(aoex "$old" show config 2>"$tmp/alias.txt")" = "$old: show config"
if grep -q "is now" "$tmp/alias.txt"; then echo "the old name was aliased with only its own program there" >&2; exit 1; fi
uninstall "$old"
# so does pkmg, now pkgm (user 2026-12-23)   # RENAME-KEEP
old=pkmg; install "$old"   # RENAME-KEEP
test "$(aoex "$old" show config 2>"$tmp/alias.txt")" = "$old: show config"
if grep -q "is now" "$tmp/alias.txt"; then echo "the old name was aliased with only its own program there" >&2; exit 1; fi
uninstall "$old"
# the suites uars and idas are iams, Identity and Access Management (user 2026-12-23): the old names run as iams   # RENAME-KEEP
# for one release and say the new name
install usrm
for was in uars idas; do   # RENAME-KEEP
    aoex "$was" > "$tmp/iams-alias.txt" 2>"$tmp/alias.txt"
    grep -q '^iams — Identity and access management, a suite' "$tmp/iams-alias.txt"
    grep -q "the family $was is now iams" "$tmp/alias.txt"
done
uninstall usrm
# so does ctnr, now pkct, package containers (user 2026-12-23)   # RENAME-KEEP
old=ctnr; install "$old"   # RENAME-KEEP
test "$(aoex "$old" show config 2>"$tmp/alias.txt")" = "$old: show config"
if grep -q "is now" "$tmp/alias.txt"; then echo "the old name was aliased with only its own program there" >&2; exit 1; fi
uninstall "$old"
# the family user (usrm now, user management — user 2026-12-08) is refused by its old name, naming the new command
install usrm
old=user   # in a variable: the fleet's command scanners read literal words, and user is no family any more
if aoex "$old" list local-accounts > "$tmp/old.txt" 2> "$tmp/alias.txt"; then echo "the old name user ran — it must be refused" >&2; exit 1; fi
test ! -s "$tmp/old.txt"
grep -q "the family user was renamed to usrm — \`aoex usrm list local-accounts\`" "$tmp/alias.txt"
uninstall usrm
aoex mobs > "$tmp/obss2.txt"
grep -qE '^  obsv +product +installed ' "$tmp/obss2.txt"
grep -qE '^  obsv +.*read metric' "$tmp/obss2.txt"

# ── vift: its own commands first; vvft installed, vcft not ──────────────────
install vift; install vvft
aoex vift > "$tmp/vift.txt"
grep -qE '^  vift +own +installed ' "$tmp/vift.txt"
grep -qE '^  vcft +product +not installed .*`aoex install --family vcft`' "$tmp/vift.txt"
grep -q '^Hosts and capacity: ' "$tmp/vift.txt"
grep -qE '^  vift +.*capacity' "$tmp/vift.txt"
grep -qE '^  vvft +.*start vm' "$tmp/vift.txt"
aoex vift --help | cmp - "$tmp/vift.txt"
aoex vift --output json > "$tmp/vift.json"
test "$(tasks "$tmp/vift.txt")" = "$(jq -r '.groups | map(.title) | join(",")' "$tmp/vift.json")"
test "$(jq -r '.groups[0].title + "," + .groups[-1].title' "$tmp/vift.json")" = "Hosts and capacity,Configure"
# the suite's own command wins over a member's of the same words
test "$(aoex vift list hosts)" = "vift: list hosts"
test "$(aoex vift capacity)" = "vift: capacity"
test "$(aoex vift list vms)" = "vvft: list vms"
test "$(aoex vift vvft list hosts)" = "vvft: list hosts"
# the object first: the member's spec decides
test "$(aoex vift vm start x)" = "vvft: vm start x"
rc=0; aoex vift start container x > "$tmp/vc.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'a command of vcft, not installed here — `aoex install --family vcft`' "$tmp/vc.txt"
install vcft
test "$(aoex vift start container x)" = "vcft: start container x"
# a member removed again: listed, nothing breaks
uninstall vvft
aoex vift > "$tmp/vift2.txt"
grep -qE '^  vvft +product +not installed ' "$tmp/vift2.txt"
test "$(aoex vift list hosts)" = "vift: list hosts"

# EVERY SUITE THE SAME (wwas, a suite without commands of its own): its tasks
# in the catalogue's order, in both forms
install wfen; install wlen
aoex wwas > "$tmp/wwas.txt"
aoex wwas --output json > "$tmp/wwas.json"
test "$(tasks "$tmp/wwas.txt")" = "$(jq -r '.groups | map(.title) | join(",")' "$tmp/wwas.json")"
test "$(jq -r '.groups | map(.title) | join(",")' "$tmp/wwas.json")" = "Workflows,Jobs and queues,Clusters,Federation,Schedules and triggers,Migration in,Configure"
test "$(jq -r '.other | length' "$tmp/wwas.json")" = 0
# THE POLICY VIEW (router word of every suite, as list products): every
# installed member's `get policy`, one section each, or one JSON object
aoex wwas list policies > "$tmp/pol.txt"
grep -qx '── wfen (aoex wwas wfen get policy)' "$tmp/pol.txt"
grep -qx 'wfen: get policy' "$tmp/pol.txt"
grep -qx '── wlen (aoex wwas wlen get policy)' "$tmp/pol.txt"
grep -qx 'wlen: get policy' "$tmp/pol.txt"
aoex wwas policies list --output json | jq -e '.suite == "wwas" and .policies.wfen == "wfen: get policy --output json" and .policies.wlen == "wlen: get policy --output json"' > /dev/null
out=$(aoex mobs list policies); grep -qx 'ntfr: get policy' <<<"$out"

# A MEMBER'S NAME THAT IS THE FIRST WORD OF ANOTHER MEMBER'S COMMAND (eams:
# the member work, and wlph's `work done`, `work history`): the short form
# reaches wlph's command; the member's own commands stay its call, and the
# long form names either
install work; install wlph
test "$(aoex eams work done --work-order WO-1)" = "wlph: work done --work-order WO-1"
test "$(aoex eams work history --output json)" = "wlph: work history --output json"
test "$(aoex eams wlph work done --work-order WO-1)" = "wlph: work done --work-order WO-1"
test "$(aoex eams work create order --title x)" = "work: create order --title x"
test "$(aoex eams work list orders)" = "work: list orders"
test "$(aoex eams work --help)" = "work: --help"
# wlph not installed: the member's call, as ever
uninstall wlph
test "$(aoex eams work done --work-order WO-1)" = "work: done --work-order WO-1"
echo "ok: suites mobs, vift, wwas and eams"
