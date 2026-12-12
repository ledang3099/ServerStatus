#!/usr/bin/env bash
# install-server.sh: fresh install (non-default port), checksum check, rerun = upgrade,
# uninstall keeping data + reinstall, purge. Runs in a Debian 13 systemd container
# (ssr-deb13, wget only), the packages and script served over HTTP from this checkout.
# Evidence: docs/evidence/T6/install-server.txt
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
C=is-srv; PORT=18600; FAIL=0
OUT="$ROOT/docs/evidence/T6/install-server.txt"; : >"$OUT"
log() { echo "$*" | perl -pe 's/\e\[[0-9;]*m//g' | tee -a "$OUT"; }
chk() { if eval "$1"; then log "  ✔ $2"; else log "  ✘ $2"; FAIL=1; fi; }
X() { docker exec $C bash -c "$1" 2>&1; }
mask() { sed -E 's/(初始密码： )[^ ]+/\1******/; s/(初始密码: ).*/\1******/'; }
WEB=$(mktemp -d); cp "$ROOT/install-server.sh" "$WEB/"; mkdir "$WEB/rel" "$WEB/bad"
cp "$ROOT"/dist/stat_server-*.tar.gz "$ROOT/dist/SHA256SUMS" "$WEB/rel/"
cp "$ROOT"/dist/stat_server-*.tar.gz "$WEB/bad/"; sed 's/^./0/' "$ROOT/dist/SHA256SUMS" >"$WEB/bad/SHA256SUMS"
python3 -m http.server $PORT -d "$WEB" >/dev/null 2>&1 & HP=$!
trap 'kill $HP; docker rm -f $C >/dev/null 2>&1; rm -rf "$WEB"' EXIT
docker rm -f $C >/dev/null 2>&1
docker run -d --name $C --add-host host.docker.internal:host-gateway --privileged --cgroupns=host -v /sys/fs/cgroup:/sys/fs/cgroup:rw ssr-deb13 >/dev/null
sleep 3; U=http://host.docker.internal:$PORT
log "# install-server.sh 实测（$(git -C "$ROOT" rev-parse --short HEAD)，Debian $(X 'cat /etc/debian_version') $(X 'uname -m')，仅有 wget）"

log; log "## 1. 校验和不符时中止"
R=$(X "wget -qO- $U/install-server.sh | bash -s -- --base-url $U/bad; echo rc=\$?"); log "$R"
chk '[[ "$R" == *"SHA256 校验失败"* && "$R" == *rc=1 ]] && ! X "test -e /opt/ServerStatus"' "校验失败即退出，未写入任何文件"

log; log "## 2. 首次安装：wget -qO- $U/install-server.sh | bash -s -- --base-url $U/rel --port 6001 --grpc-port 6002"
R=$(X "wget -qO- $U/install-server.sh | bash -s -- --base-url $U/rel --port 6001 --grpc-port 6002; echo rc=\$?"); log "$(echo "$R" | mask)"
chk '[[ "$R" == *"SHA256 校验通过"* && "$R" == *rc=0 ]]' "下载、校验并安装成功，退出码 0"
chk '[[ "$R" =~ 初始密码：\ [A-Za-z0-9]{8,} ]]' "输出中给出管理员初始密码"
S=$(X "systemctl is-enabled stat_server; systemctl is-active stat_server; stat -c '%a %n' /opt/ServerStatus /opt/ServerStatus/config.toml /opt/ServerStatus/admin_initial_password.txt; grep -E '^(http|grpc)_addr' /opt/ServerStatus/config.toml; grep -c 'gid = \"default\"' /opt/ServerStatus/config.toml; wget -qO- http://127.0.0.1:6001/json/stats.json | head -c 60; echo; ss -ltn 2>/dev/null | grep -c ':600[12] ' || true")
log "$S"
chk '[[ "$S" == enabled$'"'"'\n'"'"'active* ]]' "服务 enabled 且 active"
chk '[[ "$S" == *"700 /opt/ServerStatus"* && "$S" == *"600 /opt/ServerStatus/config.toml"* && "$S" == *"600 /opt/ServerStatus/admin_initial_password.txt"* ]]' "安装目录 0700，配置与初始密码文件 0600"
chk '[[ "$S" == *'"'"'http_addr = "0.0.0.0:6001"'"'"'* && "$S" == *'"'"'grpc_addr = "0.0.0.0:6002"'"'"'* && "$S" == *'"'"'"servers"'"'"'* ]]' "监听端口为 6001/6002，状态接口可访问"
chk '[[ "$S" == *$'"'"'\n1\n'"'"'* ]]' "首次启动自动生成注册组 default"
SUM1=$(X "sha256sum /opt/ServerStatus/config.toml")

log; log "## 3. 再次执行同一命令 = 升级"
R=$(X "wget -qO- $U/install-server.sh | bash -s -- --base-url $U/rel; echo rc=\$?"); log "$R"
SUM2=$(X "sha256sum /opt/ServerStatus/config.toml")
chk '[[ "$R" == *"升级完成"* && "$R" == *rc=0 && "$SUM1" == "$SUM2" ]]' "按升级处理，config.toml 未改动（端口 6001 保持）"
chk 'X "ls -d /root/ssr-backup-* | head -1 | xargs stat -c %a" | grep -qx 700 && X "ls /root/ssr-backup-*/" | grep -q config.toml' "备份目录 0700，含旧程序与配置"
chk 'X "systemctl is-active stat_server; wget -qO- http://127.0.0.1:6001/json/stats.json >/dev/null && echo up" | grep -q up' "升级后服务正常"

log; log "## 4. 卸载（保留数据）后重新安装"
R=$(X "bash /dev/stdin --uninstall < <(wget -qO- $U/install-server.sh); systemctl is-active stat_server; ls /opt/ServerStatus"); log "$R"
chk '[[ "$R" == *"配置与数据保留"* && "$R" == *config.toml* && "$R" != *stat_server.service* ]]' "程序与 unit 已删除，配置保留"
R=$(X "wget -qO- $U/install-server.sh | bash -s -- --base-url $U/rel; echo rc=\$?; sha256sum /opt/ServerStatus/config.toml"); log "$R"
chk '[[ "$R" == *rc=0* && "$R" == *"${SUM1%% *}"* ]] && X "systemctl is-active stat_server" | grep -qx active' "重新安装沿用原配置（密钥、端口不变），服务启动"

log; log "## 5. --uninstall --purge"
R=$(X "wget -qO- $U/install-server.sh | bash -s -- --uninstall --purge; test -e /opt/ServerStatus && echo still || echo gone; test -e /etc/systemd/system/stat_server.service && echo unit || echo nounit"); log "$R"
chk '[[ "$R" == *gone* && "$R" == *nounit* ]]' "目录与 unit 全部删除"

log; [ $FAIL = 0 ] && log "结果：全部通过" || log "结果：有失败项"
exit $FAIL
