#![deny(warnings)]
// Modified in this fork: errcode of both API calls is checked and reported; errors never contain
// the access token.
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::time::Duration;

use crate::jinja::add_template;
use crate::notifier::{get_tag, notify_templated, templated_test_message, Event, HostStat, SendFut};

// https://developer.work.weixin.qq.com/document/path/91039 (gettoken)
// https://developer.work.weixin.qq.com/document/path/90236 (message/send)
static TOKEN_URL: &str = "https://qyapi.weixin.qq.com/cgi-bin/gettoken";
static SEND_URL: &str = "https://qyapi.weixin.qq.com/cgi-bin/message/send";
const KIND: &str = "wechat";

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub corp_id: String,
    pub corp_secret: String,
    pub agent_id: String,
    pub title: String,
    pub online_tpl: String,
    pub offline_tpl: String,
    pub custom_tpl: String,
}

pub struct WeChat {
    config: &'static Config,
    http_client: reqwest::Client,
}

impl WeChat {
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

fn wx_err(step: &str, v: &serde_json::Value) -> anyhow::Error {
    anyhow!(
        "企业微信{step}失败：errcode={} {}",
        v["errcode"],
        v["errmsg"].as_str().unwrap_or("")
    )
}

impl crate::notifier::Notifier for WeChat {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn deliver(&self, text_content: String) -> SendFut {
        let mut data = HashMap::new();
        data.insert("corpid", self.config.corp_id.clone());
        data.insert("corpsecret", self.config.corp_secret.clone());
        let http_client = self.http_client.clone();
        let agent_id = self.config.agent_id.clone();
        Box::pin(async move {
            let v: serde_json::Value = http_client
                .post(TOKEN_URL)
                .timeout(Duration::from_secs(10))
                .json(&data)
                .send()
                .await
                .map_err(|e| anyhow!("无法连接企业微信：{}", e.without_url()))?
                .json()
                .await
                .map_err(|e| anyhow!("企业微信获取 access_token 的返回无法解析：{}", e.without_url()))?;
            let Some(token) = v["access_token"].as_str().filter(|t| !t.is_empty()) else {
                return Err(wx_err("获取 access_token ", &v));
            };
            let req = serde_json::json!({
                "touser": "@all",
                "agentid": agent_id,
                "msgtype": "text",
                "text": { "content": text_content },
                "safe": 0
            });
            let v: serde_json::Value = http_client
                .post(format!("{SEND_URL}?access_token={token}"))
                .timeout(Duration::from_secs(10))
                .json(&req)
                .send()
                .await
                .map_err(|e| anyhow!("无法连接企业微信：{}", e.without_url()))?
                .json()
                .await
                .map_err(|e| anyhow!("企业微信发送消息的返回无法解析：{}", e.without_url()))?;
            if v["errcode"].as_i64() == Some(0) {
                Ok("企业微信已接收".into())
            } else {
                Err(wx_err("发送消息", &v))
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
