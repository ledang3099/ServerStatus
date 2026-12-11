// Generates docs/字段对照表.md from web/admin/schema.js (the admin form's field catalogue).
//   docker run --rm -v "$PWD":/w -w /w node:18-bookworm node scripts/gen-field-table.js
const fs = require('fs');
const vm = require('vm');
const ctx = { window: {} };
vm.runInNewContext(fs.readFileSync('web/admin/schema.js', 'utf8'), ctx);
const S = ctx.window.SSR_SCHEMA;
const EFFECT = { now: '保存即生效', restart: '重启服务端后生效', install: '影响之后生成的安装脚本' };
const TYPE = { text: '文本', number: '数字', bool: '开关', select: '下拉', secret: '敏感值（保留/替换/清空）', multiline: '多行文本', kv: '键值表' };
const esc = (s) => String(s ?? '').replace(/\|/g, '\\|').replace(/\n/g, ' ');
const def = (f) => (f.def === undefined ? '' : '`' + esc(typeof f.def === 'object' ? JSON.stringify(f.def) : f.def) + '`');
const cons = (f) => [f.options ? '可选 ' + f.options.map((o) => o[0]).join(' / ') : '', f.min !== undefined ? '≥' + f.min : '', f.max !== undefined ? '≤' + f.max : '', f.floor ? '<' + f.floor + ' 按 ' + f.floor : '', f.required ? '必填' : '', f.check === 'socket' ? 'IP:端口' : ''].filter(Boolean).join('，');
let out = `# config.toml 字段对照表

本表由 \`scripts/gen-field-table.js\` 从后台表单目录 \`web/admin/schema.js\` 生成，与后台页面一一对应。
Rust 结构定义见 \`server/src/config.rs\`。字段缺省时使用“默认值”列。

| 配置键 | 后台位置 | 名称 | 控件 | 默认值 | 约束 | 生效 | 说明 |
|---|---|---|---|---|---|---|---|
`;
for (const sec of S.sections) {
  for (const f of sec.fields) {
    out += `| \`${f.path.join('.')}\` | ${sec.title} | ${esc(f.label)} | ${TYPE[f.type] || f.type}${f.unit ? '（' + f.unit + '）' : ''} | ${def(f)} | ${esc(cons(f))} | ${EFFECT[f.effect]} | ${esc(f.help)} |\n`;
  }
}
const w = S.webhookEnabled;
out += `| \`${w.path.join('.')}\` | Webhook | ${w.label} | 开关 | ${def(w)} |  | ${EFFECT[w.effect]} | 各接收器另有独立开关 |\n`;
for (const a of Object.values(S.arrays)) {
  for (const f of a.fields) {
    out += `| \`${a.path.join('.')}[].${f.key}\` | ${a.title} | ${esc(f.label)} | ${TYPE[f.type] || f.type}${f.unit ? '（' + f.unit + '）' : ''} | ${def(f)} | ${esc(cons(f))} | ${EFFECT[a.effect]} | ${esc(f.help)} |\n`;
  }
}
out += `
## 由专用页面维护的键

| 配置键 | 后台位置 | 说明 |
|---|---|---|
| \`admin_pass\` | 账户与安全 → 修改密码 | argon2id 哈希；旧明文在启动时自动迁移（先备份）。忘记密码：\`stat_server -c config.toml --admin-passwd\` |
| \`jwt_secret\` | 账户与安全 → 轮换会话密钥 | 留空自动生成；轮换后所有会话与 API 令牌失效 |
| \`server_url\` | 对外地址 | Client 上报地址，可只改域名/端口；留空时按访问安装入口的地址推导 |
| \`web.panel_url\` | 对外地址 | 安装入口地址（下载脚本与 Client 包） |
| \`display_groups[].{id,name,order}\` | 节点管理 → 展示分组 | 仅影响展示，不影响上报与注册组 |
| \`node_profiles.<节点标识>.{display_name,note,group,order}\` | 节点管理 → 编辑 | 显示名、私有备注（不公开）、展示分组、整数排序（升序，同值按标识） |

## 旧配置兼容

- 原版 config.toml 可直接使用；新增键均有默认值，缺省时行为与原版一致（未设排序的旧配置保持原版顺序）。
- 原版写入的明文 \`admin_pass\` 在首次启动时迁移为哈希，迁移前生成 \`config.toml.bak-<时间>\`。
- 后台不认识的键和全部注释在保存时原样保留。
`;
fs.writeFileSync('docs/字段对照表.md', out);
console.log('rows:', out.split('\n').filter((l) => l.startsWith('| `')).length);
