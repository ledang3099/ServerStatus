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
    /// HTTP report address (`mode=http`): the configured one when it is http(s), else derived.
    pub http_report_url: String,
    pub http_report_url_source: &'static str,
    /// gRPC report address (`mode=grpc`): the configured one when it is grpc(s), else the host
    /// of the HTTP report address with the gRPC listen port.
    pub grpc_report_url: String,
    pub grpc_report_url_source: &'static str,
    /// `grpc_tls` the server runs with: 0 plain, 1 TLS, 2 mTLS.
    pub grpc_tls: u32,
}

/// Port of a listen address such as `0.0.0.0:9394` / `[::]:9394`.
fn listen_port(addr: &str) -> Option<u16> {
    addr.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// gRPC listen port and `grpc_tls` the server is running with (saved values before boot).
pub fn running_grpc() -> (u16, u32) {
    let cfg = G_CONFIG.get().unwrap();
    let (addr, tls) = super::runtime::boot().map_or((cfg.grpc_addr.as_str(), cfg.grpc_tls), |b| (b.grpc_addr.as_str(), b.grpc_tls));
    (listen_port(addr).unwrap_or(9394), tls)
}

/// `grpc://<host>:<port>` with the host of `url` (brackets kept for IPv6).
fn grpc_url_from(url: &str, port: u16) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = match u.host()? {
        url::Host::Ipv6(a) => format!("[{a}]"),
        h => h.to_string(),
    };
    Some(format!("grpc://{host}:{port}"))
}

pub fn is_grpc(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.starts_with("grpc://") || l.starts_with("grpcs://")
}

pub fn resolve_addrs(uri: &Uri, headers: &HeaderMap) -> Addrs {
    let cfg = G_CONFIG.get().unwrap();
    let (scheme, host) = request_origin(uri, headers);
    let (panel_url, panel_url_source) = if cfg.web.panel_url.is_empty() {
        (format!("{scheme}://{host}"), "derived")
    } else {
        (cfg.web.panel_url.trim_end_matches('/').to_string(), "config")
    };
    // clients fetch the script from panel_url, so that is the origin they derive it from
    let derived = if panel_url_source == "config" { format!("{panel_url}/report") } else { format!("{scheme}://{host}/report") };
    let (report_url, report_url_source) =
        if cfg.server_url.is_empty() { (derived.clone(), "derived") } else { (cfg.server_url.clone(), "config") };
    let (http_report_url, http_report_url_source) =
        if cfg.server_url.is_empty() || is_grpc(&cfg.server_url) { (derived, "derived") } else { (cfg.server_url.clone(), "config") };
    let (grpc_port, grpc_tls) = running_grpc();
    let (grpc_report_url, grpc_report_url_source) = if is_grpc(&cfg.server_url) {
        (cfg.server_url.clone(), "config")
    } else {
        (grpc_url_from(&http_report_url, grpc_port).unwrap_or_default(), "derived")
    };
    Addrs {
        panel_url,
        panel_url_source,
        report_url,
        report_url_source,
        http_report_url,
        http_report_url_source,
        grpc_report_url,
        grpc_report_url_source,
        grpc_tls,
    }
}

/// Report address for an install `mode` (`http`, `grpc`; anything else: the configured default).
pub fn report_for_mode<'a>(addrs: &'a Addrs, mode: &str) -> (&'a str, &'static str) {
    match mode {
        "http" => (&addrs.http_report_url, addrs.http_report_url_source),
        "grpc" => (&addrs.grpc_report_url, addrs.grpc_report_url_source),
        _ => (&addrs.report_url, addrs.report_url_source),
    }
}

/// Why one-click install cannot produce a working gRPC client, if it cannot.
pub fn grpc_blocked(addrs: &Addrs, url: &str) -> Option<String> {
    let tail = "Client 需要逐台放置证书文件，一键安装不支持。请使用 HTTP 上报（需要加密时用反向代理提供 HTTPS），或使用明文 gRPC";
    if addrs.grpc_tls > 0 {
        let what = if addrs.grpc_tls == 2 { "mTLS" } else { "TLS" };
        return Some(format!("服务端 gRPC 启用了 {what}（grpc_tls = {}）：{tail}（grpc_tls = 0）", addrs.grpc_tls));
    }
    if url.to_ascii_lowercase().starts_with("grpcs://") {
        return Some(format!("上报地址 {url} 使用 gRPC TLS：{tail}（grpc://）"));
    }
    if url.is_empty() {
        return Some("无法从当前地址推导 gRPC 上报地址，请在「对外地址」中设置安装入口地址".into());
    }
    None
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
    let mode = params.get("mode").map_or("", String::as_str);
    let server_url = report_for_mode(&addrs, mode).0.to_string();
    if mode == "grpc" {
        if let Some(why) = grpc_blocked(&addrs, &server_url) {
            // piped into bash: print the reason instead of an opaque curl/wget HTTP error
            let script = format!("#!/usr/bin/env bash\necho {} >&2\nexit 1\n", shell_quote(&format!("[错误] {why}")));
            return ([(header::CONTENT_TYPE, "text/x-sh; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], script).into_response();
        }
    }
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

static INSTANCE: once_cell::sync::Lazy<String> = once_cell::sync::Lazy::new(|| super::password::random_token(12));

/// `GET /i/ping` — identifies this running server, so the admin can check that a public URL
/// really reaches it (and not a different site or a stale proxy target).
pub async fn ping() -> Response {
    ([(header::CACHE_CONTROL, "no-store")], format!("serverstatus {}", *INSTANCE)).into_response()
}

/// HTTP port this server is listening on right now (falls back to the saved value).
pub fn running_http_port() -> Option<u16> {
    let cfg = G_CONFIG.get()?;
    let a = super::runtime::boot().map_or(cfg.http_addr.as_str(), |b| b.http_addr.as_str());
    a.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// Normalise what the admin typed as the install entry address. A bare `host[:port]` gets
/// `http://` and, without a port, the port the server listens on — what a host without a
/// reverse proxy needs. Explicit `http(s)://` input is kept (a proxy may serve 80/443).
pub fn normalize_panel_url(input: &str) -> String {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() || s.contains("://") {
        return s.to_string();
    }
    let has_port = if let Some(end) = s.find(']') {
        s[end + 1..].starts_with(':')
    } else {
        s.matches(':').count() == 1
    };
    match running_http_port() {
        Some(p) if !has_port => format!("http://{s}:{p}"),
        _ => format!("http://{s}"),
    }
}

/// An http:// install entry whose port is not the one the server listens on only works through
/// a reverse proxy or port forward; that is the usual reason for "the install URL can't be
/// opened" after setting a domain without a port.
pub fn panel_warnings(panel_url: &str) -> Vec<String> {
    let Ok(u) = url::Url::parse(panel_url) else { return vec![] };
    if u.scheme() != "http" {
        return vec![];
    }
    let (Some(port), Some(listen), Some(host)) = (u.port_or_known_default(), running_http_port(), u.host_str()) else {
        return vec![];
    };
    if port == listen {
        return vec![];
    }
    vec![format!(
        "安装入口地址 {panel_url} 访问的是 {port} 端口，而服务端 HTTP 监听端口是 {listen}：若没有反向代理或端口转发（{port} → {listen}），目标机器打不开安装命令。没有代理时请在「对外地址」改为 http://{host}:{listen}"
    )]
}

/// Check from this server that `url` resolves and reaches *this* server.
pub async fn probe(name: &str, url: &str) -> serde_json::Value {
    use std::time::Duration;
    let res = |ok: bool, detail: String| json!({ "name": name, "url": url, "ok": ok, "detail": detail });
    let Ok(u) = url::Url::parse(url) else { return res(false, "地址格式不正确".into()) };
    let Some(host) = u.host_str().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_string()) else {
        return res(false, "地址缺少域名".into());
    };
    let port = u.port_or_known_default().unwrap_or(9394);
    let ips = match tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host.as_str(), port))).await {
        Ok(Ok(it)) => {
            let mut v: Vec<String> = it.map(|a| a.ip().to_string()).collect();
            v.dedup();
            v
        }
        Ok(Err(e)) => return res(false, format!("域名 {host} 无法解析（{e}）：检查 DNS 解析记录是否已生效")),
        Err(_) => return res(false, format!("域名 {host} 解析超时")),
    };
    let ips_s = ips.join(", ");
    let listen = running_http_port();
    let port_hint = match (u.scheme(), listen) {
        ("http", Some(l)) if l != port => format!("；服务端 HTTP 监听 {l}，没有反向代理或端口转发时请把端口写成 {l}"),
        ("https", Some(l)) => format!("；https 需要反向代理提供证书并转发到本机 {l}"),
        _ => String::new(),
    };
    match u.scheme() {
        "http" | "https" => {
            let Ok(ping) = u.join("/i/ping") else { return res(false, "地址格式不正确".into()) };
            let client = match reqwest::Client::builder()
                .timeout(Duration::from_secs(6))
                .redirect(reqwest::redirect::Policy::limited(3))
                .build()
            {
                Ok(c) => c,
                Err(e) => return res(false, format!("无法创建 HTTP 客户端：{e}")),
            };
            match client.get(ping).send().await {
                Ok(r) => {
                    let status = r.status();
                    let body = r.text().await.unwrap_or_default();
                    let body = body.trim();
                    if body == format!("serverstatus {}", *INSTANCE) {
                        res(true, format!("可访问，已确认是本服务端（{host} → {ips_s}，端口 {port}）"))
                    } else if body.starts_with("serverstatus ") {
                        res(false, format!("{host} → {ips_s} 端口 {port} 上是另一个 PM监控 服务端，不是本机：检查解析记录或反向代理的转发目标"))
                    } else {
                        res(false, format!("{host} → {ips_s} 端口 {port} 有服务应答（HTTP {}），但不是本服务端：检查反向代理是否转发到本机 HTTP 端口{port_hint}", status.as_u16()))
                    }
                }
                Err(e) => {
                    let e = e.without_url();
                    // the innermost cause is the useful part ("Connection refused", certificate errors)
                    let mut chain = e.to_string();
                    let mut src = std::error::Error::source(&e);
                    while let Some(s) = src {
                        chain = s.to_string();
                        src = s.source();
                    }
                    let why = if e.is_timeout() {
                        format!("连接 {port} 端口超时：检查防火墙 / 云安全组是否放行")
                    } else if e.is_connect() && chain.to_lowercase().contains("certificate") {
                        format!("HTTPS 证书校验失败（{chain}）")
                    } else if e.is_connect() {
                        format!("无法连接 {port} 端口（{chain}）")
                    } else {
                        chain
                    };
                    res(false, format!("{host} 已解析到 {ips_s}，但{why}{port_hint}"))
                }
            }
        }
        _ => {
            // gRPC: a TCP connect is as far as a plain probe can go
            let addr = format!("{}:{port}", if host.contains(':') { format!("[{host}]") } else { host.clone() });
            match tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(addr)).await {
                Ok(Ok(_)) if u.scheme() == "grpc" => match grpc_handshake(url).await {
                    Ok(()) => res(true, format!("gRPC 服务应答正常（{host} → {ips_s}，端口 {port}）")),
                    Err(why) => res(false, format!("{host} → {ips_s} 端口 {port} 可连接，但{why}")),
                },
                Ok(Ok(_)) => res(true, format!("端口可连接（{host} → {ips_s}，端口 {port}）")),
                Ok(Err(e)) => res(false, format!("{host} 已解析到 {ips_s}，但无法连接 {port} 端口（{e}）")),
                Err(_) => res(false, format!("{host} 已解析到 {ips_s}，但连接 {port} 端口超时：检查防火墙 / 云安全组")),
            }
        }
    }
}

/// Send a `Report` with credentials that cannot be valid: a ServerStatus gRPC service answers
/// `Unauthenticated` before touching the payload, anything else is not one.
async fn grpc_handshake(url: &str) -> Result<(), String> {
    use stat_common::server_status::{server_status_client::ServerStatusClient, StatRequest};
    use std::time::Duration;
    let endpoint = tonic::transport::Endpoint::from_shared(url.replacen("grpc://", "http://", 1))
        .map_err(|e| format!("地址格式不正确（{e}）"))?
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(4));
    let channel = endpoint.connect().await.map_err(|_| "gRPC 握手失败：该端口上不是 gRPC 服务（检查是否填成了 HTTP 端口）".to_string())?;
    let mut req = tonic::Request::new(StatRequest::default());
    req.metadata_mut().insert("authorization", tonic::metadata::MetadataValue::from_static("probe@_@-"));
    match ServerStatusClient::new(channel).report(req).await {
        Err(st) if st.code() == tonic::Code::Unauthenticated => Ok(()),
        Err(st) if st.code() == tonic::Code::Unimplemented => Err("该端口上的 gRPC 服务不是 PM监控 服务端".into()),
        // an HTTP/1 server (e.g. the HTTP port) answers h2 with garbage: Internal / Unknown
        Err(st) => Err(format!("该端口上不是 gRPC 服务，检查是否填成了 HTTP 端口（{:?}）", st.code())),
        Ok(_) => Err("gRPC 服务接受了无效口令，不是本服务端".into()),
    }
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
/// `mode` is `http` or `grpc` (the client's report protocol).
pub fn build_commands(target: &str, addrs: &Addrs, mode: &str) -> Result<serde_json::Value, String> {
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
    let mode = if mode == "grpc" { "grpc" } else { "http" };
    let (report_url, report_source) = report_for_mode(addrs, mode);
    if mode == "grpc" {
        if let Some(why) = grpc_blocked(addrs, report_url) {
            return Ok(json!({ "mode": mode, "report_url": report_url, "report_url_source": report_source, "blocked": why, "warnings": [] }));
        }
    }
    // old commands carry no mode and keep using the configured address; only add the
    // parameter when the configured address has the other protocol
    let mode_q = match (mode, is_grpc(&addrs.report_url)) {
        ("grpc", false) => "&mode=grpc",
        ("http", true) => "&mode=http",
        _ => "",
    };
    let url = format!("{base}?{query}{mode_q}");
    let curl = format!("curl -fsSL \"{url}\" | bash");
    let wget = format!("wget -qO- \"{url}\" | bash");

    let mut warnings = vec![];
    let lower = report_url.to_lowercase();
    for (name, u) in [("上报地址", &lower), ("安装入口地址", &addrs.panel_url.to_lowercase())] {
        if u.contains("://localhost") || u.contains("://127.") || u.contains("://[::1]") {
            warnings.push(format!("{name}指向本机回环地址，其他服务器无法访问，请在「对外地址」中设置域名或公网 IP"));
        }
    }
    // a derived URL carries the port the admin reached us on, which already goes through any
    // port mapping or proxy; only an explicitly configured address can miss the listener
    if addrs.panel_url_source == "config" {
        warnings.extend(panel_warnings(&addrs.panel_url));
    }
    if report_source == "config" {
        warnings.extend(listen_warnings(report_url));
    }
    if mode == "http" && report_source == "derived" && addrs.panel_url_source != "config" {
        warnings.push("上报地址未显式配置，当前按你访问后台所用的地址推导；建议在「对外地址」中设置".into());
    }
    if packages().iter().all(|p| !p.present) {
        warnings.push(format!("服务器上没有 Client 安装包（{}），安装会在下载步骤失败", dist_dir().display()));
    }
    Ok(json!({
        "mode": mode,
        "report_url": report_url,
        "report_url_source": report_source,
        "install_url": url,
        "curl": curl,
        "wget": wget,
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod grpc_addr_tests {
    use super::*;
    #[test]
    fn grpc_url_derivation() {
        assert_eq!(grpc_url_from("http://a.example.com:8080/report", 9394).as_deref(), Some("grpc://a.example.com:9394"));
        assert_eq!(grpc_url_from("https://a.example.com/report", 9500).as_deref(), Some("grpc://a.example.com:9500"));
        assert_eq!(grpc_url_from("http://[2001:db8::1]:8080/report", 9394).as_deref(), Some("grpc://[2001:db8::1]:9394"));
        assert_eq!(grpc_url_from("not a url", 9394), None);
        assert!(is_grpc(" GRPC://h:1") && is_grpc("grpcs://h:1") && !is_grpc("http://h/report"));
        assert_eq!(listen_port("[::]:9394"), Some(9394));
    }
}
