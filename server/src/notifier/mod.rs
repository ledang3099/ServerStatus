// Modified in this fork: one delivery path per notifier that reports the provider's answer
// (used for real events and for the admin "send test message" button), no panics on bad
// configuration or delivery errors.
use anyhow::Result;
use once_cell::sync::Lazy;
use serde::Serialize;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use tokio::runtime::Handle;

use crate::payload::HostStat;

pub mod email;
pub mod log;
pub mod tgbot;
pub mod webhook;
pub mod wechat;

pub static NOTIFIER_HANDLE: Lazy<Mutex<Option<Handle>>> = Lazy::new(Default::default);

/// One delivery attempt; resolves to a short description of what the provider answered.
pub type SendFut = Pin<Box<dyn Future<Output = Result<String>> + Send>>;

#[derive(Debug, Serialize, Clone)]
pub enum Event {
    NodeUp,
    NodeDown,
    Custom,
}

fn get_tag(e: &Event) -> &'static str {
    match *e {
        Event::NodeUp => "NodeUp",
        Event::NodeDown => "NodeDown",
        Event::Custom => "Custom",
    }
}

pub const TEST_PREFIX: &str = "【测试消息】";

/// A made-up host for test messages, so that templates and scripts render as for a real event.
pub fn sample_host() -> HostStat {
    HostStat {
        name: "test-node".into(),
        alias: "测试节点".into(),
        base_alias: "测试节点".into(),
        location: "🏳️".into(),
        host_type: "kvm".into(),
        online4: true,
        notify: true,
        uptime: 3600,
        uptime_str: "01:00:00".into(),
        load_1: 0.5,
        load_5: 0.4,
        load_15: 0.3,
        cpu: 12.0,
        memory_total: 2_048_000,
        memory_used: 512_000,
        hdd_total: 40_960,
        hdd_used: 10_240,
        latest_ts: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        ..Default::default()
    }
}

/// Run a delivery in the background and log its outcome.
pub fn spawn_delivery(kind: &'static str, what: &'static str, fut: SendFut) {
    let handle = NOTIFIER_HANDLE.lock().ok().and_then(|h| h.as_ref().cloned());
    let Some(handle) = handle else {
        error!("{kind}: no runtime to send the {what} notification");
        return;
    };
    handle.spawn(async move {
        match fut.await {
            Ok(r) => info!("{kind} {what} notification sent: {r}"),
            Err(e) => error!("{kind} {what} notification failed: {e:#}"),
        }
    });
}

/// Short text for an HTTP answer: status and the start of the body.
pub(crate) fn http_summary(status: reqwest::StatusCode, body: &str) -> String {
    let b: String = body.chars().take(300).collect();
    format!("HTTP {} {}", status.as_u16(), b.trim())
}

pub trait Notifier {
    fn kind(&self) -> &'static str;
    /// Render the event and deliver it in the background.
    fn notify(&self, e: &Event, stat: &HostStat) -> Result<()>;
    /// Deliver one rendered message.
    fn deliver(&self, content: String) -> SendFut;
    /// Deliver a test message: the online template rendered for `sample_host()`.
    fn test(&self) -> SendFut;

    fn send_notify(&self, content: String) -> Result<()> {
        if !content.is_empty() {
            spawn_delivery(self.kind(), "event", self.deliver(content));
        }
        Ok(())
    }
    fn notify_test(&self) -> Result<()> {
        spawn_delivery(self.kind(), "test", self.test());
        Ok(())
    }
}

/// Shared implementation of `notify` for the template-based notifiers.
pub(crate) fn notify_templated<C: Serialize>(n: &dyn Notifier, title: &str, cfg: &C, e: &Event, stat: &HostStat) {
    use minijinja::context;
    let content = crate::jinja::render_template(
        n.kind(),
        get_tag(e),
        context!(host => stat, config => cfg, ip_info => stat.ip_info, sys_info => stat.sys_info),
        true,
    )
    .unwrap_or_default();
    match *e {
        Event::NodeUp | Event::NodeDown => {
            let _ = n.send_notify(content);
        }
        Event::Custom => {
            trace!("render.custom.tpl => {content}");
            if !content.is_empty() {
                let _ = n.send_notify(format!("{title}\n{content}"));
            }
        }
    }
}

/// Test message for the template-based notifiers.
pub(crate) fn templated_test_message<C: Serialize>(kind: &str, cfg: &C) -> String {
    use minijinja::context;
    let host = sample_host();
    let s = crate::jinja::render_template(kind, get_tag(&Event::NodeUp), context!(host => host, config => cfg), true)
        .unwrap_or_default();
    if s.is_empty() {
        format!("{TEST_PREFIX}ServerStatus 通知通道可用")
    } else {
        format!("{TEST_PREFIX}\n{s}")
    }
}
