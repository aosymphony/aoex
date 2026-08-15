#!/usr/bin/env bash
# Deploy by the PODMAN method: build the container image from the
# Containerfile (podman's native filename — byte-identical content to
# deploy/docker/Dockerfile; two names because each engine looks for
# its own by default). Peer of deploy/docker/deploy.sh — one script
# per deploy method, so `make deploy-podman` stays a one-liner.
#   TAG=v1 <repo>/deploy/podman/deploy.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$root"
podman build -f deploy/podman/Containerfile -t "ao-aoctl:${TAG:-dev}" .
