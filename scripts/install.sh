#!/usr/bin/env bash
# Install the aoctl dispatcher into PREFIX (default /usr/local).
#   PREFIX=~/.local ./scripts/install.sh
# aoctl is the family executor: once it's on PATH it dispatches every
# `aoctl <verb>` to the matching `aoctl-<verb>` plugin binary (installed
# separately by each product repo). No man pages: the dispatcher parses
# argv by hand, so there is no clap tree to render — any aoctl man page
# would be hand-written and is out of scope here.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"
PREFIX="${PREFIX:-/usr/local}"
cargo build --release -p aoctl
install -Dm755 target/release/aoctl "$PREFIX/bin/aoctl"
echo "installed aoctl to $PREFIX/bin"
