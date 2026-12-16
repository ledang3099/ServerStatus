# PM监控（基于 ServerStatus Rust）

轻量的服务器状态探针，服务端与 Client 均为 Rust 单文件程序。这个版本在原版基础上增加了浏览器管理后台、节点管理和一键安装链路：

- **管理后台** `/admin`：管理员登录、改密、退出；可视化编辑 `config.toml` 的全部配置项，同时保留手工编辑（注释、未知键原样保留，并检测冲突）。
- **对外地址**：设置 Client 实际访问的上报域名和端口（HTTP 或 gRPC），一键安装命令据此生成。
- **节点管理**：列出全部静态节点和组注册节点，可以改名、写私有备注、分组和整数排序。所有主题使用同一套展示顺序。
- **一键安装**：后台复制一条组安装命令，任意多台 Debian 13 机器执行同一条命令即可自动接入。安装后自动启用 systemd、开机自启，并校验首次上报；每台机器获得独立身份。
- **主题**：保留原默认主题，附带 Hotaru 主题（MIT），可在后台切换，也可以用 `/?theme=hotaru` 预览。
- 兼容原版 Client 和原版配置，HTTP 与 gRPC 上报协议不变。

## 快速开始

服务端一键安装（Linux + systemd，x86_64 / aarch64，root 执行）：

```bash
curl -fsSL https://raw.githubusercontent.com/ledang3099/ServerStatus/main/install-server.sh | bash
# 只有 wget 时：wget -qO- https://raw.githubusercontent.com/ledang3099/ServerStatus/main/install-server.sh | bash
# 指定端口：... | bash -s -- --port 6001 --grpc-port 6002
```

精简系统没有 CA 证书时先执行 `apt-get install -y ca-certificates`，否则下载失败时管道不会有任何输出。脚本自动识别架构，从 GitHub Releases 下载发布包并按 `SHA256SUMS` 校验，安装到 `/opt/ServerStatus`（目录 0700、配置 0600），注册 systemd 并开机自启，最后打印后台地址和管理员初始密码。已安装时再执行同一命令即为升级：先备份到 `/root/ssr-backup-<时间>/`，保留配置与节点数据。`--pkg <本地包>` 离线安装，`--base-url <地址>` 使用自建镜像，`--uninstall`（加 `--purge` 同时删除数据）卸载；完整选项见脚本开头。

手工安装（发布包见 dist/）：

```bash
mkdir -p /opt/ServerStatus && cd /opt/ServerStatus
tar xzf stat_server-x86_64-unknown-linux-musl.tar.gz
./stat_server -c config.toml
# 首次启动生成的管理员初始密码：
cat admin_initial_password.txt
```

打开 `http://<服务器>:8080/admin` 登录，然后按以下步骤接入节点：

1. 在「对外地址」页填写 Client 能访问到的域名和端口（与本机监听端口不同时，可勾选同时修改监听端口，然后重启服务端）。
2. 在「批量安装 Client」页复制命令（默认注册组 `default` 与其随机通讯密钥在首次启动时自动生成），在各台机器上以 root 执行。同一条命令可用于任意多台机器，每台自动注册为独立节点，后台即可看到在线/离线状态。
3. 命令泄露时，在同一页点「重新生成密钥」。

完整的构建、部署、升级、回滚和备份方法见 [docs/部署与运维.md](docs/部署与运维.md)，字段说明见 [docs/字段对照表.md](docs/字段对照表.md)。

## 从源码构建

```bash
docker build -t ssr-builder -f scripts/build/Dockerfile.builder scripts/build
docker run --rm -v "$PWD":/src -w /src ssr-builder scripts/build/release.sh   # 输出到 dist/
```

## 目录

| 路径 | 内容 |
|---|---|
| `server/` | 服务端：状态汇总、通知、管理后台 API（`server/src/admin/`）、安装入口 |
| `client/` | Rust Client |
| `common/` | 协议定义（gRPC / JSON） |
| `web/` | 状态页默认主题、`web/themes/hotaru`、管理后台 `web/admin`、安装脚本模板 `web/jinja` |
| `themes-src/hotaru/` | Hotaru 主题源码（构建：`scripts/build/theme-hotaru.sh`） |
| `systemd/` | 服务单元 |
| `scripts/` | 构建、证书与验收脚本 |
| `docs/` | 部署运维、字段对照、验收报告与证据 |

## 许可

本项目派生自 ServerStatus-Rust（Apache License 2.0），修改内容见 [CHANGES.md](CHANGES.md)。许可证与归属声明见 [LICENSE](LICENSE)、[NOTICE](NOTICE) 和 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
