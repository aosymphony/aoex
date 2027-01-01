#!/usr/bin/env bash
# The estate verbs install, uninstall, update, verify, rebuild and build run sdlc's card of
# that name through the workflow engine with FAMILY and DEPLOY_CATEGORY, in
# dependency order (uninstall reversed); `ao`, an unknown, an embedded and a
# retired family are refused (2); a dry run reaches the engine as a dry run; the family form
# `aoex <family> install|uninstall …` is the same call
# as `--family <family>`: the install gate, the engine and the purge are handed the same words and
# the same environment, so a right, an approval and the recorded run are those of one call. The
# category is --category, its components --component; the former form (several families or the
# category as positional words, a switch without its value) is named on stderr with today's form,
# and is refused from v1.1.71 on (AO_FORMER_AS_OF).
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

# THE FAMILY FIRST OR BY --family (install, uninstall): one call, judged as a release after the refusal.
# The stand-ins write down the words and the environment they are handed.
mkdir "$tmp/asis"; cp -p "$AO_PLUGIN_DIR/aoex-wfen" "$AO_PLUGIN_DIR/aoex-sdlc" "$tmp/asis/"
for m in wfen sdlc ao; do
    printf '#!/bin/sh\n{ echo "%s"; printf "%%s\\n" "$@"; echo ---; env | sort; } >> "%s/handed.txt"\n' "$m" "$tmp" > "$AO_PLUGIN_DIR/aoex-$m"
    chmod +x "$AO_PLUGIN_DIR/aoex-$m"
done
same_call() {   # same_call <verb> [option…]: aoex prot <verb> … = aoex <verb> --family prot …
    local v="$1" n=0 form; shift
    for form in "prot $v" "$v --family prot" "ao-prot $v" "$v --family ao-prot"; do
        n=$((n + 1)); rm -f "$tmp/handed.txt"
        # shellcheck disable=SC2086  # the form is words
        AO_FORMER_AS_OF=9.9.9 aoex $form "$@" > "$tmp/form.txt" 2> "$tmp/form.err"
        test ! -s "$tmp/form.err"
        mv "$tmp/handed.txt" "$tmp/handed$n.txt"
        cmp "$tmp/handed1.txt" "$tmp/handed$n.txt"
        if [ "$n" = 1 ]; then cp "$tmp/form.txt" "$tmp/form1.txt"; else cmp "$tmp/form1.txt" "$tmp/form.txt"; fi
    done
    grep -q prot "$tmp/handed1.txt"
}
for v in install uninstall; do
    same_call "$v"
    grep -qx 'FAMILY=prot' "$tmp/handed1.txt"
    same_call "$v" --category host --component bench
    grep -qx 'DEPLOY_CATEGORY=host bench' "$tmp/handed1.txt"
    same_call "$v" --dry-run true
    grep -qx 'AO_DRY_RUN=1' "$tmp/handed1.txt"
    same_call "$v" --release v1.1.65 --approval ap-1
done
same_call uninstall --purge true
test "$(sed -n '1,/^---$/p' "$tmp/handed1.txt" | paste -sd' ')" = 'ao purge --family prot --dry-run true ---'
same_call uninstall --purge true --dry-run false --approval ap-1
test "$(sed -n '1,/^---$/p' "$tmp/handed1.txt" | paste -sd' ')" = 'ao purge --family prot --dry-run false --approval ap-1 ---'
cp -p "$tmp/asis/aoex-wfen" "$tmp/asis/aoex-sdlc" "$AO_PLUGIN_DIR/"; rm "$AO_PLUGIN_DIR/aoex-ao"
# refused as before (2, nothing runs): the category, a component and a second family without their parameter, a bare
# switch, a family by its word and by the flag, a word that is no family, ao, a family with a command of that name of its own
refused() {   # refused <text of the message> <words of the call…>
    local say="$1" rc=0; shift
    AO_FORMER_AS_OF=9.9.9 aoex "$@" > "$tmp/ref.txt" 2> "$tmp/ref.err" || rc=$?
    test "$rc" = 2; test ! -s "$tmp/ref.txt"
    grep -qF -- "$say" "$tmp/ref.err"
}
estate_plane sdlc   # the registry with sdlc as one more family
for v in install uninstall; do
    refused "write aoex $v --family prot" "$v" prot                                                      # former-form: keep
    refused "write aoex $v --family prot" "$v" ao-prot                                                   # former-form: keep
    refused "write aoex $v --family prot --category host --component bench" "$v" prot host bench       # former-form: keep
    refused "write aoex $v --family prot --family pkgm" "$v" prot pkgm                                  # former-form: keep
    refused "write aoex $v --family prot --family pkgm" prot "$v" pkgm                                  # former-form: keep
    refused "write aoex $v --family prot --family pkgm" "$v" prot --family pkgm                         # former-form: keep
    refused "write aoex $v --family prot --dry-run true" "$v" prot --dry-run                                                  # former-form: keep
    refused "did you mean \`aoex $v --family prot\`?" "$v" prto
    refused "did you mean \`aoex $v --family prot\`?" "$v" --family prto
    refused "\`scripts/aoex.sh $v ao\`" "$v" ao
    refused "write aoex $v --family sdlc" "$v" sdlc                                                     # former-form: keep
done
estate_plane        # the registry as before
# update, verify, rebuild and build: `aoex <family> <command>` may be the family's own command, so the word alone stays refused
plugin prot
for v in update verify rebuild build; do
    refused "write aoex $v --family prot" "$v" prot                                                     # former-form: keep
    test "$(aoex prot "$v")" = "prot $v"
done
rm "$AO_PLUGIN_DIR/aoex-prot"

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
