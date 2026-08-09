#!/usr/bin/env bash
# Thin delegator — the shared fleet driver in ao/deploy/host does the
# work; per-repo parameters live in deploy/host/repo.conf.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
exec "${AO_SCRIPTS:-$here/../../../ao/deploy/host}/uninstall-examples.sh" "$here/../.." "$@"
