#!/usr/bin/env bash
# Run a command inside the builder container with the repo mounted at /src.
# usage: scripts/build/dev.sh cargo test -p stat_server
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
exec docker run --rm -v ssr-cargo:/usr/local/cargo/registry -v "$ROOT":/src -v ssr-target-dev:/src/target -w /src ssr-builder "$@"
