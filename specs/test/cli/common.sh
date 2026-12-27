#!/usr/bin/env bash
# Shared head for the aoex scenario cases: the dispatcher under test on PATH
# (the checkout's build), a sandbox estate of the case's own (AO_HOME, AO_DATA
# under CASE_TMP) and a plugin directory of STAND-IN family binaries — the
# cases test the dispatcher, never a real family, engine or estate.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
bin="${AO_AOEX_BIN:-}"
if [ -z "$bin" ]; then
    # BUILT ONCE, NEVER PER CASE (as moni/vvft/vcft): the fleet gate exports a
    # SHARED CARGO_TARGET_DIR, and a per-case `cargo build -p aoex` rebuilt and
    # re-linked target/debug/aoex — THE DISPATCHER EVERY FAMILY'S CASES SPAWN —
    # while they ran: a `aoex wfen` spawned in that window found no binary (the
    # v1.0.99 gate, pkgm chain-stores: the router's engine spawn failed, exit 1).
    # Only a missing binary is built, by one case under a lock; after a source
    # edit, `cargo build -p aoex` before the suite (or set AO_AOEX_BIN).
    tgt="${CARGO_TARGET_DIR:-$root/target}"
    if [ ! -x "$tgt/debug/aoex" ]; then
        mkdir -p "$tgt"
        exec 9> "$tgt/.aoex-build.lock"
        flock 9
        [ -x "$tgt/debug/aoex" ] || (cd "$root" && cargo build -q -p aoex)
        flock -u 9; exec 9>&-
    fi
    for c in ${CARGO_TARGET_DIR:+"$CARGO_TARGET_DIR/debug/aoex"} "$root/target/debug/aoex"; do
        [ -x "$c" ] && { bin="$c"; break; }
    done
    [ -n "$bin" ] || { echo "common.sh: aoex not built" >&2; exit 1; }
fi
tmp="${CASE_TMP:-$(mktemp -d)}"
# A COPY OF aoex ALONE in a directory of its own: the resolver also looks
# beside the running binary, and in a shared target directory every family's
# aoex-<x> sits there — a case must see its stand-ins only.
mkdir -p "$tmp/lone" "$tmp/plugins" "$tmp/home" "$tmp/data"
cp "$bin" "$tmp/lone/aoex"
export PATH="$tmp/lone:/usr/bin:/bin"
export AO_HOME="$tmp/home" AO_DATA="$tmp/data" AO_PLUGIN_DIR="$tmp/plugins" AO_MODE=human
export AO_SESSION_FILE="$tmp/no-session" AO_ON_DEMAND_ACTIVE=test
unset AO_FLEET_ROOT AO_SESSION AO_DRY_RUN
cd "$tmp"

# plugin <name> [exit code]: a stand-in family binary that prints its name and arguments
plugin() {
    printf '#!/bin/sh\necho "%s $*"\nexit %s\n' "$1" "${2:-0}" > "$AO_PLUGIN_DIR/aoex-$1"
    chmod +x "$AO_PLUGIN_DIR/aoex-$1"
}

# estate_plane [family…]: the installed plane an estate verb needs — sdlc's cards, ao's
# registry, a stand-in engine and a stand-in install module that admits; a family named
# here is one more utility of the registry (called again without it, it is gone)
estate_plane() {
    local more
    mkdir -p "$AO_HOME/sdlc/specs/run/wf/base" "$AO_HOME/ao/specs/deploy"
    for v in install uninstall update verify rebuild build; do printf 'name: %s\n' "$v" > "$AO_HOME/sdlc/specs/run/wf/base/$v.yaml"; done
    cat > "$AO_HOME/ao/REPOS.toml" <<'TOML'
[repo.ao-ao]
offering = "product"
[repo.ao-prot]
offering = "product"
[repo.ao-pkgm]
offering = "product"
[repo.ao-base]
position = ["embedded"]
[repo.ao-gone]
retired = true
TOML
    for more in "$@"; do printf '[repo.ao-%s]\noffering = "utility"\n' "$more" >> "$AO_HOME/ao/REPOS.toml"; done
    printf 'families:\n- family: prot\n  require-all: [ao, pkgm, prot]\n- family: pkgm\n  require-all: [ao, pkgm]\n' > "$AO_HOME/ao/specs/deploy/family-deps.yaml"
    # the engine stand-in says what it was called with, and whether as a dry run
    printf '#!/bin/sh\necho "wfen${AO_DRY_RUN:+ dry} $*"\n' > "$AO_PLUGIN_DIR/aoex-wfen"
    printf '#!/bin/sh\nexit 0\n' > "$AO_PLUGIN_DIR/aoex-sdlc"
    chmod +x "$AO_PLUGIN_DIR/aoex-wfen" "$AO_PLUGIN_DIR/aoex-sdlc"
}
