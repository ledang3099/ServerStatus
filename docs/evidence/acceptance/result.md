# 自动验收结果

运行时间：2026-12-12 10:48:36 +0800  
服务端：`stat_server v1.8.2 (97944a0, 2026-12-12 02:44:12 UTC, rustc 1.100.1, aarch64-unknown-linux-musl)`

## A03 访客拒绝、登录、改密、退出与会话失效 — 通过

- ✔ 访客 GET /admin/api/config -> 401
- ✔ 访客 GET /admin/api/nodes -> 401
- ✔ 访客 POST /admin/api/config -> 401
- ✔ 访客 POST /admin/api/password -> 401
- ✔ 错误密码登录 -> 401
- ✔ 正确密码登录 -> 200
- ✔ 配置中 admin_pass 已为 argon2id 哈希（明文已迁移，见 .bak 备份）
- ✔ 缺少/错误 CSRF 令牌的写请求 -> 403
- ✔ 错误旧密码改密 -> 403 当前密码不正确
- ✔ 正确改密 -> 200
- ✔ 改密前的会话复用 -> 401
- ✔ 旧密码登录 -> 401
- ✔ 新密码登录 -> 200
- ✔ 退出 -> 200
- ✔ 退出后复用该会话 -> 401
- ✔ 服务端日志不含管理员明文密码

## A04 逐字段修改、多行模板、两个接收器与敏感值，重启读回，文件权限 — 通过

- ✔ GET /admin/api/config 不返回任何敏感值（仅“已设置”标记）
- ✔ 一次提交全部修改 -> 200
- ✔ 启用 Webhook 时服务端缺少 CA 证书：通知被停用并记录错误，服务端继续运行
- ✔ 需重启字段被标注为“已保存、重启后生效”: ['grpc_addr', 'http_addr', 'tls_dir']
- ✔ 数值字段写入
- ✔ [web].theme / workspace 写入
- ✔ 多行模板保持换行
- ✔ 敏感值“替换”生效
- ✔ 未提交的敏感值“保留”（wechat.corp_secret）
- ✔ 敏感值“清空”生效（email.password）
- ✔ 静态节点增删与排序: ['h2', 'h1', 'h9']
- ✔ 已有节点口令保留
- ✔ 节点字段修改
- ✔ 注册组模板新增并保留口令
- ✔ Webhook 接收器数量与顺序: 2
- ✔ 接收器 headers 字典 / timeout / 认证
- ✔ 新接收器多行 script；未设置可选认证
- ✔ 注释保留
- ✔ grpc_tls=1 但证书缺失 -> 422（拒绝保存）
- ✔ 重复的节点标识 -> 422（拒绝保存）
- ✔ http_addr 改回 0.0.0.0:8080（以便重启后访问）
- ✔ 重启后文件未被改写
- ✔ 重启后读回：notify_interval 有效值 30（20 按规则修正），offline_threshold 45
- ✔ 重启后无待生效项
- ✔ 重启后 gRPC 监听 9395 生效
- ✔ 读回的敏感值仅显示“已设置/未设置”
- ✔ 后台保存后配置与 4 份备份均为 0600（服务账号可读）：['0o600']

## A05 并发修改冲突检测、重新载入与注释/未知键保留 — 通过

- ✔ 打开页面后手工改文件，再提交旧表单 -> 409 配置文件已被其他人修改，请重新载入后再保存
- ✔ 冲突时手工值保留，旧表单未写入
- ✔ 后台提示“磁盘配置已修改、尚未载入”
- ✔ 点击“从磁盘重新载入” -> 200
- ✔ 重新载入后运行值为手工修改的 50
- ✔ 新一轮编辑保存 -> 200
- ✔ 新值写入，手工值保留
- ✔ 未知键与手工注释保留

## A06 语法错误定位、沿用有效配置、只读目录写入失败反馈 — 通过

- ✔ 语法错误重载 -> 422，定位第 6 行（实际第 6 行）：extra `=`, expected nothing
- ✔ 状态页继续服务
- ✔ 继续使用上次有效配置；后台显示解析错误
- ✔ 文件损坏时拒绝保存 -> 422
- ✔ 修复后重新载入 -> 200
- ✔ 后台提示无法保存：目录 /w 不可写: Read-only file system (os error 30)
- ✔ 保存到只读目录 -> 500 目录 /w 不可写: Read-only file system (os error 30)
- ✔ 文件完整未改动

## A07-run 域名模式与原 IP 配置实际上报 — 通过

- ✔ IP 地址模式 http://192.168.117.2:8080/report 静态节点 h1 上线
- ✔ 域名模式 grpc://acc-srv:9395 动态节点 4edde62ecbb5ded4f3bd718ac6f05114 上线（Docker DNS 解析）

## A08 静态/动态节点 在线→离线→在线，身份延续 — 通过

- ✔ 已配置未上报的静态节点 h2 显示“待上线”
- ✔ 停止 Client 50 秒后（阈值 50 秒）静态与动态节点均显示离线
- ✔ 状态页同时显示离线
- ✔ 重新启动后恢复在线
- ✔ 动态节点沿用同一身份 4edde62ecbb5ded4f3bd718ac6f05114
- ✔ 节点列表中无重复条目

## A09 同主机名节点独立改名/备注/分组/排序并持久 — 通过

- ✔ 两台同主机名机器获得不同标识 8db57429… / 85dbc09f…
- ✔ 不同排序值 20/10：['东京-B', '东京-A']
- ✔ 改名移组后两节点继续上报（认证不受影响）
- ✔ 相同排序值 10：按稳定标识排序 ['东京-B', '东京-A']
- ✔ 重启服务后分组、名称、次序保持
- ✔ 重启后备注保持（管理员可见）

## A10 各主题分组/名称/顺序一致，公开数据脱敏 — 通过

- ✔ default 与 hotaru 主题读取的数据顺序、名称、分组一致
- ✔ 分组节点在前、未分组在后
- ✔ 公开 HTML 与响应不含私有备注、节点口令或组口令 
- ✔ 访客可通过 /?theme=hotaru 预览附加主题
- ✔ 后台保存的默认主题（A04 设为 hotaru）对 / 生效

## A07 上报地址推导与原版等价；只替换域名端口；非法输入拒绝 — 通过

- ✔ 显式 server_url（自定义端口与路径）: 原版 https://probe.example.com:8443/custom/report / 重构版 https://probe.example.com:8443/custom/report
- ✔ 留空，按 Host 推导: 原版 http://status.example.com/report / 重构版 http://status.example.com/report
- ✔ 留空，按反代头推导: 原版 https://proxy.example.com/report / 重构版 https://proxy.example.com/report
- ✔ grpc://192.0.2.10:9394 改域名/端口 -> grpc://probe.example.com:9394
- ✔ https://probe.example.com:8443/custom/report 改域名/端口 -> https://edge.example.com:443/custom/report
- ✔ grpcs://192.0.2.10:9394 改域名/端口 -> grpcs://probe.example.com:19394
- ✔ 越界端口 probe.example.com:70000 -> 422 拒绝保存
- ✔ 端口 0 probe.example.com:0 -> 422 拒绝保存
- ✔ 含路径 a.com/x:80 -> 422 拒绝保存
- ✔ 通配地址 0.0.0.0:80 -> 422 拒绝保存
- ✔ 通配符 *.example.com:80 -> 422 拒绝保存

## A12 原版/重构版 Client 与服务端双向兼容 — 通过

- ✔ 原版 Client → 重构服务端：HTTP 静态、gRPC 静态、gRPC 组、HTTP 组均上线 ['n1', 'n2', 'old-grpc', 'old-http-group']
- ✔ 组归属与原版一致（gid）
- ✔ 指标格式被正确解析（memory_total 等）
- ✔ 重构 Client → 原版服务端：HTTP 静态、gRPC 组均上线 ['n1', 'new-grpc']
- ✔ 上报周期与原版一致（默认 1 秒，3 秒内前进 3）
- ✔ 安装参数映射一致：-a http://probe.example.com/report -p gp1 -n -g g1 --alias web-01 --disable-notify -t kvm --location jp --interval 3
- ✔ 错误组口令请求安装脚本：原版 401 / 重构版 401

## A13 错误口令拒绝、地址不可达、恢复后上报 — 通过

- ✔ 错误静态口令（HTTP）被拒：401 Unauthorized
- ✔ 错误组口令（gRPC）被拒：Unauthenticated
- ✔ 节点 win 仍为“待上线”，未显示在线
- ✔ 错误组口令的机器没有被建档
- ✔ 上报地址不可达时节点不显示在线
- ✔ 恢复正确口令后按原方式上报并上线
- ✔ 断网超过阈值 30 秒后显示离线
- ✔ 恢复网络后自动恢复上报（无需重启 Client）

