# Container image for stat_server (modified in this fork: current toolchain, writable /data,
# CA certificates for notifiers, no maintainer branding).
FROM rust:1-alpine AS builder
WORKDIR /app
COPY ./ /app
RUN apk add --no-cache musl-dev git cmake make g++ perl
RUN cargo build --release --locked -p stat_server && strip /app/target/release/stat_server

FROM alpine:3
RUN apk add --no-cache ca-certificates tzdata
COPY --from=builder /app/target/release/stat_server /usr/local/bin/stat_server
COPY --from=builder /app/config.toml /usr/share/stat_server/config.toml
# config.toml, backups, nodes_state.json and stats.json live in /data. The directory (not a
# single file) must be mounted writable so the admin panel can save atomically.
WORKDIR /data
VOLUME /data
EXPOSE 8080 9394
CMD ["sh", "-c", "umask 077; chmod 700 /data 2>/dev/null; test -f /data/config.toml || cp /usr/share/stat_server/config.toml /data/config.toml; exec stat_server -c /data/config.toml"]
