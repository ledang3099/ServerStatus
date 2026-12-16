#![deny(warnings)]
// Modified in this fork: invalid addresses or SMTP settings are reported instead of panicking.
use anyhow::{anyhow, Result};
use lettre::{
    message::{header, Mailbox, Mailboxes, MultiPart, SinglePart},
    transport::smtp::authentication::Credentials,
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use serde::{Deserialize, Serialize};

use crate::jinja::add_template;
use crate::notifier::{get_tag, notify_templated, templated_test_message, Event, HostStat, SendFut};

const KIND: &str = "email";

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub server: String,
    pub username: String,
    pub password: String,
    pub to: String,
    pub subject: String,
    pub title: String,
    pub online_tpl: String,
    pub offline_tpl: String,
    pub custom_tpl: String,
}

/// Sender and recipients, as checked when the config is loaded.
pub fn parse_addresses(cfg: &Config) -> Result<(Mailbox, Mailboxes), String> {
    let addr: lettre::Address = cfg
        .username
        .trim()
        .parse()
        .map_err(|e| format!("SMTP 用户名 `{}` 不是合法的邮箱地址（{e}）", cfg.username))?;
    let from = Mailbox::new(Some("PM监控".to_string()), addr);
    let to: Mailboxes = cfg
        .to
        .replace(';', ",")
        .parse()
        .map_err(|e| format!("收件人 `{}` 格式不正确，多个地址用英文分号分隔（{e}）", cfg.to))?;
    if to.iter().next().is_none() {
        return Err("至少需要一个收件人".into());
    }
    Ok((from, to))
}

pub struct Email {
    config: &'static Config,
}

impl Email {
    pub fn new(cfg: &'static Config) -> Self {
        add_template(KIND, get_tag(&Event::NodeUp), cfg.online_tpl.clone());
        add_template(KIND, get_tag(&Event::NodeDown), cfg.offline_tpl.clone());
        add_template(KIND, get_tag(&Event::Custom), cfg.custom_tpl.clone());
        Self { config: cfg }
    }

    fn build(&self, html_content: String) -> Result<Message> {
        let (from, to) = parse_addresses(self.config).map_err(|e| anyhow!(e))?;
        let mut builder = Message::builder().subject(self.config.subject.clone()).from(from);
        for mailbox in to.iter() {
            builder = builder.to(mailbox.clone());
        }
        builder
            .multipart(
                MultiPart::alternative().singlepart(
                    SinglePart::builder()
                        .header(header::ContentType::TEXT_HTML)
                        .body(html_content),
                ),
            )
            .map_err(|e| anyhow!("无法生成邮件：{e}"))
    }
}

impl crate::notifier::Notifier for Email {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn deliver(&self, html_content: String) -> SendFut {
        let email = self.build(html_content);
        let creds = Credentials::new(self.config.username.clone(), self.config.password.clone());
        let smtp_server = self.config.server.trim().to_string();
        Box::pin(async move {
            let email = email?;
            let mailer: AsyncSmtpTransport<Tokio1Executor> =
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp_server)
                    .map_err(|e| anyhow!("SMTP 服务器 `{smtp_server}` 无效：{e}"))?
                    .credentials(creds)
                    .build();
            let r = mailer.send(email).await.map_err(|e| anyhow!("SMTP 发送失败：{e}"))?;
            Ok(format!("SMTP 已接收：{}", r.code()))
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
