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

/// State of one resource alert (custom template / webhook script) for one channel and node.
#[derive(Debug, Clone, Copy)]
struct AlertState {
    /// first check in the current streak at which the condition held
    since: u64,
    /// latest check at which it held
    last_seen: u64,
    /// when the alert was last sent during this streak
    sent_at: Option<u64>,
}

static ALERTS: Lazy<Mutex<std::collections::HashMap<(String, String), AlertState>>> = Lazy::new(Default::default);

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Decide whether a firing resource alert goes out now.
///
/// `firing` is whether the channel's template/script produced a message at this check.
/// The alert is sent once the condition has held for `duration` seconds (measured between
/// checks), then not again while it keeps holding, unless `repeat` > 0 (resend every `repeat`
/// seconds). A check where it no longer holds ends the streak. A gap longer than `max_gap`
/// between checks (node offline, notifier rebuilt) also starts a new streak.
pub fn alert_gate_at(kind: &str, host: &str, firing: bool, now: u64, duration: u64, repeat: u64, max_gap: u64) -> bool {
    let Ok(mut m) = ALERTS.lock() else { return firing };
    let key = (kind.to_string(), host.to_string());
    if !firing {
        if m.remove(&key).is_some_and(|s| s.sent_at.is_some()) {
            info!("{kind}: resource alert for {host} cleared");
        }
        return false;
    }
    let st = m.entry(key).or_insert(AlertState { since: now, last_seen: now, sent_at: None });
    if now.saturating_sub(st.last_seen) > max_gap {
        *st = AlertState { since: now, last_seen: now, sent_at: None };
    }
    st.last_seen = now;
    let send = match st.sent_at {
        None => now.saturating_sub(st.since) >= duration,
        Some(t) => repeat > 0 && now.saturating_sub(t) >= repeat,
    };
    if send {
        st.sent_at = Some(now);
    } else {
        trace!("{kind}: resource alert for {host} held back (since {}, sent {:?})", st.since, st.sent_at);
    }
    send
}

/// `alert_gate_at` with the running configuration.
pub fn alert_gate(kind: &str, host: &str, firing: bool) -> bool {
    let (duration, repeat, interval) = crate::G_CONFIG
        .get()
        .map_or((0, 0, crate::config::MIN_INTERVAL_SECS), |c| (c.alert_duration, c.alert_repeat, c.notify_interval));
    alert_gate_at(kind, host, firing, unix_now(), duration, repeat, interval * 3 + 30)
}

/// Forget every alert streak of a node (it went offline or came back).
pub fn alert_reset(host: &str) {
    if let Ok(mut m) = ALERTS.lock() {
        m.retain(|(_, h), _| h != host);
    }
}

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
            if alert_gate(n.kind(), &stat.name, !content.is_empty()) {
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

#[cfg(test)]
mod alert_gate_tests {
    use super::alert_gate_at;

    fn run(kind: &str, steps: &[(u64, bool)], duration: u64, repeat: u64) -> Vec<u64> {
        steps
            .iter()
            .filter(|&&(t, f)| alert_gate_at(kind, "h", f, t, duration, repeat, 120))
            .map(|&(t, _)| t)
            .collect()
    }

    #[test]
    fn needs_sustained_condition_and_sends_once() {
        let s: Vec<_> = (0..20).map(|i| (i * 30, true)).collect();
        assert_eq!(run("t1", &s, 120, 0), vec![120]);
    }

    #[test]
    fn spike_shorter_than_duration_is_ignored() {
        let s = [(0, true), (30, true), (60, false), (90, true), (120, true), (150, false)];
        assert!(run("t2", &s, 120, 0).is_empty());
    }

    #[test]
    fn recovery_rearms() {
        let s = [(0, true), (30, true), (60, false), (90, true), (120, true), (150, true)];
        assert_eq!(run("t3", &s, 30, 0), vec![30, 120]);
    }

    #[test]
    fn repeat_interval() {
        let s: Vec<_> = (0..=10).map(|i| (i * 30, true)).collect();
        assert_eq!(run("t4", &s, 0, 100), vec![0, 120, 240]);
    }

    #[test]
    fn gap_restarts_streak() {
        let s = [(0, true), (30, true), (60, true), (600, true), (630, true), (660, true)];
        assert_eq!(run("t5", &s, 60, 0), vec![60, 660]);
    }
}
