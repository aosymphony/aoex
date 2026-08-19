#!/usr/bin/env bash
# THE host-method entry point — one script, three verbs, N components:
#
#   deploy.sh                        install every component (INSTALL_STEPS)
#   deploy.sh install all            the same, spelled out
#   deploy.sh install bin docs       only those components
#   deploy.sh uninstall all          remove, in reverse order
#   deploy.sh verify all             read-only: present? current? (no root)
#
# Components: bin man docs make scripts specs tests examples owner units.
# Thin delegator — the shared fleet driver in ao/deploy/host does the
# work; per-repo parameters live in deploy/host/repo.conf. This repo
# identifies itself via the internal AO_REPO_ROOT seam; all arguments
# pass through (see the shared driver's --help). A repo that needs its
# own logic for one component drops a <verb>-<component>.sh in beside
# this file and the driver prefers it.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export AO_REPO_ROOT="$here/../.."
exec "${AO_SCRIPTS:-$here/../../../ao/deploy/host}/deploy.sh" "$@"
