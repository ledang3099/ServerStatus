#![deny(warnings)]
// Modified in this fork: configurable API address (reverse proxy), the Telegram answer is checked
// and reported, errors never contain the bot token.
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::time::Duration;

use crate::jinja::add_template;
use crate::notifier::{get_tag, http_summary, notify_templated, templated_test_message, Event, HostStat, SendFut};

const KIND: &str = "tgbot";
pub const DEFAULT_API: &str = "https://api.telegram.org";

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub bot_token: String,
    pub chat_id: String,
    /// Bot API address; empty means https://api.telegram.org. A reverse proxy of the Bot API
    /// can be used where api.telegram.org is not reachable.
    #[serde(default)]
    pub api_url: String,
    pub title: String,
    pub online_tpl: String,
    pub offline_tpl: String,
    pub custom_tpl: String,
}

impl Config {
    pub fn api_base(&self) -> &str {
        let u = self.api_url.trim().trim_end_matches('/');
        if u.is_empty() {
            DEFAULT_API
        } else {
            u
        }
    }
}

pub struct TGBot {
    config: &'static Config,
    http_client: reqwest::Client,
}

impl TGBot {
    pub fn new(cfg: &'static Config) -> Self {
        add_template(KIND, get_tag(&Event::NodeUp), cfg.online_tpl.clone());
        add_template(KIND, get_tag(&Event::NodeDown), cfg.offline_tpl.clone());
        add_template(KIND, get_tag(&Event::Custom), cfg.custom_tpl.clone());
        Self {
            config: cfg,
            http_client: reqwest::Client::new(),
        }
    }
}

impl crate::notifier::Notifier for TGBot {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn deliver(&self, html_content: String) -> SendFut {
        let mut data = HashMap::new();
        data.insert("chat_id", self.config.chat_id.clone());
        data.insert("parse_mode", "HTML".to_string());
        data.insert("text", html_content);
        let url = format!("{}/bot{}/sendMessage", self.config.api_base(), self.config.bot_token);
        let http_client = self.http_client.clone();
        Box::pin(async move {
            let resp = http_client
                .post(&url)
                .timeout(Duration::from_secs(10))
                .json(&data)
                .send()
                .await
                // the URL holds the bot token
                .map_err(|e| anyhow!("无法连接 Telegram：{}", e.without_url()))?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            if status.is_success() && v["ok"].as_bool() == Some(true) {
                Ok(format!("Telegram 已接收，message_id={}", v["result"]["message_id"]))
            } else if let Some(d) = v["description"].as_str() {
                Err(anyhow!("Telegram 拒绝：{d}（HTTP {}）", status.as_u16()))
            } else {
                Err(anyhow!("Telegram 返回异常：{}", http_summary(status, &body)))
            }
        })
    }

    fn test(&self) -> SendFut {
        self.deliver(templated_test_message(KIND, self.config))
    }

    fn notify(&self, e: &Event, stat: &HostStat) -> Result<()> {
        notify_templated(self, &self.config.title, self.config, e, stat);
        Ok(())
    }
}
