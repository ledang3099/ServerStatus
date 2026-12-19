# 修改说明（Apache-2.0 第 4(b) 条）

本仓库派生自 ServerStatus-Rust，基线为提交 `255ff339d704b943fd109c9da5d7942cdbf9e908`，以 git 首个提交原样导入。下表列出相对基线的修改，逐文件差异可用 `git diff ad22905 HEAD` 查看。

## 移除

- 非 Rust 探针及其入口：`client/stat_client.py`、`client/stat_client_esxi.py`、Python 打包文件。
- 推广、捐赠与第三方托管入口：`.github/FUNDING.yml`、Heroku/Railway/Drone 部署文件、上游 CI、`scripts/one-touch.sh`、`scripts/status.sh`。
- 界面中的推广链接和作者标识：默认主题页脚的仓库链接、`index.html` 的作者 meta、manifest 名称；README 中的徽章和推广内容。
- 原版启动时把管理员密码打印到日志的行为。

## 新增

- 批量安装 Client 增加「上报方式」：HTTP 或 gRPC。gRPC 命令带 `mode=grpc` 参数，上报地址取已配置的 `grpc://` 地址，否则按上报域名 + gRPC 监听端口推导；可达性检测对 gRPC 端口发起一次真实 gRPC 调用。gRPC TLS/mTLS 需要逐台放置证书，不生成命令并说明原因。不带 `mode` 的旧命令行为不变。测试见 `scripts/test/grpc_install.py`。
- 显示名称改为「PM监控」：状态页（两套主题）与后台标题、浏览器标签、PWA 名称、示例配置中的通知标题、邮件发件人名称、测试消息与 Client 的 systemd 描述。程序名 `stat_server`/`stat_client`、服务名、安装目录 `/opt/ServerStatus`、协议与仓库名保持不变，已有部署可直接升级；已有部署 `config.toml` 中的通知标题不会被改动，可在后台通知页修改。
- 安装入口地址：只填域名时自动补成 `http://域名:<HTTP 监听端口>`；`http://` 地址的端口与监听端口不一致时，对外地址页和安装页给出提示与一键改正。新增 `GET /i/ping` 与后台「检测可达性」（`POST /admin/api/addr/probe`），从服务端本机确认安装入口和上报地址能解析、能连通、且应答来自本服务端。上报地址自动推导时，后台显示的推导结果改为跟随安装入口地址，与 Client 实际得到的一致。测试见 `scripts/test/panel_addr.py`。
- 资源告警防抖：新增 `alert_duration`（条件需持续满足的秒数，默认 120）与 `alert_repeat`（持续期间的重复提醒间隔，默认 0 = 恢复前不重复）。原版条件持续满足时每个通知周期（30 秒）都推送一次。按通道、Webhook 接收器和节点分别计时；节点上下线时重新计时。后台「状态与时间」可修改。
- 通知：后台每个通道增加“发送测试消息”（`POST /admin/api/notify/test`），直接显示服务商应答；Telegram 增加可选的 `api_url`（Bot API 反向代理）。已启用通道的模板、Webhook 脚本、邮箱地址与必填凭证在保存和载入时校验。原版这些地方写错会让服务端崩溃（release 为 panic=abort），且配置已写入，重启后会继续崩溃。现在各通知器都不再 panic：Telegram、企业微信返回的错误码会被检查，Webhook 遇到非 2xx 应答记为失败，错误信息中不含 Bot Token 或 access_token。注册组节点会保留到掉线通知发出之后再被清理，被清理后再次上报仍发送恢复上线通知；上线通知立即使用后台设置的显示名。示例模板改用 `host.alias`，资源告警增加 CPU 条件，并对比值做除零保护。测试见 `scripts/test/notify.py`。
- `install-server.sh`：服务端一键安装/升级/卸载脚本（自动识别架构，下载后按 SHA256SUMS 校验；已部署时按第 4 节步骤备份后升级，保留配置）。与已移除的上游 `scripts/one-touch.sh` 无关，不引用任何上游托管地址；测试见 `scripts/test/install_server.sh`。
- `server/src/admin/`：配置存储（toml_edit 保留注释与未知键；原子写入、备份、版本冲突检测、热载入）、管理员会话（argon2id、Cookie + CSRF、登录限速）、节点登记、对外地址与安装命令 API、下载与首报校验入口。
- `web/admin/`：管理后台单页应用。
- `web/jinja/client-init.jinja.sh`：重写的一键安装脚本（检查环境、校验 SHA-256、systemd、首次上报校验与故障诊断）。
- `web/themes/hotaru/`、`themes-src/hotaru/`：Hotaru 主题（MIT），增加分组显示和加载、空、不可达状态；移除第三方插画素材。
- `scripts/build/`、`scripts/test/`：可复现构建、主题构建、验收脚本。
- `docs/`：部署运维、字段对照表、验收报告与证据。

## 修改

- `server/src/config.rs`：新增 `[web]`、`display_groups`、`node_profiles`；增加字段校验与错误定位；配置改为可热替换。
- `server/src/stats.rs`、`payload.rs`：统一展示顺序（分组 → 排序值 → 稳定标识；未设置时沿用原版顺序）；公开数据新增 `group` 字段；拒绝组 Client 冒用静态节点名。
- `server/src/main.rs`、`http.rs`、`jwt.rs`、`auth.rs`、`assets.rs`：路由、主题选择、后台会话、安全响应头。
- `client/src/sys_info.rs`：组注册身份混入 machine-id 与随机数，避免克隆机或同主机名机器冲突；身份文件仍持久复用。
- `systemd/*.service`：等待网络就绪，异常退出后 5 秒重启。
- `config.toml`、`Dockerfile`、`docker-compose.yml`、`scripts/gen_certs.sh`：示例域名改为 example.com，容器以可写目录挂载配置。
- `config.toml`：不再含任何启用的示例节点、注册组或口令（示例改为注释和占位符）。首次启动时若既无静态节点也无注册组，服务端创建注册组 `default` 并为本次部署生成 128 位随机通讯密钥；已有部署的节点和口令不变。
- `client/src/status.rs`：三条测速线路各自在线程内解析和测量，解析失败、超时或无地址时显示 100% 丢包并按 5 s–5 min 退避重试，恢复后续测，不再因 `unwrap` 使进程退出；启动连通性探测限时 3 秒，探测不可用时按上报地址的地址族判定在线。
- `client/src/main.rs`：http 上报不再依赖系统 CA 证书（https 仍校验）。
- `server/src/admin/store.rs`、`nodes.rs`、`mod.rs`、`stats.rs`：配置、备份、临时文件、节点登记、统计快照与初始密码从创建起为 0600，启动时收紧旧版本留下的宽权限文件；`systemd/stat_server.service` 增加 `UMask=0077`，容器启动时 `umask 077`。
- `server/src/admin/api.rs`、`install.rs`、`web/admin/admin.js`：安装页「重新生成密钥」；对外地址可同步修改本机监听端口，端口不一致或监听端口待重启时提示。
- `server/src/assets.rs`、`server/build.rs`：内嵌静态文件带 ETag 与 `Cache-Control: no-cache`，`web/` 变化时重新嵌入。
- `web/static/js/main.32884401.js`、`themes-src/hotaru/src/components/*`：缺少指标或分母为零时显示“—”，真实 0 显示 0%，不再出现 NaN% 或缺失时显示 100%；Hotaru 离线节点不再显示旧数值。
- `web/jinja/client-init.jinja.sh`：http/grpc 上报时 `ca-certificates` 安装失败只警告、不中断安装。
- `scripts/build/release.sh`：服务端包成员名不带 `./` 前缀，包内 `config.toml` 为 0600。
- 各 `Cargo.toml`：移除上游作者、主页与仓库元数据。

被修改的源文件在文件头或修改处注明 “Modified in this fork”。
