#!/usr/bin/env bash
# ServerStatus 服务端一键安装 / 升级 / 卸载（Linux + systemd，x86_64 / aarch64）
#
#   curl -fsSL https://raw.githubusercontent.com/ledang3099/ServerStatus/main/install-server.sh | sudo bash
#   curl -fsSL .../install-server.sh | sudo bash -s -- --port 6001
#
# 精简系统若没有 CA 证书，上面的下载会失败且没有任何输出（管道交给 bash 的是空内容），
# 先执行 apt-get install -y ca-certificates。脚本自身下载发布包前也会自动补装。
#
# 已安装时再次执行即为升级：保留 config.toml 与节点数据，旧程序和配置先备份到
# /root/ssr-backup-<时间>/（步骤与 docs/部署与运维.md 第 4 节相同）。
#
# 选项：
#   --port N         HTTP 端口（状态页、后台、HTTP 上报、安装入口），默认 8080，仅首次安装生效
#   --grpc-port N    gRPC 上报端口，默认 9394，仅首次安装生效
#   --dir PATH       安装目录，默认 /opt/ServerStatus
#   --version TAG    发布版本标签（如 v1.8.2），默认最新版本
#   --pkg FILE       使用本地发布包（stat_server-<架构>-unknown-linux-musl.tar.gz），不下载
#   --base-url URL   从此地址下载发布包和 SHA256SUMS（自建镜像），代替 GitHub Releases
#   --no-start       只安装，不启动服务
#   --uninstall      停止并删除服务与程序，保留配置和数据
#   --purge          与 --uninstall 一起用：连同配置、节点数据一并删除
# 环境变量：SSR_REPO（默认 ledang3099/ServerStatus）
set -euo pipefail

REPO="${SSR_REPO:-ledang3099/ServerStatus}"
DIR=/opt/ServerStatus
HTTP_PORT=8080
GRPC_PORT=9394
VERSION=latest
PKG=""
BASE_URL=""
START=1
UNINSTALL=0
PURGE=0
UNIT=/etc/systemd/system/stat_server.service

red() { printf '\033[31m%s\033[0m\n' "$*"; }
info() { printf '\033[32m[info]\033[0m %s\n' "$*"; }
warn() { printf '\033[33m[warn]\033[0m %s\n' "$*" >&2; }
die() { red "[error] $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --port) HTTP_PORT="${2:?}"; shift 2 ;;
    --grpc-port) GRPC_PORT="${2:?}"; shift 2 ;;
    --dir) DIR="${2:?}"; shift 2 ;;
    --version) VERSION="${2:?}"; shift 2 ;;
    --pkg) PKG="${2:?}"; shift 2 ;;
    --base-url) BASE_URL="${2%/}"; shift 2 ;;
    --no-start) START=0; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    --purge) PURGE=1; shift ;;
    -h|--help) sed -n '2,26p' "$0" 2>/dev/null | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "未知参数：$1（--help 查看用法）" ;;
  esac
done

[ "$(id -u)" = 0 ] || die "请以 root 运行（sudo bash）"
command -v systemctl >/dev/null && [ -d /run/systemd/system ] || die "需要 systemd；容器环境请使用 docker compose 部署"
for p in "$HTTP_PORT" "$GRPC_PORT"; do
  case "$p" in ''|*[!0-9]*) die "端口必须是数字：$p" ;; esac
  [ "$p" -ge 1 ] && [ "$p" -le 65535 ] || die "端口超出范围：$p"
done
[ "$HTTP_PORT" != "$GRPC_PORT" ] || die "HTTP 端口与 gRPC 端口不能相同"
case "$DIR" in /*) ;; *) die "--dir 必须是绝对路径" ;; esac
DIR="${DIR%/}"

# ------------------------------------------------------------------ uninstall
if [ "$UNINSTALL" = 1 ]; then
  systemctl disable --now stat_server 2>/dev/null || true
  rm -f "$UNIT"; systemctl daemon-reload
  if [ "$PURGE" = 1 ]; then
    rm -rf "$DIR"
    info "已卸载并删除 $DIR"
  else
    rm -rf "$DIR/stat_server" "$DIR/dist" "$DIR/stat_server.service"
    info "已卸载服务端程序；配置与数据保留在 $DIR（彻底删除：加 --purge）"
  fi
  exit 0
fi

case "$(uname -m)" in
  x86_64|amd64) ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64 ;;
  *) die "不支持的架构：$(uname -m)（仅 x86_64 / aarch64）" ;;
esac
NAME="stat_server-${ARCH}-unknown-linux-musl.tar.gz"

# ------------------------------------------------------------------ fetch package
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

fetch() { # url dest
  if command -v curl >/dev/null; then curl -fL --retry 3 --connect-timeout 15 -o "$2" "$1"
  elif command -v wget >/dev/null; then wget -q -t 3 -T 30 -O "$2" "$1"
  else die "需要 curl 或 wget"; fi
}

has_ca() { [ -s /etc/ssl/certs/ca-certificates.crt ] || [ -s /etc/pki/tls/certs/ca-bundle.crt ] || [ -s /etc/ssl/cert.pem ]; }
ensure_ca() { # minimal images may lack CA certificates: HTTPS downloads then fail
  has_ca && return 0
  warn "系统缺少 CA 证书，尝试安装 ca-certificates"
  if command -v apt-get >/dev/null; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ca-certificates >/dev/null 2>&1 \
      || { apt-get update -qq >/dev/null 2>&1 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ca-certificates >/dev/null 2>&1; }
  elif command -v dnf >/dev/null; then dnf install -y -q ca-certificates >/dev/null 2>&1
  elif command -v yum >/dev/null; then yum install -y -q ca-certificates >/dev/null 2>&1
  elif command -v apk >/dev/null; then apk add -q ca-certificates >/dev/null 2>&1
  fi
  has_ca
}

if [ -n "$PKG" ]; then
  [ -f "$PKG" ] || die "找不到发布包：$PKG"
  cp "$PKG" "$TMP/$NAME"
  info "使用本地发布包 $PKG"
else
  if [ -z "$BASE_URL" ]; then
    if [ "$VERSION" = latest ]; then BASE_URL="https://github.com/$REPO/releases/latest/download"
    else BASE_URL="https://github.com/$REPO/releases/download/$VERSION"; fi
  fi
  info "下载 $BASE_URL/$NAME"
  case "$BASE_URL" in https://*) ensure_ca || warn "ca-certificates 安装失败，HTTPS 下载可能失败" ;; esac
  fetch "$BASE_URL/$NAME" "$TMP/$NAME" || die "下载失败。仓库为私有、尚未发布 Release，或网络不通时，可用 --pkg 指定本地包或 --base-url 指定镜像"
  if fetch "$BASE_URL/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null; then
    (cd "$TMP" && grep " $NAME\$" SHA256SUMS | sha256sum -c --quiet -) || die "SHA256 校验失败，已中止"
    info "SHA256 校验通过"
  else
    warn "未找到 SHA256SUMS，跳过校验"
  fi
fi
tar tzf "$TMP/$NAME" >"$TMP/members" 2>/dev/null || die "发布包损坏：$NAME"
# packages up to 5b87d0f had "./" member names
P=""; grep -qx './stat_server' "$TMP/members" && P="./"
grep -qx "${P}stat_server" "$TMP/members" || die "发布包中没有 stat_server"

wait_http() { # port
  local i
  for i in $(seq 1 30); do
    if command -v curl >/dev/null; then curl -fs -o /dev/null "http://127.0.0.1:$1/json/stats.json" && return 0
    else wget -q -O /dev/null "http://127.0.0.1:$1/json/stats.json" && return 0; fi
    sleep 1
  done
  return 1
}
listen_port() { sed -n 's/^http_addr *= *"[^"]*:\([0-9]*\)".*/\1/p' "$DIR/config.toml" | head -1; }

# ------------------------------------------------------------------ upgrade
if [ -f "$DIR/config.toml" ]; then
  # also covers "--uninstall" without --purge followed by a reinstall: config and data are kept
  OLD=$("$DIR/stat_server" --version 2>/dev/null || echo "程序已卸载，保留了配置")
  B="/root/ssr-backup-$(date +%Y%m%d-%H%M%S)"
  install -d -m 700 "$B"
  cd "$DIR"
  for f in stat_server config.toml dist nodes_state.json stats.json tls; do
    if [ -e "$f" ]; then cp -a "$f" "$B"/; fi
  done
  info "检测到已有部署（$OLD），备份到 $B 后升级，保留配置与节点数据"
  systemctl stop stat_server 2>/dev/null || true
  tar xzf "$TMP/$NAME" -C "$DIR" "${P}stat_server" "${P}dist" "${P}stat_server.service"
  if [ -f "$UNIT" ] && ! grep -q "^ExecStart=$DIR/stat_server " "$UNIT"; then
    warn "$UNIT 已被自定义，未覆盖；请确认其中含 UMask=0077"
  else
    tar xzf "$TMP/$NAME" -O "${P}stat_server.service" | sed "s#/opt/ServerStatus#$DIR#g" >"$UNIT"
  fi
  systemctl daemon-reload
  systemctl enable stat_server >/dev/null 2>&1
  if [ "$START" = 1 ]; then
    systemctl start stat_server
    PORT=$(listen_port); PORT=${PORT:-8080}
    wait_http "$PORT" || { journalctl -u stat_server -n 30 --no-pager >&2; die "新版本未能启动。回滚：systemctl stop stat_server; cp -a $B/. $DIR/; systemctl start stat_server"; }
  fi
  info "升级完成：$("$DIR/stat_server" --version)"
  info "配置与节点数据未改动；回滚备份：$B"
  exit 0
fi

# ------------------------------------------------------------------ fresh install
umask 077
install -d -m 700 "$DIR"
tar xzf "$TMP/$NAME" -C "$DIR"
chmod 700 "$DIR"; chmod 600 "$DIR/config.toml"
sed -i -e "s#^http_addr = \"0.0.0.0:[0-9]*\"#http_addr = \"0.0.0.0:$HTTP_PORT\"#" \
       -e "s#^grpc_addr = \"0.0.0.0:[0-9]*\"#grpc_addr = \"0.0.0.0:$GRPC_PORT\"#" "$DIR/config.toml"
sed "s#/opt/ServerStatus#$DIR#g" "$DIR/stat_server.service" >"$UNIT"
chmod 644 "$UNIT"
systemctl daemon-reload
systemctl enable stat_server >/dev/null 2>&1
info "已安装 $("$DIR/stat_server" --version) 到 $DIR"

if [ "$START" = 0 ]; then
  info "未启动（--no-start）。启动：systemctl start stat_server"
  exit 0
fi
systemctl start stat_server
wait_http "$HTTP_PORT" || { journalctl -u stat_server -n 30 --no-pager >&2; die "服务端未能启动（端口 $HTTP_PORT 是否被占用？）"; }
for i in $(seq 1 10); do if [ -s "$DIR/admin_initial_password.txt" ]; then break; fi; sleep 1; done

IP=$(hostname -I 2>/dev/null | awk '{print $1}'); IP=${IP:-<服务器IP>}
echo
info "服务端已启动"
echo "  状态页：   http://$IP:$HTTP_PORT/"
echo "  管理后台： http://$IP:$HTTP_PORT/admin    用户名 admin"
if [ -s "$DIR/admin_initial_password.txt" ]; then
  echo "  初始密码： $(sed -n 's/^初始密码: //p' "$DIR/admin_initial_password.txt")    （登录改密后文件自动删除）"
else
  echo "  初始密码： cat $DIR/admin_initial_password.txt"
fi
echo "  上报端口： HTTP $HTTP_PORT，gRPC $GRPC_PORT（云防火墙/安全组需放行）"
echo
echo "下一步：后台「对外地址」填 Client 能访问的域名和端口，再到「批量安装 Client」复制命令，在各节点以 root 执行。"
