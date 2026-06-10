#!/usr/bin/env bash
# Example: drive the aoctl dispatcher's *standalone* commands — the ones
# that work with zero plugins installed. It shows the help banner (with
# the well-known verb roster), lists discovered plugins, and resolves a
# verb's binary path. This doubles as a CI smoke test: it runs against a
# throwaway $AO_PLUGIN_DIR so it never sees real installed plugins, and
# exits 0 even when none are present (missing verbs just report "not
# found" / the well-known list).
#
# Drive it as `aoctl …` once installed, or via cargo (used here for
# portability so the example runs straight from a fresh checkout).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/.."                                   # repo root

# Point discovery at an empty dir so the smoke test is hermetic.
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
export AO_PLUGIN_DIR="$tmp"

run() { echo "+ aoctl $*"; cargo run -q -p aoctl -- "$@"; echo; }

# 1. The dispatcher help: usage + the SHIPPED/PLANNED/RESERVED verb roster
#    with each verb's install status. Always exits 0.
run --help

# 2. List every discovered aoctl-* plugin (env dir / install dir / PATH).
#    With an empty $AO_PLUGIN_DIR this is just whatever is on $PATH —
#    typically nothing, which is fine.
run plugin list

# 3. Resolve where a verb's binary *would* come from. `disc` is a
#    well-known verb; with nothing installed this prints "plugin not
#    found" and exits 127 — expected, so we don't let it fail the script.
echo "+ aoctl plugin path disc"
if cargo run -q -p aoctl -- plugin path disc; then
    echo "(resolved)"
else
    echo "(disc not installed — that's expected with no plugins on PATH)"
fi
echo

echo "dispatcher introspected with no plugins installed — smoke test OK."
