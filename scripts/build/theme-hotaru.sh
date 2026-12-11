#!/usr/bin/env bash
# Build the bundled "hotaru" status theme from themes-src/hotaru into web/themes/hotaru.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
docker run --rm -v "$ROOT/themes-src/hotaru":/app -v ssr-npm:/root/.npm -w /app node:18-bookworm \
  bash -c 'npm ci --no-audit --no-fund --loglevel=error && npx vue-cli-service build --dest /app/.out'
rm -rf "$ROOT/web/themes/hotaru"
mkdir -p "$ROOT/web/themes"
mv "$ROOT/themes-src/hotaru/.out" "$ROOT/web/themes/hotaru"
rm -rf "$ROOT/web/themes/hotaru/json"   # stats come from the server
echo "hotaru theme -> web/themes/hotaru"
