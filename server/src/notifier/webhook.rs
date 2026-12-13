#![deny(warnings)]
// Modified in this fork: a script that does not compile disables only its receiver (and is
// rejected when the config is saved); non-2xx answers are reported; test sends run each
// receiver's script for a sample "NodeUp" event so the provider gets its real JSON format.
use anyhow::{anyhow, Result};
use chrono::Local;
use rhai::serde::{from_dynamic, to_dynamic};
use rhai::{Array, Dynamic, Engine, ImmutableString, Scope, AST};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::time::Duration;

use crate::notifier::{get_tag, http_summary, sample_host, spawn_delivery, Event, HostStat, SendFut};

const KIND: &str = "webhook";

#[derive(Debug, Default, Deserialize, Serialize, Clone)]
pub struct Receiver {
    pub enabled: bool,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub timeout: u32,
    pub script: String,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone)]
pub struct Config {
    pub enabled: bool,
    pub receiver: Vec<Receiver>,
}

pub struct Webhook {
    config: &'static Config,
    http_client: reqwest::Client,
    engine: Engine,
    ast_list: Vec<Option<AST>>,
}

#[allow(clippy::needless_pass_by_value)]
fn join(arr: Array, sep: ImmutableString) -> ImmutableString {
    arr.iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join(sep.as_str())
        .into()
}

fn now_str() -> ImmutableString {
    Local::now().format("%Y-%m-%d %H:%M:%S %Z").to_string().into()
}

#[allow(clippy::needless_pass_by_value)]
fn to_json(o: Dynamic) -> ImmutableString {
    serde_json::to_string(&o).map(std::convert::Into::into).unwrap_or_default()
}

pub fn new_engine() -> Engine {
    let mut engine = Engine::new();
    engine.register_fn("to_json", to_json);
    engine.register_fn("join", join);
    engine.register_fn("now_str", now_str);
    engine
}

/// Compile check used when the config is loaded.
pub fn check_script(script: &str) -> Result<(), String> {
    new_engine().compile(script).map(|_| ()).map_err(|e| e.to_string())
}

impl Webhook {
    pub fn new(cfg: &'static Config) -> Self {
        let engine = new_engine();
        let ast_list = cfg
            .receiver
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if !r.enabled {
                    return None;
                }
                engine
                    .compile(&r.script)
                    .map_err(|e| error!("webhook.receiver[{i}] ({}): script error, receiver disabled: {e}", r.url))
                    .ok()
            })
            .collect();
        Self {
            config: cfg,
            http_client: reqwest::Client::new(),
            engine,
            ast_list,
        }
    }

    /// Run a receiver's script; `Some(body)` when it asks for a request.
    fn render(&self, idx: usize, e: &Event, stat: &HostStat) -> Result<Option<String>> {
        let r = &self.config.receiver[idx];
        let Some(ast) = self.ast_list.get(idx).and_then(Option::as_ref) else {
            return Ok(None);
        };
        let mut scope = Scope::new();
        scope.push("event", get_tag(e));
        scope.push("host", to_dynamic(stat)?);
        scope.push("config", to_dynamic(r)?);
        scope.push("ip_info", to_dynamic(stat.ip_info.as_ref())?);
        scope.push("sys_info", to_dynamic(stat.sys_info.as_ref())?);
        let res: Dynamic = self
            .engine
            .eval_ast_with_scope(&mut scope, ast)
            .map_err(|e| anyhow!("脚本运行出错：{e}"))?;
        // [notify, json_body/content]
        let v = from_dynamic::<Array>(&res).map_err(|_| anyhow!("脚本应返回 [是否发送, 请求体]"))?;
        if v.len() >= 2 && from_dynamic::<bool>(&v[0]).unwrap_or_default() {
            Ok(Some(serde_json::to_string(&v[1]).unwrap_or_default()))
        } else {
            Ok(None)
        }
    }

    fn post(&self, r: &'static Receiver, content: String) -> SendFut {
        let http_client = self.http_client.clone();
        Box::pin(async move {
            let mut req = http_client
                .post(&r.url)
                .timeout(Duration::from_secs(r.timeout.max(1).into()))
                .body(reqwest::Body::from(content.into_bytes()));
            for (k, v) in &r.headers {
                req = req.header(k, v);
            }
            if let (Some(user), Some(pass)) = (r.username.as_ref(), r.password.as_ref()) {
                if !user.is_empty() && !pass.is_empty() {
                    req = req.basic_auth(user, Some(pass));
                }
            }
            let resp = req.send().await.map_err(|e| anyhow!("无法连接：{}", e.without_url()))?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if status.is_success() {
                Ok(http_summary(status, &body))
            } else {
                Err(anyhow!("接收方拒绝：{}", http_summary(status, &body)))
            }
        })
    }
}

impl crate::notifier::Notifier for Webhook {
    fn kind(&self) -> &'static str {
        KIND
    }

    /// Raw body to every enabled receiver (used by `--notify-test` style callers only).
    fn deliver(&self, content: String) -> SendFut {
        let futs: Vec<_> = self
            .config
            .receiver
            .iter()
            .filter(|r| r.enabled)
            .map(|r| (r.url.clone(), self.post(r, content.clone())))
            .collect();
        Box::pin(collect(futs))
    }

    fn test(&self) -> SendFut {
        let host = sample_host();
        let mut futs = Vec::new();
        let mut early = Vec::new();
        for (idx, r) in self.config.receiver.iter().enumerate() {
            if !r.enabled {
                continue;
            }
            if self.ast_list.get(idx).and_then(Option::as_ref).is_none() {
                early.push(format!("✘ {}：脚本无法编译，接收器已停用", r.url));
                continue;
            }
            match self.render(idx, &Event::NodeUp, &host) {
                Ok(Some(body)) => futs.push((r.url.clone(), self.post(r, body))),
                Ok(None) => early.push(format!("✘ {}：脚本对上线事件返回“不发送”，未发出请求", r.url)),
                Err(e) => early.push(format!("✘ {}：{e}", r.url)),
            }
        }
        if futs.is_empty() && early.is_empty() {
            return Box::pin(async { Err(anyhow!("没有启用的 Webhook 接收器")) });
        }
        Box::pin(async move {
            let r = collect(futs).await;
            let mut lines = early.clone();
            let ok = match r {
                Ok(s) => {
                    lines.push(s);
                    early.is_empty()
                }
                Err(e) => {
                    lines.push(e.to_string());
                    false
                }
            };
            let text = lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
            if ok {
                Ok(text)
            } else {
                Err(anyhow!(text))
            }
        })
    }

    fn notify(&self, e: &Event, stat: &HostStat) -> Result<()> {
        for (idx, r) in self.config.receiver.iter().enumerate() {
            if !r.enabled {
                continue;
            }
            let res = self.render(idx, e, stat);
            if matches!(e, Event::Custom) {
                let firing = matches!(res, Ok(Some(_)));
                if !super::alert_gate(&format!("{KIND}#{idx}"), &stat.name, firing) {
                    if let Err(err) = res {
                        error!("webhook.receiver[{idx}] ({}): {err:#}", r.url);
                    }
                    continue;
                }
            }
            match res {
                Ok(Some(body)) => spawn_delivery(KIND, "event", self.post(r, body)),
                Ok(None) => {}
                Err(err) => error!("webhook.receiver[{idx}] ({}): {err:#}", r.url),
            }
        }
        Ok(())
    }
}

/// Await every receiver; Ok only when all succeeded. One line per receiver.
async fn collect(futs: Vec<(String, SendFut)>) -> Result<String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for (url, f) in futs {
        match f.await {
            Ok(s) => lines.push(format!("✔ {url}：{s}")),
            Err(e) => {
                ok = false;
                lines.push(format!("✘ {url}：{e:#}"));
            }
        }
    }
    let text = lines.join("\n");
    if ok {
        Ok(text)
    } else {
        Err(anyhow!(text))
    }
}
