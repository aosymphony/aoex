#!/usr/bin/env bash
# THE deployment entry point for this family — one script, three axes:
#
#   deploy.sh [install|uninstall|verify] [method] [component…]
#
#   deploy.sh                        install, default method, the components
#                                    this family declares (INSTALL_STEPS)
#   deploy.sh install host           the same, spelled out
#   deploy.sh install k8s            apply the manifests
#   deploy.sh uninstall helm         uninstall the release
#   deploy.sh verify                 host install present, current, unmodified?
#   deploy.sh --list                 the methods and components THIS family has
#
# Methods are discovered from deploy/<method>/, so this file is identical in
# every repo and a family that ships no systemd units simply has no systemd
# method. Thin delegator — the shared fleet driver in ao/deploy does the work.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export AO_REPO_ROOT="$here/.."
exec "${AO_DEPLOY_SCRIPTS:-$here/../../ao/deploy}/deploy.sh" "$@"
