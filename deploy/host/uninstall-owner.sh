#!/usr/bin/env bash
# Thin delegator — the shared fleet driver in ao/scripts/admin does the
# work; per-repo parameters live in scripts/admin/repo.conf.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
exec "${AO_SCRIPTS:-$here/../../../ao/scripts/admin}/uninstall-owner.sh" "$here/../.." "$@"
