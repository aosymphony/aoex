#!/usr/bin/env bash
# Deploy by the DOCKER method: build the container image. Peer of
# deploy/host/deploy.sh — one script per deploy method, so `make
# deploy-docker` stays a one-liner and the command is versioned here.
#   TAG=v1 <repo>/deploy/docker/deploy.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$root"
docker build -f deploy/docker/Dockerfile -t "ao-aoctl:${TAG:-dev}" .
