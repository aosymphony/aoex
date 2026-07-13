#!/usr/bin/env bash
# Install the aoctl dispatcher (binary only — no man pages; argv is parsed by
# hand, so there is no clap tree to render) into PREFIX (default /usr/local).
#   PREFIX=~/.local ./scripts/admin/install.sh
# Thin orchestrator: delegates to the focused install-*.sh script(s) so each
# step can also be run on its own. PREFIX is inherited by them.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
"$here/install-bin.sh"
