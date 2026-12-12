//! One-line client install: address derivation, `/i` script rendering, `/dl` packages,
//! `/i/check` first-report verification, and the admin-side command builder.
use axum::{
    body::Body,
    extract::{Path, Query},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use minijinja::context;
use once_cell::sync::OnceCell;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use super::nodes;
use crate::jinja;
use crate::G_CONFIG;

const KIND: &str = "http";
pub const ARCHES: [&str; 2] = ["x86_64", "aarch64"];

static DIST_DIR: OnceCell<PathBuf> = OnceCell::new();

pub fn init_dist_dir(p: PathBuf) {
    let _ = DIST_DIR.set(p);
}

pub fn dist_dir() -> PathBuf {
    DIST_DIR.get().cloned().unwrap_or_else(|| super::data_path("dist"))
}

pub fn package_name(arch: &str) -> String {
    format!("stat_client-{arch}-unknown-linux-musl.tar.gz")
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Scheme and host the request was addressed to (baseline rules: URI scheme, then
/// X-Forwarded-Proto; Host, then X-Forwarded-Host).
pub fn request_origin(uri: &Uri, headers: &HeaderMap) -> (String, String) {
    let mut scheme = uri.scheme_str().unwrap_or("http").to_string();
    let mut host = "localhost".to_string();
    if let Some(s) = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) {
        scheme = s.to_string();
    }
    if let Some(h) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        host = h.to_string();
    }
    if let Some(h) = headers.get("x-forwarded-host").and_then(|v| v.to_str().ok()) {
        host = h.to_string();
    }
    (scheme, host)
}

#[derive(Debug, Clone, Serialize)]
pub struct Addrs {
    /// Base URL used to fetch the install script and client package.
    pub panel_url: String,
    pub panel_url_source: &'static str,
    /// Address written into the client's `-a` option.
    pub report_url: String,
    pub report_url_source: &'static str,
}

pub fn resolve_addrs(uri: &Uri, headers: &HeaderMap) -> Addrs {
    let cfg = G_CONFIG.get().unwrap();
    let (scheme, host) = request_origin(uri, headers);
    let (panel_url, panel_url_source) = if cfg.web.panel_url.is_empty() {
        (format!("{scheme}://{host}"), "derived")
    } else {
        (cfg.web.panel_url.trim_end_matches('/').to_string(), "config")
    };
    let (report_url, report_url_source) = if cfg.server_url.is_empty() {
        (format!("{scheme}://{host}/report"), "derived")
    } else {
        (cfg.server_url.clone(), "config")
    };
    Addrs {
        panel_url,
        panel_url_source,
        report_url,
        report_url_source,
    }
}

fn auth_install(params: &HashMap<String, String>) -> bool {
    let empty = String::new();
    let pass = params.get("pass").unwrap_or(&empty);
    let uid = params.get("uid").unwrap_or(&empty);
    let gid = params.get("gid").unwrap_or(&empty);
    if pass.is_empty() || (uid.is_empty() && gid.is_empty()) {
        return false;
    }
    let cfg = G_CONFIG.get().unwrap();
    if gid.is_empty() {
        cfg.auth(uid, pass)
    } else {
        cfg.group_auth(gid, pass)
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Escape for a systemd unit line: `$` and `%` are expanded by systemd, `\` starts an escape.
fn systemd_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "%%").replace('$', "$$")
}

/// `GET /i` — render the install script (baseline parameters and option mapping).
#[allow(clippy::too_many_lines)]
pub async fn init_client(uri: Uri, headers: HeaderMap, Query(params): Query<HashMap<String, String>>) -> Response {
    let invalid = String::new();
    let pass = params.get("pass").unwrap_or(&invalid);
    let uid = params.get("uid").unwrap_or(&invalid);
    let gid = params.get("gid").unwrap_or(&invalid);
    let alias = params.get("alias").unwrap_or(&invalid);

    if pass.is_empty() || (uid.is_empty() && gid.is_empty()) || (uid.is_empty() && alias.is_empty()) {
        return (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED.to_string()).into_response();
    }
    if !auth_install(&params) {
        return (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED.to_string()).into_response();
    }

    let cfg = G_CONFIG.get().unwrap();
    let addrs = resolve_addrs(&uri, &headers);
    let server_url = addrs.report_url.clone();
    let workspace = cfg.workspace.clone();
    let (scheme, domain) = request_origin(&uri, &headers);

    let debug = params.get("debug").is_some_and(|p| p.eq("1"));
    let vnstat = params.get("vnstat").is_some_and(|p| p.eq("1"));
    let disable_ping = params.get("ping").is_some_and(|p| p.eq("0"));
    let disable_tupd = params.get("tupd").is_some_and(|p| p.eq("0"));
    let disable_extra = params.get("extra").is_some_and(|p| p.eq("0"));
    let cn = params.get("cn").is_some_and(|p| p.eq("1"));
    let weight = params.get("weight").map_or(0_u64, |p| p.parse::<u64>().unwrap_or(0_u64));
    let vnstat_mr = params.get("vnstat-mr").map_or(1_u32, |p| p.parse::<u32>().unwrap_or(1_u32));
    let interval = params.get("interval").map_or(1_u32, |p| p.parse::<u32>().unwrap_or(1_u32));
    let notify = params.get("notify").is_none_or(|p| !p.eq("0"));
    let host_type = params.get("type").unwrap_or(&invalid);
    let location = params.get("loc").unwrap_or(&invalid);
    let cm = params.get("cm").unwrap_or(&invalid);
    let ct = params.get("ct").unwrap_or(&invalid);
    let cu = params.get("cu").unwrap_or(&invalid);
    let iface = params.get("iface").unwrap_or(&invalid);
    let exclude_iface = params.get("exclude-iface").unwrap_or(&invalid);

    // Client options. Values are single-quoted for the shell (the baseline used double quotes,
    // which let `$` and backticks in passwords/aliases be expanded on the target machine).
    let q = |s: &str| shell_quote(s);
    let mut client_opts = format!("-a {} -p {}", q(&server_url), q(pass));
    if debug {
        client_opts.push_str(" -d");
    }
    if vnstat {
        client_opts.push_str(" -n");
    }
    if 1 < vnstat_mr && vnstat_mr <= 28 {
        let _ = write!(client_opts, " --vnstat-mr {vnstat_mr}");
    }
    if disable_ping {
        client_opts.push_str(" --disable-ping");
    }
    if disable_tupd {
        client_opts.push_str(" --disable-tupd");
    }
    if disable_extra {
        client_opts.push_str(" --disable-extra");
    }
    if weight > 0 {
        let _ = write!(client_opts, " -w {weight}");
    }
    if !gid.is_empty() {
        let _ = write!(client_opts, " -g {}", q(gid));
        let _ = write!(client_opts, " --alias {}", q(alias));
    }
    if !uid.is_empty() {
        let _ = write!(client_opts, " -u {}", q(uid));
    }
    if !notify {
        client_opts.push_str(" --disable-notify");
    }
    if !host_type.is_empty() {
        let _ = write!(client_opts, " -t {}", q(host_type));
    }
    if !location.is_empty() {
        let _ = write!(client_opts, " --location {}", q(location));
    }
    for (flag, v) in [("--cm", cm), ("--ct", ct), ("--cu", cu)] {
        if !v.is_empty() && v.contains(':') {
            let _ = write!(client_opts, " {flag} {}", q(v));
        }
    }
    if !iface.is_empty() {
        let _ = write!(client_opts, " --iface {}", q(iface));
    }
    if !exclude_iface.is_empty() {
        let _ = write!(client_opts, " --exclude-iface {}", q(exclude_iface));
    }
    if interval > 0 {
        let _ = write!(client_opts, " --interval {interval}");
    }
    if let Some(ip_source) = params.get("ip-source").filter(|s| !s.is_empty()) {
        let _ = write!(client_opts, " --ip-source {}", q(ip_source));
    }

    let check_query = if gid.is_empty() {
        format!("uid={}&pass={}", enc(uid), enc(pass))
    } else {
        format!("gid={}&pass={}", enc(gid), enc(pass))
    };

    jinja::render_template(
        KIND,
        "client-init",
        context!(
            uid => uid, gid => gid, alias => alias,
            vnstat => vnstat, weight => weight, cn => cn,
            domain => domain, scheme => scheme,
            server_url => server_url, workspace => workspace,
            client_opts => client_opts,
            panel_url => addrs.panel_url,
            // shell-quoted / unit-escaped forms used by the script
            workspace_q => shell_quote(&workspace),
            panel_url_q => shell_quote(&addrs.panel_url),
            server_url_q => shell_quote(&server_url),
            check_query_q => shell_quote(&check_query),
            node_kind_q => if gid.is_empty() { "static" } else { "group" },
            uid_q => shell_quote(uid),
            workspace_unit => systemd_escape(&workspace),
            client_opts_unit => systemd_escape(&client_opts),
            pkg_version => env!("CARGO_PKG_VERSION"),
            server_now => super::session::now(),
        ),
        false,
    )
    .map(|contents| {
        (
            [
                (header::CONTENT_TYPE, "text/x-sh; charset=utf-8"),
                (header::CONTENT_DISPOSITION, r#"attachment; filename="client-init.sh""#),
                (header::CACHE_CONTROL, "no-store"),
            ],
            contents,
        )
            .into_response()
    })
    .unwrap_or_else(|_| (StatusCode::INTERNAL_SERVER_ERROR, StatusCode::INTERNAL_SERVER_ERROR.to_string()).into_response())
}

/// `GET /i/check?gid=..&pass=..&id=..` (or `uid=..&pass=..`) — has the server accepted a report
/// from this node? Used by the install script to confirm the first report.
pub async fn check(Query(params): Query<HashMap<String, String>>) -> Response {
    if !auth_install(&params) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let cfg = G_CONFIG.get().unwrap();
    let empty = String::new();
    let gid = params.get("gid").unwrap_or(&empty);
    let id = if gid.is_empty() {
        params.get("uid").unwrap_or(&empty)
    } else {
        params.get("id").unwrap_or(&empty)
    };
    let now = super::session::now();
    // `since` (server clock) lets the installer ask for a report made by the service it just
    // (re)started, so a report from the previous process cannot confirm a broken new setup.
    let since = params.get("since").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let seen = nodes::get(id).filter(|n| n.gid == *gid);
    let body = match seen {
        Some(n) => json!({
            "seen": true,
            "online": n.last_seen + cfg.offline_threshold >= now,
            "fresh": n.last_seen > since,
            "last_seen_ago": now.saturating_sub(n.last_seen),
        }),
        None => json!({ "seen": false, "online": false, "fresh": false }),
    };
    Json(body).into_response()
}

fn sha256_file(p: &std::path::Path) -> Option<String> {
    let data = std::fs::read(p).ok()?;
    Some(format!("{:x}", Sha256::digest(&data)))
}

/// `GET /dl/{file}` — client packages built for this server version.
pub async fn download(Path(file): Path<String>) -> Response {
    let (name, want_sum) = match file.strip_suffix(".sha256") {
        Some(n) => (n.to_string(), true),
        None => (file.clone(), false),
    };
    if !ARCHES.iter().any(|a| package_name(a) == name) {
        return (StatusCode::NOT_FOUND, "404").into_response();
    }
    let path = dist_dir().join(&name);
    if want_sum {
        return match sha256_file(&path) {
            Some(s) => ([(header::CONTENT_TYPE, "text/plain")], format!("{s}  {name}\n")).into_response(),
            None => (StatusCode::NOT_FOUND, "404").into_response(),
        };
    }
    match tokio::fs::read(&path).await {
        Ok(data) => (
            [
                (header::CONTENT_TYPE, "application/gzip".to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            ],
            Body::from(data),
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "404").into_response(),
    }
}

#[derive(Debug, Serialize)]
pub struct PackageInfo {
    pub arch: &'static str,
    pub file: String,
    pub present: bool,
    pub sha256: Option<String>,
}

pub fn packages() -> Vec<PackageInfo> {
    ARCHES
        .iter()
        .map(|a| {
            let file = package_name(a);
            let p = dist_dir().join(&file);
            PackageInfo {
                arch: a,
                present: p.is_file(),
                sha256: sha256_file(&p),
                file,
            }
        })
        .collect()
}

/// The report URL must reach a port this server listens on, unless something (reverse proxy,
/// NAT port forward) sits in between. Point out the common mistake of only changing the public
/// port, and a listen port that was changed but not yet applied by a restart.
fn listen_warnings(report_url: &str) -> Vec<String> {
    let cfg = G_CONFIG.get().unwrap();
    let u = super::api::parse_report_url(report_url);
    let scheme = u["scheme"].as_str().unwrap_or_default();
    let Some(key) = super::api::listen_key_for(scheme) else { return vec![] };
    let port = u["port"].as_u64().unwrap_or(if scheme == "http" { 80 } else { 9394 });
    let saved = if key == "http_addr" { &cfg.http_addr } else { &cfg.grpc_addr };
    let running = super::runtime::boot().map_or(saved.as_str(), |b| if key == "http_addr" { b.http_addr.as_str() } else { b.grpc_addr.as_str() });
    let port_of = |a: &str| a.rsplit_once(':').and_then(|(_, p)| p.parse::<u64>().ok());
    let mut w = vec![];
    if port_of(saved) != port_of(running) {
        w.push(format!(
            "{key} 已改为 {saved}，但服务端仍在监听 {running}：请先重启服务端（systemctl restart stat_server），再复制安装命令"
        ));
    } else if port_of(running) != Some(port) {
        w.push(format!(
            "上报端口 {port} 与服务端监听端口（{key} = {running}）不一致：若没有反向代理或端口转发，Client 将无法连接。可在「对外地址」勾选「同时修改本机监听端口」"
        ));
    }
    w
}

/// Commands the admin copies. `target` is `group:<gid>` or `host:<name>`.
pub fn build_commands(target: &str, addrs: &Addrs) -> Result<serde_json::Value, String> {
    let cfg = G_CONFIG.get().unwrap();
    let (kind, id) = target.split_once(':').ok_or("target 格式应为 group:<gid> 或 host:<name>")?;
    let base = format!("{}/i", addrs.panel_url);
    let query = match kind {
        "group" => {
            let g = cfg.hosts_group_map.get(id).ok_or_else(|| format!("注册组 `{id}` 不存在"))?;
            // `$(hostname)` is expanded on each target machine; hostnames are URL-safe.
            format!("gid={}&pass={}&alias=$(hostname)", enc(&g.gid), enc(&g.password))
        }
        "host" => {
            let h = cfg.hosts_map.get(id).ok_or_else(|| format!("静态节点 `{id}` 不存在"))?;
            format!("uid={}&pass={}", enc(&h.name), enc(&h.password))
        }
        _ => return Err("target 格式应为 group:<gid> 或 host:<name>".into()),
    };
    let url = format!("{base}?{query}");
    let curl = format!("curl -fsSL \"{url}\" | bash");
    let wget = format!("wget -qO- \"{url}\" | bash");

    let mut warnings = vec![];
    let lower = addrs.report_url.to_lowercase();
    for (name, u) in [("上报地址", &lower), ("安装入口地址", &addrs.panel_url.to_lowercase())] {
        if u.contains("://localhost") || u.contains("://127.") || u.contains("://[::1]") {
            warnings.push(format!("{name}指向本机回环地址，其他服务器无法访问，请在「对外地址」中设置域名或公网 IP"));
        }
    }
    // a derived URL carries the port the admin reached us on, which already goes through any
    // port mapping or proxy; only an explicitly configured address can miss the listener
    if addrs.report_url_source == "config" {
        warnings.extend(listen_warnings(&addrs.report_url));
    }
    if addrs.report_url_source == "derived" {
        warnings.push("上报地址未显式配置，当前按你访问后台所用的地址推导；建议在「对外地址」中设置".into());
    }
    if packages().iter().all(|p| !p.present) {
        warnings.push(format!("服务器上没有 Client 安装包（{}），安装会在下载步骤失败", dist_dir().display()));
    }
    Ok(json!({
        "install_url": url,
        "curl": curl,
        "wget": wget,
        "warnings": warnings,
    }))
}
