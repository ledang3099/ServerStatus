// Modified in this fork: hot-reloadable config holder, structured parse/validation
// errors, admin password hashing support, web/display-group/node-profile sections.
#![deny(warnings)]
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs;
use std::net::SocketAddr;
use std::sync::RwLock;

use crate::notifier;

fn default_as_true() -> bool {
    true
}
fn default_grpc_addr() -> String {
    "0.0.0.0:9394".to_string()
}
fn default_http_addr() -> String {
    "0.0.0.0:8080".to_string()
}
fn default_workspace() -> String {
    "/opt/ServerStatus".to_string()
}
fn default_tls_dir() -> String {
    "tls".to_string()
}
fn default_theme() -> String {
    "default".to_string()
}

/// Lower bound the baseline silently applies to the three interval settings (seconds).
pub const MIN_INTERVAL_SECS: u64 = 30;

fn default_alert_duration() -> u64 {
    120
}
/// Themes bundled in this build. `default` is always present.
pub const THEMES: [&str; 2] = ["default", "hotaru"];

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Host {
    pub name: String,
    pub password: String,
    #[serde(default = "Default::default")]
    pub alias: String,
    #[serde(default = "Default::default")]
    pub location: String,
    #[serde(default = "Default::default")]
    pub r#type: String,
    #[serde(default = "u32::default")]
    pub monthstart: u32,
    #[serde(default = "default_as_true")]
    pub notify: bool,
    #[serde(default = "bool::default")]
    pub disabled: bool,
    #[serde(default = "Default::default")]
    pub labels: String,

    #[serde(skip_deserializing)]
    pub last_network_in: u64,
    #[serde(skip_deserializing)]
    pub last_network_out: u64,

    // user data
    #[serde(skip_serializing, skip_deserializing)]
    pub pos: usize,
    #[serde(default = "Default::default", skip_serializing)]
    pub weight: u64,
    #[serde(default = "Default::default")]
    pub gid: String,
    #[serde(default = "Default::default")]
    pub latest_ts: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HostGroup {
    pub gid: String,
    pub password: String,
    #[serde(default = "Default::default")]
    pub location: String,
    #[serde(default = "Default::default")]
    pub r#type: String,
    #[serde(default = "default_as_true")]
    pub notify: bool,
    // user data
    #[serde(skip_serializing, skip_deserializing)]
    pub pos: usize,
    #[serde(default = "Default::default", skip_serializing)]
    pub weight: u64,
    #[serde(default = "Default::default")]
    pub labels: String,
}

impl HostGroup {
    pub fn inst_host(&self, name: &str) -> Host {
        Host {
            name: name.to_owned(),
            gid: self.gid.clone(),
            password: self.password.clone(),
            location: self.location.clone(),
            r#type: self.r#type.clone(),
            monthstart: 1,
            notify: self.notify,
            pos: self.pos,
            weight: self.weight,
            labels: self.labels.clone(),
            ..Default::default()
        }
    }
}

/// `[web]` — settings added by this fork for the status page and installer.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WebConfig {
    /// Theme served at `/`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Public base URL of this panel used in install commands (`/i`, `/dl`).
    /// Empty: derived from the admin's request.
    #[serde(default = "Default::default")]
    pub panel_url: String,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            panel_url: String::new(),
        }
    }
}

/// `[[display_groups]]` — presentation-only grouping of nodes (independent of `hosts_group.gid`).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DisplayGroup {
    pub id: String,
    pub name: String,
    #[serde(default = "Default::default")]
    pub order: i64,
}

/// `[node_profiles."<node id>"]` — admin-maintained presentation data for one node.
/// The key is the stable report identity: `hosts[].name` or the client's sys id in group mode.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct NodeProfile {
    #[serde(default = "Default::default", skip_serializing_if = "String::is_empty")]
    pub display_name: String,
    /// Admin-only note. Never exposed by public endpoints.
    #[serde(default = "Default::default", skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default = "Default::default", skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default = "Default::default", skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
}

impl NodeProfile {
    pub fn is_empty(&self) -> bool {
        self.display_name.is_empty() && self.note.is_empty() && self.group.is_empty() && self.order.is_none()
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    #[serde(default = "default_http_addr")]
    pub http_addr: String,
    #[serde(default = "default_grpc_addr")]
    pub grpc_addr: String,
    #[serde(default = "Default::default")]
    pub notify_interval: u64,
    #[serde(default = "Default::default")]
    pub offline_threshold: u64,
    /// resource alert: the condition must hold this long (seconds) before it is sent
    #[serde(default = "default_alert_duration")]
    pub alert_duration: u64,
    /// resource alert: resend interval while it keeps holding; 0 = once until it recovers
    #[serde(default = "Default::default")]
    pub alert_repeat: u64,
    #[serde(default = "Default::default")]
    pub grpc_tls: u32,
    #[serde(default = "default_tls_dir")]
    pub tls_dir: String,
    // admin user & pass (pass is an argon2 PHC hash after migration)
    pub admin_user: Option<String>,
    #[serde(skip_serializing)]
    pub admin_pass: Option<String>,
    #[serde(skip_serializing)]
    pub jwt_secret: Option<String>,

    #[serde(default = "Default::default")]
    pub tgbot: notifier::tgbot::Config,
    #[serde(default = "Default::default")]
    pub wechat: notifier::wechat::Config,
    #[serde(default = "Default::default")]
    pub email: notifier::email::Config,
    #[serde(default = "Default::default")]
    pub log: notifier::log::Config,
    #[serde(default = "Default::default")]
    pub webhook: notifier::webhook::Config,

    #[serde(default = "Default::default")]
    pub hosts: Vec<Host>,
    #[serde(default = "Default::default")]
    pub hosts_group: Vec<HostGroup>,
    #[serde(default = "Default::default")]
    pub group_gc: u64,

    // deploy
    #[serde(default = "Default::default")]
    pub server_url: String,
    #[serde(default = "default_workspace")]
    pub workspace: String,

    #[serde(default = "Default::default")]
    pub web: WebConfig,
    #[serde(default = "Default::default")]
    pub display_groups: Vec<DisplayGroup>,
    #[serde(default = "Default::default")]
    pub node_profiles: BTreeMap<String, NodeProfile>,

    #[serde(skip_deserializing)]
    pub hosts_map: HashMap<String, Host>,

    #[serde(skip_deserializing)]
    pub hosts_group_map: HashMap<String, HostGroup>,

    /// Problems found while loading that did not prevent startup (shown in the admin UI).
    #[serde(skip)]
    pub warnings: Vec<String>,
}

impl Config {
    pub fn auth(&self, user: &str, pass: &str) -> bool {
        if let Some(o) = self.hosts_map.get(user) {
            return pass.eq(o.password.as_str());
        }
        false
    }
    pub fn group_auth(&self, gid: &str, pass: &str) -> bool {
        if let Some(o) = self.hosts_group_map.get(gid) {
            return pass.eq(o.password.as_str());
        }
        false
    }
    pub fn admin_auth(&self, user: &str, pass: &str) -> bool {
        if let (Some(u), Some(p)) = (self.admin_user.as_ref(), self.admin_pass.as_ref()) {
            return user.eq(u.as_str()) && crate::admin::password::verify(pass, p);
        }
        false
    }

    pub fn to_json_value(&self) -> Result<Value> {
        serde_json::to_value(self).map_err(anyhow::Error::new)
    }

    pub fn display_group(&self, id: &str) -> Option<&DisplayGroup> {
        if id.is_empty() {
            return None;
        }
        self.display_groups.iter().find(|g| g.id == id)
    }
}

/// A config load failure with an optional 1-based line/column taken from the TOML parser.
#[derive(Debug, Clone, Serialize)]
pub struct LoadError {
    pub message: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub field: Option<String>,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(field) = &self.field {
            write!(f, "{field}: ")?;
        }
        if let (Some(l), Some(c)) = (self.line, self.column) {
            write!(f, "第 {l} 行第 {c} 列: ")?;
        }
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LoadError {}

fn line_col(content: &str, offset: usize) -> (usize, usize) {
    let before = &content[..offset.min(content.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |s| s.chars().count()) + 1;
    (line, col)
}

fn field_err(field: impl Into<String>, msg: impl Into<String>) -> LoadError {
    LoadError {
        message: msg.into(),
        line: None,
        column: None,
        field: Some(field.into()),
    }
}

fn check_socket_addr(field: &str, v: &str, errs: &mut Vec<LoadError>) {
    if v.parse::<SocketAddr>().is_err() {
        errs.push(field_err(field, format!("监听地址无效: `{v}`，格式应为 IP:端口，如 0.0.0.0:8080 或 [::]:8080")));
    }
}

/// Validate a client-facing report URL (`server_url`). Empty is allowed (auto derive).
pub fn validate_report_url(v: &str) -> std::result::Result<(), String> {
    if v.is_empty() {
        return Ok(());
    }
    let u = url::Url::parse(v).map_err(|e| format!("不是合法的 URL: {e}"))?;
    match u.scheme() {
        "http" | "https" | "grpc" | "grpcs" => {}
        s => return Err(format!("不支持的协议 `{s}`，可选 http、https、grpc、grpcs")),
    }
    let host = u.host_str().unwrap_or_default();
    validate_public_host(host)?;
    if let Some(p) = u.port() {
        if p == 0 {
            return Err("端口范围为 1–65535".into());
        }
    }
    Ok(())
}

/// A host the clients can reach: not empty, no wildcard/listen-any address, no path or glob characters.
pub fn validate_public_host(host: &str) -> std::result::Result<(), String> {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.is_empty() {
        return Err("域名不能为空".into());
    }
    if h.contains(['/', '*', '?', '#', ' ', '@']) {
        return Err("域名只能是主机名或 IP，不能包含路径、通配符或空格".into());
    }
    if h == "0.0.0.0" || h == "::" {
        return Err("不能使用通配监听地址 0.0.0.0 或 ::，请填写 Client 可以访问的域名或 IP".into());
    }
    Ok(())
}

fn validate(o: &Config, strict: bool) -> (Vec<LoadError>, Vec<String>) {
    let mut errs = Vec::new();
    let mut warns = Vec::new();

    check_socket_addr("http_addr", &o.http_addr, &mut errs);
    check_socket_addr("grpc_addr", &o.grpc_addr, &mut errs);
    if o.grpc_tls > 2 {
        errs.push(field_err("grpc_tls", "只能是 0（关闭）、1（TLS）或 2（mTLS）"));
    } else if o.grpc_tls > 0 {
        let dir = std::path::Path::new(&o.tls_dir);
        let mut need = vec!["server.pem", "server.key"];
        if o.grpc_tls == 2 {
            need.push("ca.pem");
        }
        for f in need {
            if !dir.join(f).is_file() {
                let msg = format!("grpc_tls={} 需要证书文件 {}，当前不存在", o.grpc_tls, dir.join(f).display());
                if strict {
                    errs.push(field_err("tls_dir", msg));
                } else {
                    warns.push(msg);
                }
            }
        }
    }

    let mut names = HashSet::new();
    for (i, h) in o.hosts.iter().enumerate() {
        let f = format!("hosts[{i}]");
        if h.name.trim().is_empty() {
            errs.push(field_err(format!("{f}.name"), "节点标识 name 不能为空"));
        } else if !names.insert(h.name.as_str()) {
            errs.push(field_err(format!("{f}.name"), format!("节点标识 `{}` 重复", h.name)));
        }
        if h.password.is_empty() {
            errs.push(field_err(format!("{f}.password"), "节点口令不能为空"));
        }
        if h.monthstart > 31 {
            errs.push(field_err(format!("{f}.monthstart"), "月流量起算日应为 1–31"));
        }
    }
    let mut gids = HashSet::new();
    for (i, g) in o.hosts_group.iter().enumerate() {
        let f = format!("hosts_group[{i}]");
        if g.gid.trim().is_empty() {
            errs.push(field_err(format!("{f}.gid"), "注册组 gid 不能为空"));
        } else if !gids.insert(g.gid.as_str()) {
            errs.push(field_err(format!("{f}.gid"), format!("注册组 gid `{}` 重复", g.gid)));
        }
        if g.password.is_empty() {
            errs.push(field_err(format!("{f}.password"), "注册组口令不能为空"));
        }
    }

    for (i, r) in o.webhook.receiver.iter().enumerate() {
        if r.enabled && url::Url::parse(&r.url).is_err() {
            errs.push(field_err(format!("webhook.receiver[{i}].url"), "启用的接收器需要合法的 URL"));
        }
        if r.enabled {
            if let Err(e) = notifier::webhook::check_script(&r.script) {
                errs.push(field_err(format!("webhook.receiver[{i}].script"), format!("脚本无法编译：{e}")));
            }
        }
    }
    validate_notifiers(o, &mut errs);

    if let Err(e) = validate_report_url(&o.server_url) {
        errs.push(field_err("server_url", e));
    }
    if !o.web.panel_url.is_empty() {
        match url::Url::parse(&o.web.panel_url) {
            Ok(u) if matches!(u.scheme(), "http" | "https") => {
                if let Err(e) = validate_public_host(u.host_str().unwrap_or_default()) {
                    errs.push(field_err("web.panel_url", e));
                }
            }
            _ => errs.push(field_err("web.panel_url", "安装入口地址应为 http(s)://域名[:端口]")),
        }
    }
    if !THEMES.contains(&o.web.theme.as_str()) {
        let msg = format!("未知主题 `{}`，可选: {}", o.web.theme, THEMES.join(", "));
        if strict {
            errs.push(field_err("web.theme", msg));
        } else {
            warns.push(format!("{msg}；已回退默认主题"));
        }
    }

    let mut group_ids = HashSet::new();
    for (i, g) in o.display_groups.iter().enumerate() {
        if g.id.trim().is_empty() || !group_ids.insert(g.id.as_str()) {
            errs.push(field_err(format!("display_groups[{i}].id"), "展示分组 id 为空或重复"));
        }
        if g.name.trim().is_empty() {
            errs.push(field_err(format!("display_groups[{i}].name"), "展示分组名称不能为空"));
        }
    }
    for (id, p) in &o.node_profiles {
        if !p.group.is_empty() && !group_ids.contains(p.group.as_str()) {
            let msg = format!("节点 `{id}` 引用了不存在的展示分组 `{}`，按未分组显示", p.group);
            warns.push(msg);
        }
    }

    (errs, warns)
}

/// Enabled notification channels must be usable: a template, script or address that does not
/// parse would otherwise only fail (or, in the baseline, abort the server) when an event fires.
fn validate_notifiers(o: &Config, errs: &mut Vec<LoadError>) {
    fn tpl(errs: &mut Vec<LoadError>, field: String, src: &str) {
        if let Err(e) = crate::jinja::check_template(src) {
            errs.push(field_err(field, format!("模板语法错误，{e}")));
        }
    }
    fn need(errs: &mut Vec<LoadError>, field: &str, v: &str, what: &str) {
        let v = v.trim();
        if v.is_empty() || (v.starts_with('<') && v.ends_with('>')) {
            errs.push(field_err(field, format!("启用后需要填写{what}")));
        }
    }
    let templated: [(&str, bool, [&str; 3]); 3] = [
        ("tgbot", o.tgbot.enabled, [&o.tgbot.online_tpl, &o.tgbot.offline_tpl, &o.tgbot.custom_tpl]),
        ("wechat", o.wechat.enabled, [&o.wechat.online_tpl, &o.wechat.offline_tpl, &o.wechat.custom_tpl]),
        ("email", o.email.enabled, [&o.email.online_tpl, &o.email.offline_tpl, &o.email.custom_tpl]),
    ];
    for (sec, enabled, tpls) in templated {
        if enabled {
            for (k, src) in ["online_tpl", "offline_tpl", "custom_tpl"].iter().zip(tpls) {
                tpl(errs, format!("{sec}.{k}"), src);
            }
        }
    }
    if o.tgbot.enabled {
        need(errs, "tgbot.bot_token", &o.tgbot.bot_token, " Bot Token");
        need(errs, "tgbot.chat_id", &o.tgbot.chat_id, " Chat ID");
        if !o.tgbot.api_url.trim().is_empty() {
            match url::Url::parse(o.tgbot.api_url.trim()) {
                Ok(u) if matches!(u.scheme(), "http" | "https") => {}
                _ => errs.push(field_err("tgbot.api_url", "API 地址应为 http(s)://域名[:端口][/路径]，留空使用官方地址")),
            }
        }
    }
    if o.wechat.enabled {
        need(errs, "wechat.corp_id", &o.wechat.corp_id, " Corp ID");
        need(errs, "wechat.corp_secret", &o.wechat.corp_secret, " Corp Secret");
        need(errs, "wechat.agent_id", &o.wechat.agent_id, " Agent ID");
    }
    if o.email.enabled {
        need(errs, "email.server", &o.email.server, " SMTP 服务器");
        if let Err(e) = notifier::email::parse_addresses(&o.email) {
            let field = if e.starts_with("SMTP") { "email.username" } else { "email.to" };
            errs.push(field_err(field, e));
        }
    }
    if o.log.enabled {
        need(errs, "log.log_dir", &o.log.log_dir, "日志目录");
        tpl(errs, "log.tpl".into(), &o.log.tpl);
    }
}

/// Parse and validate. `strict` turns soft problems (missing TLS files, unknown theme) into errors;
/// it is used when the admin saves, while startup/reload stays lenient like the baseline.
pub fn parse(content: &str, strict: bool) -> std::result::Result<Config, Vec<LoadError>> {
    let mut o = toml::from_str::<Config>(content).map_err(|e| {
        let (line, column) = e.span().map_or((None, None), |s| {
            let (l, c) = line_col(content, s.start);
            (Some(l), Some(c))
        });
        vec![LoadError {
            message: e.message().to_string(),
            line,
            column,
            field: None,
        }]
    })?;

    let (errs, warns) = validate(&o, strict);
    if !errs.is_empty() {
        return Err(errs);
    }
    o.warnings = warns;
    normalize(&mut o);
    Ok(o)
}

fn normalize(o: &mut Config) {
    o.hosts_map = HashMap::new();
    for (idx, host) in o.hosts.iter_mut().enumerate() {
        host.pos = idx;
        if host.alias.is_empty() {
            host.alias = host.name.clone();
        }
        if host.monthstart < 1 || host.monthstart > 31 {
            host.monthstart = 1;
        }
        host.weight = 10000_u64 - idx as u64;
        o.hosts_map.insert(host.name.clone(), host.clone());
    }

    o.hosts_group_map = HashMap::new();
    for (idx, group) in o.hosts_group.iter_mut().enumerate() {
        group.pos = idx;
        group.weight = (10000 - (1 + idx) * 100) as u64;
        o.hosts_group_map.insert(group.gid.clone(), group.clone());
    }

    if o.offline_threshold < MIN_INTERVAL_SECS {
        o.offline_threshold = MIN_INTERVAL_SECS;
    }
    if o.notify_interval < MIN_INTERVAL_SECS {
        o.notify_interval = MIN_INTERVAL_SECS;
    }
    if o.group_gc < MIN_INTERVAL_SECS {
        o.group_gc = MIN_INTERVAL_SECS;
    }
    if !THEMES.contains(&o.web.theme.as_str()) {
        o.web.theme = default_theme();
    }

    if o.admin_user.as_ref().is_none_or(String::is_empty) {
        o.admin_user = Some("admin".to_string());
    }
    // admin_pass / jwt_secret are filled by admin::bootstrap, which can persist them.
}

pub fn errors_to_string(errs: &[LoadError]) -> String {
    errs.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
}

/// Global, hot-swappable configuration. Each published `Config` is leaked so the rest of the
/// server can keep holding `&'static Config`; reloads are rare admin actions.
pub struct ConfigCell(RwLock<Option<&'static Config>>);

impl ConfigCell {
    pub const fn new() -> Self {
        Self(RwLock::new(None))
    }
    pub fn get(&self) -> Option<&'static Config> {
        *self.0.read().unwrap()
    }
    pub fn set(&self, cfg: Config) -> &'static Config {
        let leaked: &'static Config = Box::leak(Box::new(cfg));
        *self.0.write().unwrap() = Some(leaked);
        leaked
    }
}

pub fn from_env() -> Result<(String, Config)> {
    let content = env::var("SRV_CONF").map_err(|_| anyhow!("can't load config from env `SRV_CONF`"))?;
    let cfg = parse(&content, false).map_err(|e| anyhow!(errors_to_string(&e)))?;
    Ok((content, cfg))
}

pub fn from_file(path: &str) -> Result<(String, Config)> {
    let content = fs::read_to_string(path).map_err(|e| anyhow!("读取配置文件 {path} 失败: {e}"))?;
    let cfg = parse(&content, false).map_err(|e| anyhow!(errors_to_string(&e)))?;
    Ok((content, cfg))
}

pub fn test_from_file(path: &str) -> Result<()> {
    from_file(path).map(|_| ())
}

#[cfg(test)]
mod notify_validation_tests {
    use super::parse;

    fn fields(src: &str) -> Vec<String> {
        parse(src, true).err().unwrap_or_default().into_iter().filter_map(|e| e.field).collect()
    }

    #[test]
    fn enabled_channels_are_checked() {
        let base = include_str!("../../config.toml");
        assert!(parse(base, true).is_ok(), "the shipped sample must load");
        let bad_tpl = format!("{base}\n[tgbot]\nenabled = true\nbot_token = \"1:x\"\nchat_id = \"1\"\ntitle = \"\"\nonline_tpl = \"{{{{ host.alias \"\noffline_tpl = \"\"\ncustom_tpl = \"\"\n");
        // a table may appear only once: replace the sample's [tgbot] instead of appending
        let bad_tpl = bad_tpl.replacen("[tgbot]\n# 开关 true 打开\nenabled = false", "[tgbot_sample_disabled]\nenabled = false", 1);
        assert!(fields(&bad_tpl).contains(&"tgbot.online_tpl".to_string()), "{:?}", fields(&bad_tpl));
        let no_token = base.replacen("# 开关 true 打开\nenabled = false", "enabled = true", 1);
        assert!(fields(&no_token).contains(&"tgbot.bot_token".to_string()));
        let bad_mail = base
            .replacen("[email]\nenabled = false", "[email]\nenabled = true", 1)
            .replacen("to = \"user1@email.com;user2@email.com\"", "to = \"nope\"", 1);
        assert_eq!(fields(&bad_mail), vec!["email.to".to_string()]);
        let good_mail = base.replacen("[email]\nenabled = false", "[email]\nenabled = true", 1);
        assert!(parse(&good_mail, true).is_ok(), "two ;-separated recipients are valid");
    }
}
