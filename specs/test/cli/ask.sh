#!/usr/bin/env bash
# `aoex --ask <family> <command> …` ASKS FOR THE MISSING MUSTS AT THE TERMINAL
# (user 2026-12-08): driven in a pseudo-terminal (`script -qec`, slave echo on)
# against a stand-in family that describes one command through its
# gen-specs-cli — each missing must asked for in the spec's order, an
# enumeration refusing a value outside its choices, `?` showing the optional
# parameters with their defaults, a secret not echoed and shown as dots, the
# whole line shown and run; Ctrl-D runs nothing (2). Without a terminal --ask
# names the missing musts (2, nothing run); a complete line runs without a
# question; without --ask the family's own error stands and nothing is asked.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
command -v script > /dev/null || { echo "SKIP: script(1) (util-linux) not installed"; exit 77; }

ran="$tmp/ran.txt"
cat > "$AO_PLUGIN_DIR/aoex-demo" <<SH
#!/bin/sh
if [ "\$1" = gen-specs-cli ]; then
    cat > "\$3" <<'YAML'
family: demo
commands:
  add:
    commands:
      account:
        parameters:
          user: {help: The login name, type: string, required: true}
          kind: {help: What the account is, type: enum, required: true, possible_values: [person, robot]}
          password: {help: Its first password, type: string, required: true}
          email: {help: The e-mail address, type: string, default: ''}
          dry-run: {help: change nothing, type: enum, default: 'false', possible_values: ['true', 'false']}
YAML
    exit 0
fi
case " \$* " in
    *" --user "*) ;;
    *) echo "error: the following required arguments were not provided: --user <USER>" >&2; exit 2 ;;
esac
printf '%s\n' "\$*" > "$ran"
echo "demo: done"
SH
chmod +x "$AO_PLUGIN_DIR/aoex-demo"

# 1  no terminal: the missing musts named, exit 2, nothing run
rc=0; aoex --ask demo add account --email a@b.c < /dev/null > "$tmp/1.out" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'needs a terminal' "$tmp/1.out"
grep -q -- '--user, --kind, --password' "$tmp/1.out"
grep -q 'nothing was run' "$tmp/1.out"
test ! -e "$ran"

# 2  without --ask: the family's own error, no question
rc=0; aoex demo add account --email a@b.c < /dev/null > "$tmp/2.out" 2>&1 || rc=$?
test "$rc" = 2
grep -q 'required arguments were not provided' "$tmp/2.out"
! grep -q 'missing' "$tmp/2.out" || exit 1
test ! -e "$ran"

# 3  a complete line: runs as typed, nothing asked, no terminal needed
aoex --ask demo add account --user u --kind person --password p < /dev/null > "$tmp/3.out" 2>&1
grep -qx 'add account --user u --kind person --password p' "$ran"
! grep -q 'missing' "$tmp/3.out" || exit 1
rm -f "$ran"

# 4  at a terminal: ? first, then the answers (an enumeration refused once)
answers() {
    for a in "$@"; do sleep 0.6; printf '%s\n' "$a"; done
    sleep 1
}
rc=0
answers '?' anna alien robot s3cret | script -qec "aoex --ask demo add account --email a@b.c --dry-run" -E always /dev/null > "$tmp/4.out" 2>&1 || rc=$?
cat "$tmp/4.out"
test "$rc" = 0
grep -q '3 musts missing' "$tmp/4.out"
grep -q 'the optional parameters' "$tmp/4.out"
grep -q -- '--email' "$tmp/4.out"
grep -q '(person | robot)' "$tmp/4.out"
grep -q 'alien: not one of person | robot' "$tmp/4.out"
grep -q -- '--password (not shown)' "$tmp/4.out"
# the line shown before it runs: the secret as dots
grep -q -- 'aoex demo add account --email a@b.c --dry-run --user anna --kind robot --password ••••' "$tmp/4.out"
# never echoed, never shown
! grep -q 's3cret' "$tmp/4.out" || { echo "the secret was shown"; exit 1; }
grep -qx 'add account --email a@b.c --dry-run --user anna --kind robot --password s3cret' "$ran"
grep -q 'demo: done' "$tmp/4.out"
rm -f "$ran"

# 5  Ctrl-D at the first question: nothing run, exit 2
rc=0
{ sleep 0.6; printf '\004'; sleep 1; } | script -qec "aoex --ask demo add account" -E always /dev/null > "$tmp/5.out" 2>&1 || rc=$?
cat "$tmp/5.out"
test "$rc" = 2
grep -q 'nothing was run' "$tmp/5.out"
test ! -e "$ran"
echo "ask: ok"
