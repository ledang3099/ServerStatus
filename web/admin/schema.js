// Field catalogue for the admin config form. Every operator-facing key of config.toml is listed
// here once; docs/字段对照表.md is generated from this file (scripts/gen-field-table.js).
//
// type:   text | number | bool | select | secret | multiline | kv
// effect: now      保存后立即生效（热更新）
//         restart  已保存，重启服务端后生效
//         install  影响此后生成的安装脚本 / 命令
// def:    程序使用的默认值（字段缺省时）
(function () {
  const NOTIFY_TPL_HELP =
    '模板语法见 minijinja；可用 {{config.title}}、{{host.alias}}（状态页显示名，后台改名后为新名称）、{{host.name}}（节点标识，注册组节点为机器 ID）、{{host.location}}、{{host.xxx}}（字段见状态 JSON）、{{ip_info.query}}、{{sys_info.host_name}} 等占位符。';

  const notifierCommon = (prefix) => [
    { path: [prefix, 'title'], label: '标题', type: 'text', def: '', effect: 'now', help: '模板中通过 {{config.title}} 引用' },
    { path: [prefix, 'online_tpl'], label: '上线模板', type: 'multiline', rows: 3, def: '', effect: 'now', help: NOTIFY_TPL_HELP },
    { path: [prefix, 'offline_tpl'], label: '下线模板', type: 'multiline', rows: 3, def: '', effect: 'now', help: NOTIFY_TPL_HELP },
    { path: [prefix, 'custom_tpl'], label: '自定义告警模板', type: 'multiline', rows: 8, def: '', effect: 'now', help: '资源告警：每个通知周期（「状态与时间」中的通知间隔）对每台在线节点渲染一次，结果为空则不发送，条件持续满足时每个周期都会发送。置空可停用，只保留上下线通知。常用条件：CPU {% if host.cpu > 90 %}；内存 {% if host.memory_total and host.memory_used / host.memory_total > 0.9 %}；硬盘 {% if host.hdd_total and host.hdd_used / host.hdd_total > 0.9 %}；负载 {% if host.load_1 > 4 %}。' },
  ];

  window.SSR_SCHEMA = {
    sections: [
      {
        id: 'server', title: '服务与上报',
        intro: '服务端本机监听地址与 gRPC TLS。这里是“内部监听”，Client 实际访问的“对外地址”在「对外地址」页设置，两者端口可以不同（例如经过反向代理或端口映射）。',
        fields: [
          { path: ['http_addr'], label: 'HTTP 监听地址', type: 'text', def: '0.0.0.0:8080', effect: 'restart', check: 'socket', help: '状态页、管理后台、HTTP 上报(/report)与安装入口(/i)使用。IPv6 写作 [::]:8080。' },
          { path: ['grpc_addr'], label: 'gRPC 监听地址', type: 'text', def: '0.0.0.0:9394', effect: 'restart', check: 'socket', help: 'gRPC 上报（grpc:// 或 grpcs://）使用。' },
          { path: ['grpc_tls'], label: 'gRPC TLS 模式', type: 'select', def: 0, effect: 'restart', num: true,
            options: [[0, '0 关闭'], [1, '1 TLS（需 server.pem / server.key）'], [2, '2 mTLS（另需 ca.pem 校验客户端证书）']],
            help: '开启后证书必须存在于证书目录，否则无法保存。Client 需使用 grpcs:// 地址。' },
          { path: ['tls_dir'], label: '证书目录', type: 'text', def: 'tls', effect: 'restart', help: '相对路径以服务端工作目录为基准。' },
          { path: ['workspace'], label: 'Client 安装目录', type: 'text', def: '/opt/ServerStatus', effect: 'install', help: '一键安装脚本把 stat_client 与身份文件 .server_status_sys_id 放在此目录，并作为 systemd 工作目录。修改后只影响之后执行的安装。' },
        ],
      },
      {
        id: 'timing', title: '状态与时间',
        intro: '单位均为秒。低于 30 的值会被程序修正为 30（原版规则），页面显示修正后的有效值。',
        fields: [
          { path: ['offline_threshold'], label: '离线判定阈值', type: 'number', unit: '秒', def: 30, min: 0, floor: 30, effect: 'now', help: '超过该时长未收到上报即判定离线。' },
          { path: ['notify_interval'], label: '通知间隔', type: 'number', unit: '秒', def: 30, min: 0, floor: 30, effect: 'now', help: '两次通知检查之间的最短间隔。上下线与资源告警都按这个周期检查。' },
          { path: ['alert_duration'], label: '资源告警持续时长', type: 'number', unit: '秒', def: 120, min: 0, effect: 'now', help: '自定义告警（custom 模板 / Webhook 脚本）的条件需连续满足这么久才推送，短时尖峰不报。按通知间隔检查，实际在达到时长后的下一次检查发送。0 表示首次满足即发送。' },
          { path: ['alert_repeat'], label: '资源告警重复间隔', type: 'number', unit: '秒', def: 0, min: 0, effect: 'now', help: '告警发出后条件仍持续时，每隔这么久再提醒一次。0 表示恢复前不再重复；恢复后再次超阈值会重新计时。' },
          { path: ['group_gc'], label: '动态节点清理间隔', type: 'number', unit: '秒', def: 30, min: 0, floor: 30, effect: 'now', help: '注册组（动态）节点停止上报超过该时长后从状态页移除；后台节点列表仍保留其最近出现记录。需要在状态页保留离线动态节点时请调大（例如 86400）。应大于通知间隔，否则可能收不到掉线通知。' },
        ],
      },
      {
        id: 'admin', title: '管理与会话',
        intro: '管理员密码以 argon2 哈希保存，请在「账户」页修改；会话签名密钥（jwt_secret）可在「账户」页轮换，轮换会让所有已登录会话和 API 令牌失效。',
        fields: [
          { path: ['admin_user'], label: '管理员用户名', type: 'text', def: 'admin', effect: 'now', help: '用于登录后台与 /detail、/map 的 Basic 认证。修改后下次登录使用新用户名。' },
        ],
      },
      {
        id: 'appearance', title: '外观',
        intro: '状态页（/）使用的主题。所有主题读取同一份 /json/stats.json，显示名称、分组与顺序一致。可用 /?theme=<主题> 临时预览。',
        fields: [
          { path: ['web', 'theme'], label: '默认主题', type: 'select', def: 'default', effect: 'now',
            options: [['default', 'default（原默认主题）'], ['hotaru', 'hotaru（Hotaru 主题，按分组显示）']],
            help: '保存后访客下一次打开或刷新状态页即生效。主题资源缺失时自动回退默认主题。' },
        ],
      },
      {
        id: 'tgbot', title: 'Telegram 通知',
        fields: [
          { path: ['tgbot', 'enabled'], label: '启用', type: 'bool', def: false, effect: 'now' },
          { path: ['tgbot', 'bot_token'], label: 'Bot Token', type: 'secret', def: '', effect: 'now', clearTo: '' },
          { path: ['tgbot', 'chat_id'], label: 'Chat ID', type: 'text', def: '', effect: 'now', help: '接收通知的会话 ID：个人为数字 ID，群组为 -100 开头的 ID，频道可填 @频道名。机器人需先被拉进群组/频道。' },
          { path: ['tgbot', 'api_url'], label: 'Bot API 地址', type: 'text', def: '', effect: 'now', optional: true, help: '留空使用 https://api.telegram.org。服务器无法直连 Telegram 时，填写 Bot API 反向代理地址（如 https://tg.example.com）。' },
          ...notifierCommon('tgbot'),
        ],
      },
      {
        id: 'wechat', title: '企业微信通知',
        fields: [
          { path: ['wechat', 'enabled'], label: '启用', type: 'bool', def: false, effect: 'now' },
          { path: ['wechat', 'corp_id'], label: 'Corp ID', type: 'text', def: '', effect: 'now' },
          { path: ['wechat', 'corp_secret'], label: 'Corp Secret', type: 'secret', def: '', effect: 'now', clearTo: '' },
          { path: ['wechat', 'agent_id'], label: 'Agent ID', type: 'text', def: '', effect: 'now' },
          ...notifierCommon('wechat'),
        ],
      },
      {
        id: 'email', title: '邮件通知',
        fields: [
          { path: ['email', 'enabled'], label: '启用', type: 'bool', def: false, effect: 'now' },
          { path: ['email', 'server'], label: 'SMTP 服务器', type: 'text', def: '', effect: 'now', help: '如 smtp.example.com（使用 TLS）' },
          { path: ['email', 'username'], label: 'SMTP 用户名', type: 'text', def: '', effect: 'now' },
          { path: ['email', 'password'], label: 'SMTP 密码', type: 'secret', def: '', effect: 'now', clearTo: '' },
          { path: ['email', 'to'], label: '收件人', type: 'text', def: '', effect: 'now', help: '多个收件人用英文分号 ; 分隔' },
          { path: ['email', 'subject'], label: '邮件主题', type: 'text', def: '', effect: 'now' },
          ...notifierCommon('email'),
        ],
      },
      {
        id: 'log', title: '事件日志',
        intro: '把通知事件写入日志文件，常用于调试自定义告警。',
        fields: [
          { path: ['log', 'enabled'], label: '启用', type: 'bool', def: false, effect: 'now' },
          { path: ['log', 'log_dir'], label: '日志目录', type: 'text', def: '', effect: 'now' },
          { path: ['log', 'tpl'], label: '日志模板', type: 'multiline', rows: 4, def: '', effect: 'now', help: '每个事件渲染一行' },
        ],
      },
    ],

    // groups of fields that the server needs complete when the section is first created
    wholeSections: ['tgbot', 'wechat', 'email', 'log'],

    arrays: {
      hosts: {
        path: ['hosts'], title: '静态节点', itemTitle: (it) => it.name || '新节点',
        intro: '逐台预先配置的节点（hosts）。Client 以 -u <name> -p <password> 上报。name 是稳定身份标识，修改会让该节点被视为新节点。',
        effect: 'now',
        fields: [
          { key: 'name', label: '标识 name', type: 'text', required: true, help: '唯一，不可重复' },
          { key: 'password', label: '口令', type: 'secret', required: true },
          { key: 'alias', label: '默认显示名 alias', type: 'text', def: '', help: '为空时显示 name；后台「节点管理」中的改名优先' },
          { key: 'location', label: '位置', type: 'text', def: '', help: '国家缩写（如 cn、us）或旗帜 emoji' },
          { key: 'type', label: '类型', type: 'text', def: '', help: '如 kvm、vps' },
          { key: 'monthstart', label: '月流量起算日', type: 'number', def: 1, min: 1, max: 31, unit: '日', help: '未启用 vnstat 时，每月从该日 0 点重新统计流量' },
          { key: 'notify', label: '发送通知', type: 'bool', def: true },
          { key: 'disabled', label: '禁用', type: 'bool', def: false, help: '禁用后忽略该节点的上报' },
          { key: 'labels', label: '标签', type: 'text', def: '', wide: true, help: '如 os=debian;ndd=2027/01/01;spec=2C/4G/60G;（ndd 下次续费日，spec 规格）' },
        ],
      },
      hosts_group: {
        path: ['hosts_group'], title: '注册组模板', itemTitle: (it) => it.gid || '新注册组',
        intro: '动态注册（hosts_group）：同一组的所有机器共用 gid 与口令，首次上报时自动建档，无需逐台配置。修改模板的位置、类型、通知、标签会在保存后作用于新接入及现有动态节点；修改 gid 或口令后，用旧 gid/口令的 Client 将无法继续上报。',
        effect: 'now',
        fields: [
          { key: 'gid', label: '注册组 gid', type: 'text', required: true, help: '唯一，不可重复' },
          { key: 'password', label: '组口令', type: 'secret', required: true },
          { key: 'location', label: '位置', type: 'text', def: '' },
          { key: 'type', label: '类型', type: 'text', def: '' },
          { key: 'notify', label: '发送通知', type: 'bool', def: true },
          { key: 'labels', label: '标签', type: 'text', def: '', wide: true },
        ],
      },
      receiver: {
        path: ['webhook', 'receiver'], title: 'Webhook 接收器', itemTitle: (it, i) => (it.url ? it.url.replace(/^https?:\/\//, '').slice(0, 48) : '接收器 ' + (i + 1)),
        intro: '每个接收器独立开关。script 使用 rhai 脚本，返回 [是否发送, 请求体对象]。',
        effect: 'now',
        fields: [
          { key: 'enabled', label: '启用此接收器', type: 'bool', def: false },
          { key: 'url', label: 'URL', type: 'text', def: '', required: true, wide: true },
          { key: 'headers', label: '请求头', type: 'kv', def: {}, wide: true },
          { key: 'username', label: 'Basic 认证用户名（可选）', type: 'text', def: '', optional: true },
          { key: 'password', label: 'Basic 认证密码（可选）', type: 'secret', def: '', optional: true },
          { key: 'timeout', label: '超时', type: 'number', def: 5, min: 1, unit: '秒' },
          { key: 'script', label: '脚本 script', type: 'multiline', rows: 12, def: '[true, #{event: event, host: host}]', wide: true },
        ],
      },
    },
    webhookEnabled: { path: ['webhook', 'enabled'], label: 'Webhook 总开关', type: 'bool', def: false, effect: 'now' },
  };
})();
