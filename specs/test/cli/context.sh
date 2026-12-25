#!/usr/bin/env bash
# NAMED CONTEXTS: `aoex context add` writes <name>.env (0600; a dry run writes
# nothing), `use` makes it current, and every call then hands its AO_HOME,
# AO_DATA and AO_SESSION_FILE to the plugin where the environment carries
# none; the environment wins; AO_CONTEXT picks one for one call; `use none`
# and `delete` end it; an unknown context is refused (2) with a suggestion.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
export AO_CONTEXTS_DIR="$tmp/ctx" HOME="$tmp/person"
printf '#!/bin/sh\necho "home=$AO_HOME data=$AO_DATA session=$AO_SESSION_FILE"\n' > "$AO_PLUGIN_DIR/aoex-envp"
chmod +x "$AO_PLUGIN_DIR/aoex-envp"
unset AO_HOME AO_DATA AO_SESSION_FILE
mkdir -p "$tmp/lab/home" "$tmp/prod/home"

out=$(aoex context add lab --home "$tmp/lab/home" --data "$tmp/lab/data" --dry-run true); grep -q 'DRY RUN' <<<"$out"
test ! -e "$AO_CONTEXTS_DIR/lab.env"
aoex context add lab --home "$tmp/lab/home" --data "$tmp/lab/data" --session-file "$tmp/lab/session" > /dev/null
aoex context add prod --home "$tmp/prod/home" > /dev/null
test "$(stat -c %a "$AO_CONTEXTS_DIR/lab.env")" = 600
out=$(aoex context use lab --dry-run true); grep -q 'DRY RUN' <<<"$out"
test ! -e "$AO_CONTEXTS_DIR/current"
out=$(aoex context use lab); grep -q 'current context: lab' <<<"$out"
out=$(aoex context list); grep -q "^\*	lab	$tmp/lab/home	$tmp/lab/data$" <<<"$out"
test "$(aoex envp)" = "home=$tmp/lab/home data=$tmp/lab/data session=$tmp/lab/session"
test "$(AO_DATA=/mine aoex envp)" = "home=$tmp/lab/home data=/mine session=$tmp/lab/session"   # the environment wins
test "$(AO_CONTEXT=prod aoex envp)" = "home=$tmp/prod/home data= session="
out=$(aoex context show); grep -q "AO_HOME=$tmp/lab/home" <<<"$out"

rc=0; aoex context use lba 2> "$tmp/e.txt" || rc=$?
test "$rc" = 2
grep -q 'did you mean `aoex context use lab`?' "$tmp/e.txt"
rc=0; aoex context add 'a/b' --home /x 2> /dev/null || rc=$?
test "$rc" = 2

aoex context use none > /dev/null
test "$(aoex envp)" = "home= data= session="
aoex context use lab > /dev/null
out=$(aoex context remove lab --dry-run true); grep -q 'no context would be current' <<<"$out"
out=$(aoex context remove lab); grep -q 'no context is current now' <<<"$out"
test ! -e "$AO_CONTEXTS_DIR/current"
test "$(aoex context list | cut -f2)" = prod
