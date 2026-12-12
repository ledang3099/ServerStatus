# 修改说明（Apache-2.0 第 4(b) 条）

本仓库派生自 ServerStatus-Rust，基线为提交 `255ff339d704b943fd109c9da5d7942cdbf9e908`，以 git 首个提交原样导入。下表列出相对基线的修改，逐文件差异可用 `git diff ad22905 HEAD` 查看。

## 移除

- 非 Rust 探针及其入口：`client/stat_client.py`、`client/stat_client_esxi.py`、Python 打包文件。
- 推广、捐赠与第三方托管入口：`.github/FUNDING.yml`、Heroku/Railway/Drone 部署文件、上游 CI、`scripts/one-touch.sh`、`scripts/status.sh`。
- 界面中的推广链接和作者标识：默认主题页脚的仓库链接、`index.html` 的作者 meta、manifest 名称；README 中的徽章和推广内容。
- 原版启动时把管理员密码打印到日志的行为。

## 新增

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
- `config.toml`：示例节点、组和 Webhook 的弱口令（`pp`、`p1`–`p4`、`p`）替换为每项不同的随机口令，并注明部署时须自行更换。
- 各 `Cargo.toml`：移除上游作者、主页与仓库元数据。

被修改的源文件在文件头或修改处注明 “Modified in this fork”。
