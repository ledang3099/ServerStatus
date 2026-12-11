// Modified in this fork: install script handler moved to admin::install; secrets masked in
// /api/admin/config.json.
use crate::assets::Asset;
use axum::extract::Path;
use axum::{
    body::Bytes,
    http::{header, header::HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use minijinja::context;
use prettytable::Table;
use prost::Message;
use serde_json::{json, Value};
use std::fmt::Write as _;

use stat_common::{server_status::StatRequest, utils::bytes2human};

use crate::auth;
use crate::jinja;
use crate::jwt;
use crate::G_CONFIG;
use crate::G_STATS_MGR;

const KIND: &str = "http";

pub async fn get_stats_json() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/json")],
        G_STATS_MGR.get().unwrap().get_stats_json(),
    )
}

#[allow(unused)]
pub fn get_site_config_json() -> impl IntoResponse {
    // TODO
    ([(header::CONTENT_TYPE, "application/json")], "{}")
}

pub async fn admin_api(_claims: jwt::Claims, Path(path): Path<String>) -> Json<Value> {
    match path.as_str() {
        "stats.json" => {
            let resp = G_STATS_MGR.get().unwrap().get_all_info().unwrap();
            return Json(resp);
        }
        "config.json" => {
            let mut resp = G_CONFIG.get().unwrap().to_json_value().unwrap();
            crate::admin::store::mask_secrets(&mut resp);
            return Json(resp);
        }
        _ => {
            //
        }
    }

    Json(json!({ "code": 0, "message": "ok" }))
}

#[allow(clippy::unnecessary_wraps)]
pub fn init_jinja_tpl() -> Result<(), anyhow::Error> {
    let detail_data = Asset::get("/jinja/detail.jinja.html").expect("detail.jinja.html not found");
    let detail_html: String = String::from_utf8(detail_data.data.into()).unwrap();
    jinja::add_template(KIND, "detail", detail_html);

    let map_data = Asset::get("/jinja/map.jinja.html").expect("map.jinja.html not found");
    let map_html: String = String::from_utf8(map_data.data.into()).unwrap();
    jinja::add_template(KIND, "map", map_html);

    let client_init_sh = Asset::get("/jinja/client-init.jinja.sh").expect("client-init.jinja.sh not found");
    let client_init_sh_s: String = String::from_utf8(client_init_sh.data.into()).unwrap();
    jinja::add_template(KIND, "client-init", client_init_sh_s);
    Ok(())
}

fn render_jinja_ht_tpl(tag: &'static str) -> Response {
    let o = G_STATS_MGR.get().unwrap().get_all_info().unwrap();

    jinja::render_template(KIND, tag, context!(resp => &o), false)
        .map(|contents| {
            //
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], contents).into_response()
        })
        .unwrap_or(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                StatusCode::INTERNAL_SERVER_ERROR.to_string(),
            )
                .into_response(),
        )
}

pub async fn get_map(
    // _claims: jwt::Claims
    _auth: auth::AdminAuth,
) -> Response {
    render_jinja_ht_tpl("map")
}

#[allow(clippy::too_many_lines)]
pub async fn get_detail(
    // _claims: jwt::Claims
    _auth: auth::AdminAuth,
) -> Response {
    let resp = G_STATS_MGR.get().unwrap().get_stats();
    let o = resp.lock().unwrap();

    let mut table = Table::new();
    table.set_titles(row![
        "#",
        "Id",
        "节点名",
        "位置",
        "在线时间",
        "IP",
        "系统信息",
        "IP信息",
        "磁盘信息"
    ]);
    for (idx, host) in o.servers.iter().enumerate() {
        let sys_info = host
            .sys_info
            .as_ref()
            .map(|o| {
                let mut s = String::new();
                let _ = writeln!(s, "version:        {}", o.version);
                let _ = writeln!(s, "host_name:      {}", o.host_name);
                let _ = writeln!(s, "os_name:        {}", o.os_name);
                let _ = writeln!(s, "os_arch:        {}", o.os_arch);
                let _ = writeln!(s, "os_family:      {}", o.os_family);
                let _ = writeln!(s, "os_release:     {}", o.os_release);
                let _ = writeln!(s, "kernel_version: {}", o.kernel_version);
                let _ = writeln!(s, "cpu_num:        {}", o.cpu_num);
                let _ = writeln!(s, "cpu_brand:      {}", o.cpu_brand);
                let _ = write!(s, "cpu_vender_id:  {}", o.cpu_vender_id);
                s
            })
            .unwrap_or_default();

        let mut di: String = String::new();
        if !host.disks.is_empty() {
            let mut t = Table::new();
            t.set_titles(row!["name", "mp", "fs", "total", "used", "free"]);
            for disk in &host.disks {
                t.add_row(row![
                    disk.name,
                    disk.mount_point,
                    disk.file_system,
                    bytes2human(disk.total, 2, host.si),
                    bytes2human(disk.used, 2, host.si),
                    bytes2human(disk.free, 2, host.si),
                ]);
            }
            di = t.to_string();
        }

        if let Some(ip_info) = &host.ip_info {
            let addrs = [
                ip_info.continent.as_str(),
                ip_info.country.as_str(),
                ip_info.region_name.as_str(),
                ip_info.city.as_str(),
            ]
            .iter()
            .map(|s| s.trim())
            .filter(|&s| !s.is_empty())
            .collect::<Vec<&str>>()
            .join("/");

            let isp = [
                ip_info.isp.as_str(),
                ip_info.org.as_str(),
                ip_info.r#as.as_str(),
                ip_info.asname.as_str(),
            ]
            .iter()
            .map(|s| s.trim())
            .filter(|&s| !s.is_empty())
            .collect::<Vec<&str>>()
            .join("\n");

            table.add_row(row![
                idx.to_string(),
                host.name,
                host.alias,
                host.location,
                host.uptime_str,
                ip_info.query,
                sys_info,
                format!("{addrs}\n{isp}"),
                di
            ]);
        } else {
            table.add_row(row![
                idx.to_string(),
                host.name,
                host.alias,
                host.location,
                host.uptime_str,
                "xx.xx.xx.xx".to_string(),
                sys_info,
                String::new(),
                di
            ]);
        }
    }
    // table.printstd();

    jinja::render_template(KIND, "detail", context!(pretty_content => table.to_string()), true)
        .map(|contents| {
            //
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], contents).into_response()
        })
        .unwrap_or(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                StatusCode::INTERNAL_SERVER_ERROR.to_string(),
            )
                .into_response(),
        )
}

// report
pub async fn report(_auth: auth::HostAuth, req_header: HeaderMap, body: Bytes) -> impl IntoResponse {
    let mut json_data: Option<serde_json::Value> = None;

    let content_type_header = req_header.get(header::CONTENT_TYPE);
    let content_type = content_type_header.and_then(|value| value.to_str().ok());
    if let Some(content_type) = content_type {
        if content_type.starts_with("application/octet-stream") {
            if let Ok(stat) = StatRequest::decode(body) {
                match serde_json::to_value(stat) {
                    Ok(v) => {
                        json_data = Some(v);
                    }
                    Err(err) => {
                        error!("Invalid pb data! {err:?}");
                    }
                }
            }
        } else if content_type.starts_with("application/json") {
            match serde_json::from_slice(&body) {
                Ok(v) => {
                    json_data = Some(v);
                }
                Err(err) => {
                    error!("Invalid json data! {err:?}");
                }
            }
        } else {
            return StatusCode::UNSUPPORTED_MEDIA_TYPE;
        }
    }

    if json_data.is_none() {
        error!("{}", "Invalid json data!");
        return StatusCode::BAD_REQUEST;
    }

    if let Some(mgr) = G_STATS_MGR.get() {
        if mgr.report(json_data.unwrap()).is_err() {
            return StatusCode::BAD_REQUEST;
        }
    }

    StatusCode::OK
}
