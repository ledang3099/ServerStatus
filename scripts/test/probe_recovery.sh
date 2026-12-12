#!/usr/bin/env bash
# Speed-test DNS failure, then recovery: the Client keeps reporting, unavailable lines show
# 100% loss, and measuring resumes by itself once names resolve again (no restart, no flags).
# Uses the binaries in volume ssr-target-dev (scripts/build/dev.sh). Evidence on stdout.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
B=/t/aarch64-unknown-linux-musl/release
docker rm -f rc-srv rc-cli >/dev/null 2>&1 || true
docker run -d --name rc-srv --network ssr-net -p 127.0.0.1:18500:8080 -v "$ROOT":/src:ro -v ssr-target-dev:/t:ro debian:trixie \
  sh -c "mkdir /d; cp /src/config.toml /d/; cd /d; exec $B/stat_server -c /d/config.toml" >/dev/null
sleep 2
KEY=$(docker exec rc-srv grep -o 'gid = "default", password = "[0-9a-f]*"' /d/config.toml | cut -d'"' -f4)
SIP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' rc-srv)
echo "# $(docker exec rc-srv $B/stat_server --version)"
echo "# Client 容器以 --dns 127.0.0.1 启动：所有外部域名解析立即失败；上报地址 rc-srv 由 Docker 内部 DNS 解析"
docker run -d --name rc-cli --network ssr-net --dns 127.0.0.1 -e RUST_LOG=warn -v ssr-target-dev:/t:ro debian:trixie \
  $B/stat_client -a http://rc-srv:8080/report -g default -p "$KEY" >/dev/null
P() { curl -s http://127.0.0.1:18500/json/stats.json | python3 -c 'import json,sys;s=json.load(sys.stdin)["servers"];print("ping(联通,电信,移动)=",[(x["ping_10010"],x["ping_189"],x["ping_10086"]) for x in s],"latest_ts=",[x["latest_ts"] for x in s])'; }
T0=$(date +%s); at() { local w=$(( $1 - ($(date +%s) - T0) )); [ $w -gt 0 ] && sleep $w; echo "t=$1s $(P)"; }
at 8; at 20
docker exec rc-cli sh -c "printf '$SIP cu.tz.cloudcpp.com\n$SIP ct.tz.cloudcpp.com\n$SIP cm.tz.cloudcpp.com\n' >> /etc/hosts"
echo "t=$(( $(date +%s) - T0 ))s 在 /etc/hosts 写入三个测速域名（模拟 DNS 恢复）"
at 30; at 45; at 60
echo "# Client 日志"; docker logs rc-cli 2>&1 | grep -E "probe|connectivity" || true
docker inspect -f '# Client 容器 restarts={{.RestartCount}} status={{.State.Status}} exit={{.State.ExitCode}}' rc-cli
docker rm -f rc-srv rc-cli >/dev/null
