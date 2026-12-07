#!/usr/bin/env bash
# The estate verbs install, uninstall, update, verify, rebuild and build run sdlc's card of
# that name through the workflow engine with FAMILY and DEPLOY_CATEGORY, in
# dependency order (uninstall reversed); `ao`, an unknown, an embedded and a
# retired family are refused (2); a dry run reaches the engine as a dry run; the family form
# `aoex <family> install|uninstall …` is the same call.
# The engine and the install module are stand-ins: nothing is installed.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
estate_plane
base="$AO_HOME/sdlc/specs/run/wf/base"

aoex install prot > "$tmp/i.txt"
grep -qx "wfen workflow run --file $base/install.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/i.txt"
aoex install prot pkmg host > "$tmp/i2.txt" 2> "$tmp/i2.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/i2.txt" | paste -sd' ')" = 'FAMILY=pkmg FAMILY=prot'
grep -q '2 families — ok: pkmg prot' "$tmp/i2.err"
aoex install prot --dry-run > "$tmp/i3.txt"
grep -q '^DRY RUN — aoex install: 1 family in dependency order: prot (category host)' "$tmp/i3.txt"
grep -q '^wfen dry workflow run --file .*install.yaml --param FAMILY=prot' "$tmp/i3.txt"

# the family form: `aoex <family> install|uninstall <category…>` is the estate verb (the docs' `aoex bnch install host bench`)
aoex prot install host bench > "$tmp/ff.txt"
grep -qx "wfen workflow run --file $base/install.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host bench" "$tmp/ff.txt"
aoex ao-pkmg uninstall host > "$tmp/ff2.txt"
grep -qx "wfen workflow run --file $base/uninstall.yaml --param FAMILY=pkmg --param DEPLOY_CATEGORY=host" "$tmp/ff2.txt"
rc=0; aoex nosuch install host > "$tmp/ff3.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'aoex install: `nosuch` is not a family of this fleet' "$tmp/ff3.txt"

aoex uninstall --all > "$tmp/u.txt" 2> "$tmp/u.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/u.txt" | paste -sd' ')" = 'FAMILY=prot FAMILY=pkmg'
grep -q "uninstall.yaml --param FAMILY=prot" "$tmp/u.txt"

aoex update ao-prot host > "$tmp/up.txt"
grep -qx "wfen workflow run --file $base/update.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/up.txt"

aoex verify prot host all > "$tmp/v.txt"
grep -qx "wfen workflow run --file $base/verify.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host all" "$tmp/v.txt"

# rebuild and build (sdlc's cards of that name): dependency order, the category, the dry run
aoex rebuild prot pkmg host > "$tmp/rb.txt" 2> "$tmp/rb.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/rb.txt" | paste -sd' ')" = 'FAMILY=pkmg FAMILY=prot'
grep -q "^wfen workflow run --file $base/rebuild.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host$" "$tmp/rb.txt"
grep -q '2 families — ok: pkmg prot' "$tmp/rb.err"
aoex build ao-prot host > "$tmp/b.txt"
grep -qx "wfen workflow run --file $base/build.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/b.txt"
aoex build prot --dry-run > "$tmp/b2.txt"
grep -q '^DRY RUN — aoex build: 1 family in dependency order: prot (category host)' "$tmp/b2.txt"
grep -q "^wfen dry workflow run --file $base/build.yaml --param FAMILY=prot" "$tmp/b2.txt"
aoex rebuild prot --dry-run true > "$tmp/rb2.txt"
grep -q '^DRY RUN — aoex rebuild: 1 family in dependency order: prot (category host)' "$tmp/rb2.txt"
grep -q "^wfen dry workflow run --file $base/rebuild.yaml --param FAMILY=prot" "$tmp/rb2.txt"

for v in install uninstall update verify rebuild build; do
    rc=0; aoex "$v" ao host > "$tmp/ao.txt" 2>&1 || rc=$?
    test "$rc" = 2
    grep -q "the platform family is installed from its checkout: \`scripts/aoex.sh $v ao\`" "$tmp/ao.txt"
    for fam in nosuch base gone; do
        rc=0; aoex "$v" "$fam" > "$tmp/no.txt" 2>&1 || rc=$?
        test "$rc" = 2
        grep -q 'is not a family of this fleet' "$tmp/no.txt"
    done
    rc=0; aoex "$v" > "$tmp/none.txt" 2>&1 || rc=$?
    test "$rc" = 2
    grep -q "aoex $v: which family?" "$tmp/none.txt"
done

# the engine's failure is the verb's exit code; --keep-going runs the rest
printf '#!/bin/sh\ncase "$*" in *FAMILY=pkmg*) exit 5;; esac\necho "wfen $*"\n' > "$AO_PLUGIN_DIR/aoex-wfen"
rc=0; aoex update prot pkmg > "$tmp/f.txt" 2> "$tmp/f.err" || rc=$?
test "$rc" = 5
grep -q 'failed: pkmg; not run: prot' "$tmp/f.err"
rc=0; aoex verify prot pkmg --keep-going > "$tmp/g.txt" 2> "$tmp/g.err" || rc=$?
test "$rc" = 5
grep -q 'ok: prot; failed: pkmg' "$tmp/g.err"

# the install gate: a refusal of the install module stops before the engine
printf '#!/bin/sh\necho "refused $4" >&2\nexit 3\n' > "$AO_PLUGIN_DIR/aoex-sdlc"
rc=0; aoex install prot > "$tmp/r.txt" 2> "$tmp/r.err" || rc=$?
test "$rc" = 3
test ! -s "$tmp/r.txt"
# no engine: 127
rm "$AO_PLUGIN_DIR/aoex-wfen"
rc=0; aoex verify prot > "$tmp/e.txt" 2>&1 || rc=$?
test "$rc" = 127
grep -q 'the workflow engine is not installed (aoex-wfen)' "$tmp/e.txt"
