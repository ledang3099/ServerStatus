#!/usr/bin/env bash
# Reproducible release build (runs inside the ssr-builder image, see Dockerfile.builder).
#
#   docker build -t ssr-builder -f scripts/build/Dockerfile.builder scripts/build
#   docker run --rm -v "$PWD":/src -w /src ssr-builder scripts/build/release.sh
#
# Output in dist/:
#   stat_client-<arch>-unknown-linux-musl.tar.gz   client binary + licences
#   stat_server-<arch>-unknown-linux-musl.tar.gz   server binary, sample config, systemd unit,
#                                                   licences and dist/ with both client packages
#   SHA256SUMS
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT="$PWD"
ARCHES="${ARCHES:-x86_64 aarch64}"
OUT="$ROOT/dist"
VERSION="$(grep -m1 '^version' server/Cargo.toml | cut -d'"' -f2)"

# the status page themes must be present before the server embeds web/
test -f web/index.html || { echo "web/index.html missing" >&2; exit 1; }
test -f web/themes/hotaru/index.html || echo "warning: web/themes/hotaru not built (scripts/build/theme-hotaru.sh)" >&2

rm -rf "$OUT" && mkdir -p "$OUT"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

for arch in $ARCHES; do
  target="${arch}-unknown-linux-musl"
  echo "==> building $target"
  cargo zigbuild --release --locked --target "$target" -p stat_client -p stat_server

  c="$STAGE/client-$arch"
  mkdir -p "$c"
  install -m 0755 "target/$target/release/stat_client" "$c/stat_client"
  cp LICENSE NOTICE CHANGES.md "$c/"
  # never ship an identity file from the build machine
  rm -f "$c/.server_status_sys_id"
  tar -C "$c" --sort=name --owner=0 --group=0 --mtime='2026-01-01' -czf "$OUT/stat_client-$target.tar.gz" stat_client LICENSE NOTICE CHANGES.md
done

for arch in $ARCHES; do
  target="${arch}-unknown-linux-musl"
  s="$STAGE/server-$arch"
  mkdir -p "$s/dist"
  install -m 0755 "target/$target/release/stat_server" "$s/stat_server"
  cp config.toml "$s/config.toml"
  cp systemd/stat_server.service "$s/"
  cp LICENSE NOTICE CHANGES.md THIRD_PARTY_NOTICES.md "$s/"
  cp docs/部署与运维.md "$s/README.md"
  cp "$OUT"/stat_client-*.tar.gz "$s/dist/"
  tar -C "$s" --sort=name --owner=0 --group=0 --mtime='2026-01-01' -czf "$OUT/stat_server-$target.tar.gz" .
done

(cd "$OUT" && sha256sum ./*.tar.gz | sed 's# \./# #' > SHA256SUMS)
echo "==> v$VERSION"
cat "$OUT/SHA256SUMS"
