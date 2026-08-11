#!/usr/bin/env bash
# Thin delegator — the shared fleet driver in ao/deploy/host does the
# work; per-repo parameters live in deploy/host/repo.conf. This repo
# identifies itself via the internal AO_REPO_ROOT seam; all arguments
# pass through (see the shared driver's --help).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export AO_REPO_ROOT="$here/../.."
exec "${AO_SCRIPTS:-$here/../../../ao/deploy/host}/uninstall.sh" "$@"
