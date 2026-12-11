# Build environment: Debian 13 + Rust stable + cmake (protobuf-src) + zig for static musl cross builds.
FROM rust:1-trixie
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends cmake python3-pip xz-utils >/dev/null \
 && rm -rf /var/lib/apt/lists/*
RUN pip3 install --break-system-packages -q ziglang==0.13.0 \
 && cargo install -q cargo-zigbuild --locked \
 && rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
