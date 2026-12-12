#![deny(warnings)]
// Modified in this fork: an unusable log directory is reported instead of panicking.
use anyhow::{anyhow, Result};
use chrono::Local;
use minijinja::context;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;

use crate::jinja::{add_template, render_template};
use crate::notifier::{sample_host, Event, HostStat, SendFut, TEST_PREFIX};

const KIND: &str = "log";

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub log_dir: String,
    pub tpl: String,
}

pub struct Log {
    config: &'static Config,
}

impl Log {
    pub fn new(cfg: &'static Config) -> Self {
        add_template(KIND, "tpl", cfg.tpl.clone());
        if let Err(e) = fs::create_dir_all(&cfg.log_dir) {
            error!("log notifier: can't create dir `{}`: {e}", cfg.log_dir);
        }
        Self { config: cfg }
    }
}

impl crate::notifier::Notifier for Log {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn deliver(&self, mut content: String) -> SendFut {
        let dt = Local::now().format("%Y-%m-%d").to_string();
        let log_file = Path::new(&self.config.log_dir).join(format!("ssr.log.{dt}"));
        Box::pin(async move {
            if !content.ends_with('\n') {
                content.push('\n');
            }
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_file)
                .await
                .map_err(|e| anyhow!("无法打开日志文件 {}：{e}", log_file.display()))?;
            file.write_all(content.as_bytes())
                .await
                .map_err(|e| anyhow!("无法写入日志文件 {}：{e}", log_file.display()))?;
            file.flush().await?;
            Ok(format!("已写入 {}", log_file.display()))
        })
    }

    fn test(&self) -> SendFut {
        let host = sample_host();
        let s = render_template(
            KIND,
            "tpl",
            context!(event => Event::NodeUp, host => host, config => self.config),
            true,
        )
        .unwrap_or_default();
        self.deliver(format!("{TEST_PREFIX}{s}"))
    }

    fn notify(&self, e: &Event, stat: &HostStat) -> Result<()> {
        let content = render_template(
            self.kind(),
            "tpl",
            context!(event => e, host => stat, config => self.config, ip_info => stat.ip_info, sys_info => stat.sys_info),
            true,
        )
        .unwrap_or_default();
        self.send_notify(content)
    }
}
