#!/usr/bin/env bash
# The estate verbs install, uninstall, update, verify, rebuild and build run sdlc's card of
# that name through the workflow engine with FAMILY and DEPLOY_CATEGORY, in
# dependency order (uninstall reversed); `ao`, an unknown, an embedded and a
# retired family are refused (2); a dry run reaches the engine as a dry run; the family form
# `aoex <family> install|uninstall …` is the same call. The family is --family, the category
# --category, its components --component; the former form (the family and the category as
# positional words, a switch without its value) runs the same and is named on stderr with
# today's form, and is refused from v1.1.71 on (AO_FORMER_AS_OF).
# The engine and the install module are stand-ins: nothing is installed.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
estate_plane
base="$AO_HOME/sdlc/specs/run/wf/base"

# judged as the release before the refusal unless a line names another: an old form still runs, with its warning
export AO_FORMER_AS_OF=1.1.70
aoex install --family prot > "$tmp/i.txt" 2> "$tmp/i.err"
grep -qx "wfen workflow run --file $base/install.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/i.txt"
test "$(grep -c 'old form' "$tmp/i.err" || true)" = 0
aoex install --family prot --family pkgm --category host > "$tmp/i2.txt" 2> "$tmp/i2.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/i2.txt" | paste -sd' ')" = 'FAMILY=pkgm FAMILY=prot'
grep -q '2 families — ok: pkgm prot' "$tmp/i2.err"
test "$(grep -c 'old form' "$tmp/i2.err" || true)" = 0
aoex install --family prot --dry-run true > "$tmp/i3.txt"
grep -q '^DRY RUN — aoex install: 1 family in dependency order: prot (category host)' "$tmp/i3.txt"
grep -q '^wfen dry workflow run --file .*install.yaml --param FAMILY=prot' "$tmp/i3.txt"

# THE FORMER FORM of each of the six: the same call of the engine as today's form, and the warning; refused from v1.1.71 on
for v in install uninstall update verify rebuild build; do
    aoex "$v" --family prot --category host --component all > "$tmp/new.txt" 2> "$tmp/new.err"
    grep -qx "wfen workflow run --file $base/$v.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host all" "$tmp/new.txt"
    test "$(grep -c 'old form' "$tmp/new.err" || true)" = 0
    aoex "$v" prot host all > "$tmp/old.txt" 2> "$tmp/old.err"     # former-form: keep
    cmp -s "$tmp/new.txt" "$tmp/old.txt"
    grep -qx "warning: aoex $v prot host all is an old form — write aoex $v --family prot --category host --component all (the old one is refused from v1.1.71)" "$tmp/old.err"
    aoex "$v" prot > "$tmp/old1.txt" 2> "$tmp/old1.err"             # former-form: keep
    grep -qx "wfen workflow run --file $base/$v.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/old1.txt"
    grep -qx "warning: aoex $v prot is an old form — write aoex $v --family prot (the old one is refused from v1.1.71)" "$tmp/old1.err"
    aoex "$v" --family prot --dry-run > "$tmp/bare.txt" 2> "$tmp/bare.err"   # former-form: keep
    grep -q "^DRY RUN — aoex $v: 1 family" "$tmp/bare.txt"
    grep -qx 'warning: --dry-run without a value is an old form — write --dry-run true (the old one is refused from v1.1.71)' "$tmp/bare.err"
    rc=0; AO_FORMER_AS_OF=1.1.71 aoex "$v" prot host > "$tmp/over.txt" 2> "$tmp/over.err" || rc=$?   # former-form: keep
    test "$rc" = 2; test ! -s "$tmp/over.txt"
    grep -qx "error: aoex $v prot host is an old form, refused since v1.1.71 — write aoex $v --family prot --category host" "$tmp/over.err"
    AO_FORMER_AS_OF=1.1.71 aoex "$v" --family prot --category host > "$tmp/still.txt" 2> "$tmp/still.err"
    grep -qx "wfen workflow run --file $base/$v.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/still.txt"
done
aoex install prot pkgm host > "$tmp/i4.txt" 2> "$tmp/i4.err"       # former-form: keep
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/i4.txt" | paste -sd' ')" = 'FAMILY=pkgm FAMILY=prot'
grep -q 'write aoex install --family prot --family pkgm --category host (the old one' "$tmp/i4.err"

# the family form: `aoex <family> install|uninstall <category…>` is the estate verb (the docs' `aoex bnch install host bench`)
aoex prot install --category host --component bench > "$tmp/ff.txt" 2> "$tmp/ff.err"
grep -qx "wfen workflow run --file $base/install.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host bench" "$tmp/ff.txt"
test "$(grep -c 'old form' "$tmp/ff.err" || true)" = 0
aoex prot install host bench > "$tmp/ffo.txt" 2> "$tmp/ffo.err"    # former-form: keep
cmp -s "$tmp/ff.txt" "$tmp/ffo.txt"
grep -qx 'warning: aoex prot install host bench is an old form — write aoex prot install --category host --component bench (the old one is refused from v1.1.71)' "$tmp/ffo.err"
aoex ao-pkgm uninstall --category host > "$tmp/ff2.txt"
grep -qx "wfen workflow run --file $base/uninstall.yaml --param FAMILY=pkgm --param DEPLOY_CATEGORY=host" "$tmp/ff2.txt"
rc=0; aoex nosuch install --category host > "$tmp/ff3.txt" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'aoex install: `nosuch` is not a family of this fleet' "$tmp/ff3.txt"

aoex uninstall --all true > "$tmp/u.txt" 2> "$tmp/u.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/u.txt" | paste -sd' ')" = 'FAMILY=prot FAMILY=pkgm'
grep -q "uninstall.yaml --param FAMILY=prot" "$tmp/u.txt"

aoex update --family ao-prot --category host > "$tmp/up.txt"
grep -qx "wfen workflow run --file $base/update.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/up.txt"

aoex verify --family prot --category host --component all > "$tmp/v.txt"
grep -qx "wfen workflow run --file $base/verify.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host all" "$tmp/v.txt"

# rebuild and build (sdlc's cards of that name): dependency order, the category, the dry run
aoex rebuild --family prot --family pkgm --category host > "$tmp/rb.txt" 2> "$tmp/rb.err"
test "$(grep -o 'FAMILY=[a-z]*' "$tmp/rb.txt" | paste -sd' ')" = 'FAMILY=pkgm FAMILY=prot'
grep -q "^wfen workflow run --file $base/rebuild.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host$" "$tmp/rb.txt"
grep -q '2 families — ok: pkgm prot' "$tmp/rb.err"
aoex build --family ao-prot --category host > "$tmp/b.txt"
grep -qx "wfen workflow run --file $base/build.yaml --param FAMILY=prot --param DEPLOY_CATEGORY=host" "$tmp/b.txt"
aoex build --family prot --dry-run true > "$tmp/b2.txt"
grep -q '^DRY RUN — aoex build: 1 family in dependency order: prot (category host)' "$tmp/b2.txt"
grep -q "^wfen dry workflow run --file $base/build.yaml --param FAMILY=prot" "$tmp/b2.txt"
aoex rebuild --family prot --dry-run true > "$tmp/rb2.txt"
grep -q '^DRY RUN — aoex rebuild: 1 family in dependency order: prot (category host)' "$tmp/rb2.txt"
grep -q "^wfen dry workflow run --file $base/rebuild.yaml --param FAMILY=prot" "$tmp/rb2.txt"

for v in install uninstall update verify rebuild build; do
    rc=0; aoex "$v" --family ao --category host > "$tmp/ao.txt" 2>&1 || rc=$?
    test "$rc" = 2
    grep -q "the platform family is installed from its checkout: \`scripts/aoex.sh $v ao\`" "$tmp/ao.txt"
    for fam in nosuch base gone; do
        rc=0; aoex "$v" --family "$fam" > "$tmp/no.txt" 2>&1 || rc=$?
        test "$rc" = 2
        grep -q 'is not a family of this fleet' "$tmp/no.txt"
    done
    rc=0; aoex "$v" > "$tmp/none.txt" 2>&1 || rc=$?
    test "$rc" = 2
    grep -q "aoex $v: which family?" "$tmp/none.txt"
done

# the engine's failure is the verb's exit code; --keep-going runs the rest
printf '#!/bin/sh\ncase "$*" in *FAMILY=pkgm*) exit 5;; esac\necho "wfen $*"\n' > "$AO_PLUGIN_DIR/aoex-wfen"
rc=0; aoex update --family prot --family pkgm > "$tmp/f.txt" 2> "$tmp/f.err" || rc=$?
test "$rc" = 5
grep -q 'failed: pkgm; not run: prot' "$tmp/f.err"
rc=0; aoex verify --family prot --family pkgm --keep-going true > "$tmp/g.txt" 2> "$tmp/g.err" || rc=$?
test "$rc" = 5
grep -q 'ok: prot; failed: pkgm' "$tmp/g.err"

# the install gate: a refusal of the install module stops before the engine
printf '#!/bin/sh\necho "refused $4" >&2\nexit 3\n' > "$AO_PLUGIN_DIR/aoex-sdlc"
rc=0; aoex install --family prot > "$tmp/r.txt" 2> "$tmp/r.err" || rc=$?
test "$rc" = 3
test ! -s "$tmp/r.txt"
# no engine: 127
rm "$AO_PLUGIN_DIR/aoex-wfen"
rc=0; aoex verify --family prot > "$tmp/e.txt" 2>&1 || rc=$?
test "$rc" = 127
grep -q 'the workflow engine is not installed (aoex-wfen)' "$tmp/e.txt"
