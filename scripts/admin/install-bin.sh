#!/usr/bin/env bash
# Build + install the ao-aoctl CLI binary(ies) into PREFIX/bin (default /usr/local).
#   PREFIX=~/.local ./scripts/admin/install-bin.sh
# Runnable on its own; also called by scripts/admin/install.sh.
set -euo pipefail
here="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$here"
PREFIX="${PREFIX:-/usr/local}"
cargo build --release -p aoctl
for b in aoctl; do
    install -Dm755 "target/release/$b" "$PREFIX/bin/$b"
done
echo "installed aoctl -> $PREFIX/bin"
