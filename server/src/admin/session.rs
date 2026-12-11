//! Server-side admin sessions (HttpOnly cookie), CSRF tokens and login throttling.
use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use once_cell::sync::Lazy;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::password;
use crate::G_CONFIG;

pub const COOKIE: &str = "ssr_admin";
const IDLE_SECS: u64 = 12 * 3600;
const ABSOLUTE_SECS: u64 = 7 * 24 * 3600;
const MAX_FAILS: u32 = 5;
const FAIL_WINDOW_SECS: u64 = 600;
const LOCK_SECS: u64 = 300;

#[derive(Clone, Debug)]
pub struct Session {
    pub user: String,
    pub csrf: String,
    pub created: u64,
    pub last_seen: u64,
    pub pwd_fp: String,
    pub secret_fp: String,
}

static SESSIONS: Lazy<Mutex<HashMap<String, Session>>> = Lazy::new(Default::default);
static FAILS: Lazy<Mutex<HashMap<String, (u32, u64, u64)>>> = Lazy::new(Default::default);

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn current_fps() -> (String, String) {
    let cfg = G_CONFIG.get().unwrap();
    (
        password::fingerprint(cfg.admin_pass.as_deref().unwrap_or_default()),
        password::fingerprint(cfg.jwt_secret.as_deref().unwrap_or_default()),
    )
}

pub fn create(user: &str) -> (String, Session) {
    let sid = password::random_token(32);
    let (pwd_fp, secret_fp) = current_fps();
    let t = now();
    let s = Session {
        user: user.to_string(),
        csrf: password::random_token(16),
        created: t,
        last_seen: t,
        pwd_fp,
        secret_fp,
    };
    let mut map = SESSIONS.lock().unwrap();
    map.retain(|_, v| t.saturating_sub(v.last_seen) < IDLE_SECS && t.saturating_sub(v.created) < ABSOLUTE_SECS);
    map.insert(sid.clone(), s.clone());
    (sid, s)
}

pub fn lookup(sid: &str) -> Option<Session> {
    let (pwd_fp, secret_fp) = current_fps();
    let t = now();
    let mut map = SESSIONS.lock().unwrap();
    let valid = map.get(sid).is_some_and(|s| {
        t.saturating_sub(s.last_seen) < IDLE_SECS
            && t.saturating_sub(s.created) < ABSOLUTE_SECS
            && s.pwd_fp == pwd_fp
            && s.secret_fp == secret_fp
    });
    if !valid {
        map.remove(sid);
        return None;
    }
    let s = map.get_mut(sid)?;
    s.last_seen = t;
    Some(s.clone())
}

pub fn remove(sid: &str) {
    SESSIONS.lock().unwrap().remove(sid);
}

pub fn clear_all() {
    SESSIONS.lock().unwrap().clear();
}

pub fn count() -> usize {
    SESSIONS.lock().unwrap().len()
}

/// Returns Some(seconds) if this client must wait before trying again.
pub fn locked_out(key: &str) -> Option<u64> {
    let t = now();
    let map = FAILS.lock().unwrap();
    map.get(key).and_then(|(n, _, until)| (*n >= MAX_FAILS && *until > t).then(|| until - t))
}

pub fn record_failure(key: &str) {
    let t = now();
    let mut map = FAILS.lock().unwrap();
    let e = map.entry(key.to_string()).or_insert((0, t, 0));
    if t.saturating_sub(e.1) > FAIL_WINDOW_SECS {
        *e = (0, t, 0);
    }
    e.0 += 1;
    if e.0 >= MAX_FAILS {
        e.2 = t + LOCK_SECS;
    }
}

pub fn record_success(key: &str) {
    FAILS.lock().unwrap().remove(key);
}

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().find_map(|v| {
        v.to_str().ok()?.split(';').find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
    })
}

pub fn is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

pub fn set_cookie(sid: &str, secure: bool) -> String {
    format!(
        "{COOKIE}={sid}; Path=/; HttpOnly; SameSite=Strict; Max-Age={ABSOLUTE_SECS}{}",
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
}

/// Same-origin check for state-changing requests: if the browser sent Origin, its host must
/// match the Host / X-Forwarded-Host the request was addressed to.
fn origin_ok(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    url::Url::parse(origin).ok().is_some_and(|u| {
        let o = match u.port() {
            Some(p) => format!("{}:{p}", u.host_str().unwrap_or_default()),
            None => u.host_str().unwrap_or_default().to_string(),
        };
        o.eq_ignore_ascii_case(host)
    })
}

pub fn unauthorized(msg: &str) -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized", "message": msg }))).into_response()
}

/// Extractor for admin API handlers: a valid session cookie, plus a matching
/// `X-CSRF-Token` header and same-origin check for every non-GET request.
pub struct AdminSession {
    pub sid: String,
    pub session: Session,
}

impl<S: Send + Sync> FromRequestParts<S> for AdminSession {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let sid = cookie_value(&parts.headers, COOKIE).ok_or_else(|| unauthorized("未登录"))?;
        let session = lookup(&sid).ok_or_else(|| unauthorized("会话已失效，请重新登录"))?;
        if parts.method != Method::GET && parts.method != Method::HEAD {
            let token = parts.headers.get("x-csrf-token").and_then(|v| v.to_str().ok()).unwrap_or_default();
            if !password::constant_time_eq(token.as_bytes(), session.csrf.as_bytes()) || !origin_ok(&parts.headers) {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": "csrf", "message": "请求来源校验失败，请刷新页面后重试" })),
                )
                    .into_response());
            }
        }
        Ok(Self { sid, session })
    }
}
