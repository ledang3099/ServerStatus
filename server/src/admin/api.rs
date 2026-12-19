//! `/admin/api/*` handlers.
use axum::{
    extract::{ConnectInfo, Query},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json as JsonBody,
};
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::net::SocketAddr;
use toml_edit::{DocumentMut, Item, Table};

use super::session::{self, AdminSession};
use super::store::{self, CommitError};
use super::{install, nodes, password, runtime};
use crate::config::{self, NodeProfile};
use crate::G_CONFIG;

type ApiResult = Result<Response, Response>;

fn err(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, JsonBody(json!({ "error": code, "message": message.into() }))).into_response()
}

fn commit_err(e: CommitError) -> Response {
    let status = match &e {
        CommitError::Conflict { .. } => StatusCode::CONFLICT,
        CommitError::Invalid { .. } | CommitError::Unparsable { .. } | CommitError::BadRequest { .. } => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        CommitError::Io { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let message = e.to_string();
    let mut body = serde_json::to_value(&e).unwrap_or_default();
    if let Some(o) = body.as_object_mut() {
        o.insert("error".into(), json!("commit"));
        o.insert("message".into(), json!(message));
    }
    (status, JsonBody(body)).into_response()
}

fn ok(v: Json) -> ApiResult {
    Ok(JsonBody(v).into_response())
}

fn client_key(headers: &HeaderMap, peer: SocketAddr) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map_or_else(|| peer.ip().to_string(), |s| s.trim().to_string())
}

// ---------------------------------------------------------------- account

#[derive(Deserialize)]
pub struct LoginReq {
    username: String,
    password: String,
}

pub async fn login(
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    JsonBody(req): JsonBody<LoginReq>,
) -> ApiResult {
    let key = client_key(&headers, peer);
    if let Some(wait) = session::locked_out(&key) {
        return Err(err(
            StatusCode::TOO_MANY_REQUESTS,
            "locked",
            format!("登录失败次数过多，请 {wait} 秒后再试"),
        ));
    }
    let cfg = G_CONFIG.get().unwrap();
    // run the (deliberately slow) hash check off the async workers
    let (u, p) = (req.username.clone(), req.password.clone());
    let good = tokio::task::spawn_blocking(move || cfg.admin_auth(&u, &p)).await.unwrap_or(false);
    if !good {
        session::record_failure(&key);
        warn!("admin login failed for user `{}` from {key}", req.username);
        return Err(err(StatusCode::UNAUTHORIZED, "bad_credentials", "用户名或密码错误"));
    }
    session::record_success(&key);
    let (sid, s) = session::create(&req.username);
    info!("admin `{}` logged in from {key}", req.username);
    Ok((
        [(header::SET_COOKIE, session::set_cookie(&sid, session::is_https(&headers)))],
        JsonBody(json!({ "user": s.user, "csrf": s.csrf })),
    )
        .into_response())
}

pub async fn logout(s: AdminSession) -> ApiResult {
    session::remove(&s.sid);
    Ok(([(header::SET_COOKIE, session::clear_cookie())], JsonBody(json!({ "ok": true }))).into_response())
}

pub async fn session_info(s: AdminSession) -> ApiResult {
    let st = store::store();
    ok(json!({
        "user": s.session.user,
        "csrf": s.session.csrf,
        "version": env!("APP_VERSION"),
        "initial_password_pending": super::data_path(super::INITIAL_PASSWORD_FILE).exists(),
        "config_path": st.path.display().to_string(),
        "active_sessions": session::count(),
    }))
}

#[derive(Deserialize)]
pub struct PasswordReq {
    current: String,
    new: String,
    confirm: String,
}

pub async fn change_password(s: AdminSession, JsonBody(req): JsonBody<PasswordReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let user = s.session.user.clone();
    let cur = req.current.clone();
    let good = tokio::task::spawn_blocking(move || cfg.admin_auth(&user, &cur)).await.unwrap_or(false);
    if !good {
        return Err(err(StatusCode::FORBIDDEN, "bad_current", "当前密码不正确"));
    }
    if req.new != req.confirm {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "mismatch", "两次输入的新密码不一致"));
    }
    if req.new.chars().count() < 8 {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "weak", "新密码至少 8 位"));
    }
    if req.new == req.current {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "same", "新密码不能与当前密码相同"));
    }
    let h = password::hash(&req.new).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "hash", e.to_string()))?;
    store::store()
        .commit(None, false, |doc| store::set_path(doc, &["admin_pass".into()], &json!(h)))
        .map_err(commit_err)?;
    // the new hash changes the fingerprint every session is bound to; drop them all now
    session::clear_all();
    super::remove_initial_password_file();
    info!("admin password changed by `{}`; all sessions revoked", s.session.user);
    Ok(([(header::SET_COOKIE, session::clear_cookie())], JsonBody(json!({ "ok": true, "relogin": true }))).into_response())
}

pub async fn rotate_secret(s: AdminSession) -> ApiResult {
    let secret = password::random_token(32);
    store::store()
        .commit(None, false, |doc| store::set_path(doc, &["jwt_secret".into()], &json!(secret)))
        .map_err(commit_err)?;
    session::clear_all();
    info!("jwt_secret rotated by `{}`; all sessions and API tokens revoked", s.session.user);
    Ok(([(header::SET_COOKIE, session::clear_cookie())], JsonBody(json!({ "ok": true, "relogin": true }))).into_response())
}

// ---------------------------------------------------------------- config

fn theme_status() -> Json {
    let list: Vec<Json> = config::THEMES
        .iter()
        .map(|t| json!({ "id": t, "available": crate::assets::theme_available(t) }))
        .collect();
    json!(list)
}

pub async fn get_config(_s: AdminSession) -> ApiResult {
    let st = store::store();
    let cfg = G_CONFIG.get().unwrap();
    let (content, version, read_error) = match st.read() {
        Ok((c, v)) => (c, v, None),
        Err(e) => (String::new(), String::new(), Some(e.to_string())),
    };
    let (doc, parse_errors) = match config::parse(&content, false) {
        Ok(_) => (store::masked_json(&content).unwrap_or(Json::Null), Json::Null),
        Err(errs) => (Json::Null, json!(errs)),
    };
    ok(json!({
        "path": st.path.display().to_string(),
        "env_mode": st.env_mode,
        "version": version,
        "running_version": st.running_version(),
        "writable": st.writable().err(),
        "read_error": read_error,
        "parse_errors": parse_errors,
        "doc": doc,
        "effective": {
            "offline_threshold": cfg.offline_threshold,
            "notify_interval": cfg.notify_interval,
            "alert_duration": cfg.alert_duration,
            "alert_repeat": cfg.alert_repeat,
            "group_gc": cfg.group_gc,
            "admin_user": cfg.admin_user,
            "theme": cfg.web.theme,
            "workspace": cfg.workspace,
        },
        "restart_pending": runtime::restart_pending(),
        "running": runtime::boot(),
        "warnings": cfg.warnings,
        "themes": theme_status(),
    }))
}

#[derive(Deserialize)]
pub struct SetOp {
    path: Vec<String>,
    value: Json,
}

#[derive(Deserialize)]
pub struct ArrayOp {
    path: Vec<String>,
    items: Vec<Json>,
}

#[derive(Deserialize)]
pub struct ConfigSaveReq {
    version: String,
    #[serde(default)]
    set: Vec<SetOp>,
    #[serde(default)]
    arrays: Vec<ArrayOp>,
}

/// Fields the generic config form may not write: they have dedicated actions.
fn guarded(path: &[String]) -> bool {
    matches!(path.first().map(String::as_str), Some("admin_pass" | "jwt_secret" | "node_profiles" | "display_groups"))
}

pub async fn save_config(_s: AdminSession, JsonBody(req): JsonBody<ConfigSaveReq>) -> ApiResult {
    for op in &req.set {
        if op.path.is_empty() || guarded(&op.path) {
            return Err(err(StatusCode::BAD_REQUEST, "guarded", format!("不能通过表单修改 {}", op.path.join("."))));
        }
    }
    for op in &req.arrays {
        if op.path.is_empty() || guarded(&op.path) {
            return Err(err(StatusCode::BAD_REQUEST, "guarded", format!("不能通过表单修改 {}", op.path.join("."))));
        }
    }
    let c = store::store()
        .commit(Some(&req.version), true, |doc| {
            for op in &req.set {
                store::set_path(doc, &op.path, &op.value)?;
            }
            for op in &req.arrays {
                store::set_table_array(doc, &op.path, &op.items)?;
            }
            Ok(())
        })
        .map_err(commit_err)?;
    ok(json!({
        "ok": true,
        "changed": c.changed,
        "version": c.version,
        "backup": c.backup.map(|p| p.display().to_string()),
        "restart_pending": runtime::restart_pending(),
    }))
}

pub async fn reload_config(_s: AdminSession) -> ApiResult {
    match store::store().reload() {
        Ok(v) => {
            // a hand-edited plaintext password is migrated again
            super::bootstrap();
            ok(json!({ "ok": true, "version": v, "restart_pending": runtime::restart_pending() }))
        }
        Err(errors) => Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            JsonBody(json!({
                "error": "reload",
                "message": format!("配置无效，继续使用上次有效配置：{}", config::errors_to_string(&errors)),
                "errors": errors,
            })),
        )
            .into_response()),
    }
}

// ---------------------------------------------------------------- report address

#[derive(Deserialize)]
pub struct AddrReq {
    version: String,
    /// "auto": clear server_url (derive from requests); "explicit": write it.
    mode: String,
    #[serde(default)]
    scheme: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    port: Option<u32>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    panel_url: Option<String>,
    /// Also move the matching listen address (http_addr or grpc_addr) to `port`.
    #[serde(default)]
    sync_listen: bool,
}

/// Replace only host and port of an existing URL; keep scheme, path, query.
pub fn replace_host_port(current: &str, domain: &str, port: Option<u16>) -> Result<String, String> {
    config::validate_public_host(domain)?;
    // url::Url refuses set_host on some non-special schemes; do the authority splice by hand.
    let (scheme, rest) = current.split_once("://").ok_or("当前 server_url 不是合法 URL")?;
    let (authority, tail) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let userinfo = authority.rsplit_once('@').map(|(u, _)| format!("{u}@")).unwrap_or_default();
    let host = if domain.contains(':') && !domain.starts_with('[') {
        format!("[{domain}]")
    } else {
        domain.to_string()
    };
    let port_part = port.map(|p| format!(":{p}")).unwrap_or_default();
    let out = format!("{scheme}://{userinfo}{host}{port_part}{tail}");
    config::validate_report_url(&out)?;
    Ok(out)
}

pub(crate) fn parse_report_url(u: &str) -> Json {
    if u.is_empty() {
        return Json::Null;
    }
    let Some((scheme, rest)) = u.split_once("://") else {
        return Json::Null;
    };
    let (authority, tail) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(end) = hostport.find(']') {
        let host = &hostport[1..end];
        let port = hostport[end + 1..].strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        (host.to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().ok()),
            None => (hostport.to_string(), None),
        }
    };
    json!({ "scheme": scheme, "domain": host, "port": port, "path": tail })
}

pub async fn get_addr(_s: AdminSession, uri: Uri, headers: HeaderMap) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let st = store::store();
    let version = st.read().map(|(_, v)| v).unwrap_or_default();
    let addrs = install::resolve_addrs(&uri, &headers);
    ok(json!({
        "version": version,
        "server_url": cfg.server_url,
        "parsed": parse_report_url(&cfg.server_url),
        "panel_url": cfg.web.panel_url,
        "panel_warnings": if addrs.panel_url_source == "config" { install::panel_warnings(&addrs.panel_url) } else { vec![] },
        "http_port": install::running_http_port(),
        "resolved": addrs,
        "grpc_addr": cfg.grpc_addr,
        "http_addr": cfg.http_addr,
        "grpc_tls": cfg.grpc_tls,
        "running": runtime::boot(),
        "restart_pending": runtime::restart_pending(),
    }))
}

/// `0.0.0.0:8080` / `[::]:8080` with the port replaced.
pub fn replace_listen_port(addr: &str, port: u16) -> String {
    match addr.rsplit_once(':') {
        Some((host, _)) => format!("{host}:{port}"),
        None => format!("0.0.0.0:{port}"),
    }
}

/// Which listen address a report URL scheme talks to; `None` for https (TLS is terminated by
/// a reverse proxy in front of the plain HTTP listener).
pub fn listen_key_for(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" => Some("http_addr"),
        "grpc" | "grpcs" => Some("grpc_addr"),
        _ => None,
    }
}

pub async fn save_addr(_s: AdminSession, JsonBody(req): JsonBody<AddrReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let bad = |m: String| err(StatusCode::UNPROCESSABLE_ENTITY, "invalid", m);
    let port = match req.port {
        None => None,
        Some(p) if (1..=65535).contains(&p) => Some(p as u16),
        Some(_) => return Err(bad("端口范围为 1–65535".into())),
    };
    let new_url = match req.mode.as_str() {
        "auto" => String::new(),
        "explicit" => {
            if !cfg.server_url.is_empty() && req.scheme.is_empty() {
                // edit in place: only host and port change
                replace_host_port(&cfg.server_url, req.domain.trim(), port).map_err(bad)?
            } else {
                let scheme = if req.scheme.is_empty() { "http" } else { req.scheme.as_str() };
                if !matches!(scheme, "http" | "https" | "grpc" | "grpcs") {
                    return Err(bad(format!("不支持的协议 {scheme}")));
                }
                config::validate_public_host(req.domain.trim()).map_err(bad)?;
                let path = req.path.clone().unwrap_or_else(|| {
                    if scheme.starts_with("http") {
                        "/report".into()
                    } else {
                        String::new()
                    }
                });
                let host = if req.domain.contains(':') { format!("[{}]", req.domain.trim()) } else { req.domain.trim().to_string() };
                let u = format!(
                    "{scheme}://{host}{}{path}",
                    port.map(|p| format!(":{p}")).unwrap_or_default()
                );
                config::validate_report_url(&u).map_err(bad)?;
                u
            }
        }
        m => return Err(bad(format!("未知模式 {m}"))),
    };
    let mut listen: Option<(&str, String)> = None;
    if req.sync_listen {
        let (Some(p), "explicit") = (port, req.mode.as_str()) else {
            return Err(bad("同步监听端口需要指定域名和端口".into()));
        };
        let scheme = new_url.split_once("://").map_or("", |(s, _)| s);
        let key = listen_key_for(scheme).ok_or_else(|| {
            bad("https 上报地址应由反向代理（Nginx/Caddy 等）提供 TLS 并转发到本机 HTTP 端口，不能直接同步监听端口".into())
        })?;
        let (cur, other) = if key == "http_addr" { (&cfg.http_addr, &cfg.grpc_addr) } else { (&cfg.grpc_addr, &cfg.http_addr) };
        if other.rsplit_once(':').and_then(|(_, x)| x.parse::<u16>().ok()) == Some(p) {
            return Err(bad(format!("端口 {p} 已被另一个监听地址（{other}）使用")));
        }
        listen = Some((key, replace_listen_port(cur, p)));
    }
    let panel = req.panel_url.map(|s| install::normalize_panel_url(&s));
    let c = store::store()
        .commit(Some(&req.version), true, |doc| {
            store::set_path(doc, &["server_url".into()], &json!(new_url))?;
            if let Some(p) = &panel {
                store::set_path(doc, &["web".into(), "panel_url".into()], &json!(p))?;
            }
            if let Some((k, v)) = &listen {
                store::set_path(doc, &[(*k).to_string()], &json!(v))?;
            }
            Ok(())
        })
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "version": c.version, "server_url": new_url, "panel_url": panel, "restart_pending": runtime::restart_pending() }))
}

/// `POST /admin/api/addr/probe` — check from this server that the install entry and report
/// addresses resolve and reach this server.
/// `?mode=http|grpc` checks the report address the install page shows for that mode.
pub async fn probe_addr(_s: AdminSession, uri: Uri, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let addrs = install::resolve_addrs(&uri, &headers);
    let mode = q.get("mode").map_or("", String::as_str);
    let report_url = install::report_for_mode(&addrs, mode).0;
    let mut out = vec![install::probe("安装入口地址", &addrs.panel_url).await];
    let same_origin = url::Url::parse(report_url)
        .ok()
        .zip(url::Url::parse(&addrs.panel_url).ok())
        .is_some_and(|(a, b)| a.origin() == b.origin());
    if !same_origin {
        out.push(install::probe("Client 上报地址", report_url).await);
    }
    ok(json!({ "results": out }))
}

// ---------------------------------------------------------------- nodes

pub async fn list_nodes(_s: AdminSession) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let now = session::now();
    let live = crate::G_STATS_MGR.get().map(crate::stats::StatsMgr::live_summary).unwrap_or_default();
    let mut out: Vec<Json> = vec![];
    let mut seen_ids = std::collections::HashSet::new();

    let mk = |id: &str, kind: &str, gid: &str, seen: Option<&nodes::SeenNode>, base_name: &str, disabled: bool| {
        let p = cfg.node_profiles.get(id).cloned().unwrap_or_default();
        let last_seen = seen.map(|s| s.last_seen);
        let online = last_seen.is_some_and(|t| t + cfg.offline_threshold >= now) && !disabled;
        let status = if disabled {
            "disabled"
        } else if last_seen.is_none() {
            "pending"
        } else if online {
            "online"
        } else {
            "offline"
        };
        let l = live.get(id);
        json!({
            "id": id,
            "kind": kind,
            "gid": gid,
            "base_name": base_name,
            "display_name": p.display_name,
            "shown_name": if p.display_name.is_empty() { base_name } else { p.display_name.as_str() },
            "note": p.note,
            "group": p.group,
            "order": p.order,
            "status": status,
            "first_seen": seen.map(|s| s.first_seen),
            "last_seen": last_seen,
            "host_name": seen.map(|s| s.host_name.clone()),
            "os": seen.map(|s| s.os.clone()),
            "arch": seen.map(|s| s.arch.clone()),
            "ip": seen.map(|s| s.ip.clone()),
            "version": seen.map(|s| s.version.clone()),
            "live": l,
        })
    };

    let seen_all = nodes::snapshot();
    let seen_map: HashMap<&str, &nodes::SeenNode> = seen_all.iter().map(|s| (s.id.as_str(), s)).collect();
    for h in &cfg.hosts {
        seen_ids.insert(h.name.clone());
        let base = if h.alias.is_empty() { &h.name } else { &h.alias };
        out.push(mk(&h.name, "static", "", seen_map.get(h.name.as_str()).copied(), base, h.disabled));
    }
    for s in &seen_all {
        if seen_ids.contains(&s.id) || s.gid.is_empty() {
            continue;
        }
        let base = if s.reported_alias.is_empty() { &s.id } else { &s.reported_alias };
        let mut v = mk(&s.id, "group", &s.gid, Some(s), base, false);
        if !cfg.hosts_group_map.contains_key(&s.gid) {
            v["warning"] = json!(format!("注册组 {} 已不在配置中，该节点无法再上报", s.gid));
        }
        out.push(v);
    }

    ok(json!({
        "nodes": out,
        "groups": cfg.display_groups,
        "hosts_groups": cfg.hosts_group.iter().map(|g| json!({"gid": g.gid, "location": g.location, "type": g.r#type})).collect::<Vec<_>>(),
        "offline_threshold": cfg.offline_threshold,
        "now": now,
    }))
}

fn write_profile(doc: &mut DocumentMut, id: &str, p: &NodeProfile) -> Result<(), String> {
    let root = doc.as_table_mut();
    if p.is_empty() {
        if let Some(t) = root.get_mut("node_profiles").and_then(Item::as_table_like_mut) {
            t.remove(id);
        }
        return Ok(());
    }
    if root.get("node_profiles").is_none() {
        let mut t = Table::new();
        t.set_implicit(true);
        root.insert("node_profiles", Item::Table(t));
    }
    let base = vec!["node_profiles".to_string(), id.to_string()];
    let field = |k: &str| {
        let mut v = base.clone();
        v.push(k.to_string());
        v
    };
    let s = |v: &str| if v.is_empty() { Json::Null } else { json!(v) };
    store::set_path(doc, &field("display_name"), &s(&p.display_name))?;
    store::set_path(doc, &field("note"), &s(&p.note))?;
    store::set_path(doc, &field("group"), &s(&p.group))?;
    store::set_path(doc, &field("order"), &p.order.map_or(Json::Null, |o| json!(o)))?;
    Ok(())
}

#[derive(Deserialize)]
pub struct NodeReq {
    id: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    order: Option<i64>,
}

pub async fn save_node(_s: AdminSession, JsonBody(req): JsonBody<NodeReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    if req.id.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "id", "缺少节点 id"));
    }
    if !req.group.is_empty() && cfg.display_group(&req.group).is_none() {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "group", "展示分组不存在"));
    }
    if req.display_name.chars().count() > 64 || req.note.chars().count() > 2000 {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "length", "名称最多 64 字，备注最多 2000 字"));
    }
    let p = NodeProfile {
        display_name: req.display_name.trim().to_string(),
        note: req.note,
        group: req.group,
        order: req.order,
    };
    let c = store::store()
        .commit(None, false, |doc| write_profile(doc, &req.id, &p))
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "version": c.version }))
}

#[derive(Deserialize)]
pub struct ReorderReq {
    /// Node ids in the desired order; they receive orders 10, 20, 30, …
    ids: Vec<String>,
    /// Optional: also move these nodes into this display group ("" = ungrouped).
    #[serde(default)]
    group: Option<String>,
}

pub async fn reorder_nodes(_s: AdminSession, JsonBody(req): JsonBody<ReorderReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    if let Some(g) = &req.group {
        if !g.is_empty() && cfg.display_group(g).is_none() {
            return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "group", "展示分组不存在"));
        }
    }
    let c = store::store()
        .commit(None, false, |doc| {
            for (i, id) in req.ids.iter().enumerate() {
                let mut p = cfg.node_profiles.get(id).cloned().unwrap_or_default();
                p.order = Some(10 * (i as i64 + 1));
                if let Some(g) = &req.group {
                    p.group.clone_from(g);
                }
                write_profile(doc, id, &p)?;
            }
            Ok(())
        })
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "version": c.version }))
}

#[derive(Deserialize)]
pub struct IdReq {
    id: String,
}

pub async fn forget_node(_s: AdminSession, JsonBody(req): JsonBody<IdReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    if cfg.hosts_map.contains_key(&req.id) {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "static",
            "静态节点请在「配置 → 静态节点」中删除",
        ));
    }
    if let Some(n) = nodes::get(&req.id) {
        if n.last_seen + cfg.offline_threshold >= session::now() {
            return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "online", "节点仍在线，停止其 Client 后再移除"));
        }
    }
    store::store()
        .commit(None, false, |doc| write_profile(doc, &req.id, &NodeProfile::default()))
        .map_err(commit_err)?;
    nodes::forget(&req.id);
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
pub struct GroupReq {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    order: Option<i64>,
}

fn group_items(groups: &[config::DisplayGroup]) -> Vec<Json> {
    groups
        .iter()
        .enumerate()
        .map(|(i, g)| json!({ "_orig": i, "id": g.id, "name": g.name, "order": g.order }))
        .collect()
}

pub async fn save_group(_s: AdminSession, JsonBody(req): JsonBody<GroupReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let name = req.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "name", "分组名称为 1–64 字"));
    }
    let mut items = group_items(&cfg.display_groups);
    let id = if req.id.is_empty() {
        let id = format!("grp-{}", &password::random_token(4));
        let order = req.order.unwrap_or_else(|| cfg.display_groups.iter().map(|g| g.order).max().unwrap_or(0) + 10);
        items.push(json!({ "id": id, "name": name, "order": order }));
        id
    } else {
        let pos = cfg
            .display_groups
            .iter()
            .position(|g| g.id == req.id)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "group", "展示分组不存在"))?;
        items[pos]["name"] = json!(name);
        if let Some(o) = req.order {
            items[pos]["order"] = json!(o);
        }
        req.id.clone()
    };
    let c = store::store()
        .commit(None, false, |doc| store::set_table_array(doc, &["display_groups".into()], &items))
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "id": id, "version": c.version }))
}

pub async fn delete_group(_s: AdminSession, JsonBody(req): JsonBody<IdReq>) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let items: Vec<Json> = group_items(&cfg.display_groups)
        .into_iter()
        .filter(|g| g["id"] != json!(req.id))
        .collect();
    let c = store::store()
        .commit(None, false, |doc| {
            store::set_table_array(doc, &["display_groups".into()], &items)?;
            for (id, p) in &cfg.node_profiles {
                if p.group == req.id {
                    let mut p = p.clone();
                    p.group = String::new();
                    write_profile(doc, id, &p)?;
                }
            }
            Ok(())
        })
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "version": c.version }))
}

// ---------------------------------------------------------------- notifications

#[derive(Deserialize)]
pub struct NotifyTestReq {
    kind: String,
}

/// Send a test message through one running channel (the saved configuration) and report the
/// provider's answer, e.g. Telegram's "chat not found".
pub async fn notify_test(_s: AdminSession, JsonBody(req): JsonBody<NotifyTestReq>) -> ApiResult {
    let name = match req.kind.as_str() {
        "tgbot" => "Telegram",
        "wechat" => "企业微信",
        "email" => "邮件",
        "log" => "事件日志",
        "webhook" => "Webhook",
        _ => return Err(err(StatusCode::BAD_REQUEST, "bad_kind", "未知的通知方式")),
    };
    let fut = {
        let list = runtime::notifiers();
        let list = list.lock().unwrap();
        list.iter().find(|n| n.kind() == req.kind).map(|n| n.test())
    };
    let Some(fut) = fut else {
        return Err(err(
            StatusCode::CONFLICT,
            "not_enabled",
            format!("{name}未启用：请先勾选“启用”并保存，再发送测试消息"),
        ));
    };
    match tokio::time::timeout(std::time::Duration::from_secs(30), fut).await {
        Ok(Ok(detail)) => ok(json!({ "ok": true, "detail": detail })),
        Ok(Err(e)) => Err(err(StatusCode::BAD_GATEWAY, "send_failed", format!("{name}发送失败：{e:#}"))),
        Err(_) => Err(err(StatusCode::GATEWAY_TIMEOUT, "timeout", format!("{name}发送超时（30 秒）"))),
    }
}

// ---------------------------------------------------------------- install

#[derive(Deserialize)]
pub struct RotateKeyReq {
    gid: String,
}

/// New random communication key for a registration group. Takes effect at once: Clients still
/// using the old key are rejected (HTTP 401) until the new install command is run on them,
/// which keeps their node identity.
pub async fn rotate_group_key(_s: AdminSession, JsonBody(req): JsonBody<RotateKeyReq>) -> ApiResult {
    let key = super::new_group_key();
    let c = store::store()
        .commit(None, true, |doc| store::set_in_table_array(doc, "hosts_group", "gid", &req.gid, "password", &json!(key)))
        .map_err(commit_err)?;
    ok(json!({ "ok": true, "version": c.version }))
}

pub async fn install_info(
    _s: AdminSession,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let cfg = G_CONFIG.get().unwrap();
    let addrs = install::resolve_addrs(&uri, &headers);
    let target = q.get("target").cloned().unwrap_or_else(|| {
        cfg.hosts_group
            .first()
            .map(|g| format!("group:{}", g.gid))
            .unwrap_or_default()
    });
    // without a choice, the protocol of the configured report address
    let mode = match q.get("mode").map(String::as_str) {
        Some("grpc") => "grpc",
        Some("http") => "http",
        _ if install::is_grpc(&addrs.report_url) => "grpc",
        _ => "http",
    }
    .to_string();
    let commands = if target.is_empty() {
        Json::Null
    } else {
        install::build_commands(&target, &addrs, &mode).map_err(|m| err(StatusCode::UNPROCESSABLE_ENTITY, "target", m))?
    };
    ok(json!({
        "addrs": addrs,
        "target": target,
        "mode": mode,
        "grpc_port": install::running_grpc().0,
        "commands": commands,
        "packages": install::packages(),
        "dist_dir": install::dist_dir().display().to_string(),
        "groups": cfg.hosts_group.iter().map(|g| g.gid.clone()).collect::<Vec<_>>(),
        "hosts": cfg.hosts.iter().map(|h| h.name.clone()).collect::<Vec<_>>(),
        "workspace": cfg.workspace,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_url_normalization() {
        // no running config in unit tests: bare input only gets a scheme
        assert_eq!(install::normalize_panel_url(" https://a.example.com/ "), "https://a.example.com");
        assert_eq!(install::normalize_panel_url("http://a.example.com"), "http://a.example.com");
        assert_eq!(install::normalize_panel_url(""), "");
    }

    #[test]
    fn host_port_replacement() {
        assert_eq!(
            replace_host_port("grpc://192.0.2.10:9394", "probe.example.com", Some(9394)).unwrap(),
            "grpc://probe.example.com:9394"
        );
        assert_eq!(
            replace_host_port("https://a.example.com/custom/report?x=1", "b.example.com", Some(8443)).unwrap(),
            "https://b.example.com:8443/custom/report?x=1"
        );
        assert_eq!(
            replace_host_port("http://a:80/report", "b", None).unwrap(),
            "http://b/report"
        );
        assert!(replace_host_port("http://a/report", "0.0.0.0", None).is_err());
        assert!(replace_host_port("http://a/report", "x/y", None).is_err());
        assert_eq!(parse_report_url("grpc://[::1]:9394")["domain"], json!("::1"));
    }
}
