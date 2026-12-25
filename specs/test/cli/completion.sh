#!/usr/bin/env bash
# `aoex completion <shell>` writes a script for bash, zsh, fish and PowerShell
# that asks the hidden `aoex __complete`; the candidates are aoex's own
# commands, the families it resolves, and a family's commands, flags and a
# flag's choices from the family's own gen-specs-cli — read once per binary
# version (the cache under $AO_HOME/cache/completion); an unknown shell is 2.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
plugin prot
calls="$tmp/calls.txt"
cat > "$AO_PLUGIN_DIR/aoex-demo" <<SH
#!/bin/sh
if [ "\$1" = gen-specs-cli ]; then
    echo spec >> "$calls"
    cat > "\$3" <<'YAML'
family: demo
commands:
  add:
    commands:
      account:
        parameters:
          user: {required: true}
          kind: {possible_values: [person, robot]}
  list:
    commands:
      accounts: {}
YAML
    exit 0
fi
echo "demo \$*"
SH
chmod +x "$AO_PLUGIN_DIR/aoex-demo"

for sh in bash zsh fish powershell; do
    out=$(aoex completion "$sh"); grep -q 'aoex __complete' <<<"$out"
done
rc=0; aoex completion tcsh 2> "$tmp/err.txt" || rc=$?
test "$rc" = 2
grep -q 'no script for the shell tcsh' "$tmp/err.txt"

out=$(aoex __complete pr); grep -qx prot <<<"$out"
out=$(aoex __complete ''); grep -qx completion <<<"$out"
test "$(aoex __complete demo '' | tr '\n' ' ')" = "add list "
test "$(aoex __complete demo add account -- | tr '\n' ' ')" = "--kind --user "
test "$(aoex __complete demo add account --kind r)" = robot
test "$(wc -l < "$calls")" = 1   # the spec was read once, then the cache answered
out=$(ls "$AO_HOME/cache/completion/"); grep -q '^demo-' <<<"$out"

# bash drives the script as a shell would
if command -v bash > /dev/null; then
    out="$(bash -c 'source <(aoex completion bash); COMP_WORDS=(aoex demo ad); COMP_CWORD=2; _aoex; printf "%s\n" "${COMPREPLY[@]}"')"
    test "$out" = add
fi
