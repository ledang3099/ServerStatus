//! Publishing a new configuration to the running server.
use log::{error, info};
use once_cell::sync::OnceCell;
use serde::Serialize;
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::notifier::{self, Notifier};
use crate::{G_CONFIG, G_STATS_MGR};

pub type Notifiers = Arc<Mutex<Vec<Box<dyn Notifier + Send>>>>;

/// Values that only take effect at process start.
#[derive(Debug, Clone, Serialize)]
pub struct Boot {
    pub http_addr: String,
    pub grpc_addr: String,
    pub grpc_tls: u32,
    pub tls_dir: String,
}

static BOOT: OnceCell<Boot> = OnceCell::new();
static NOTIFIERS: OnceCell<Notifiers> = OnceCell::new();

pub fn init_boot(cfg: &Config) {
    let _ = BOOT.set(Boot {
        http_addr: cfg.http_addr.clone(),
        grpc_addr: cfg.grpc_addr.clone(),
        grpc_tls: cfg.grpc_tls,
        tls_dir: cfg.tls_dir.clone(),
    });
}

pub fn notifiers() -> Notifiers {
    NOTIFIERS.get_or_init(|| Arc::new(Mutex::new(Vec::new()))).clone()
}

pub fn build_notifiers(cfg: &'static Config) -> Vec<Box<dyn Notifier + Send>> {
    let mut v: Vec<Box<dyn Notifier + Send>> = Vec::new();
    // The HTTP notifiers call `reqwest::Client::new()`, which panics when the host has no CA
    // certificates; release builds use panic = "abort", so that would kill the server. Probe
    // with the fallible builder first and skip those notifiers with an error instead.
    let needs_http = cfg.tgbot.enabled || cfg.wechat.enabled || cfg.webhook.enabled;
    let http_ok = !needs_http || match reqwest::Client::builder().build() {
        Ok(_) => true,
        Err(e) => {
            error!("HTTP notifiers disabled: cannot create an HTTPS client ({e}); install ca-certificates");
            false
        }
    };
    fn add(v: &mut Vec<Box<dyn Notifier + Send>>, kind: &str, ok: bool, f: impl FnOnce() -> Box<dyn Notifier + Send>) {
        if ok {
            v.push(f());
        } else {
            error!("notifier `{kind}` is enabled in config.toml but disabled at runtime (see above)");
        }
    }
    if cfg.tgbot.enabled {
        add(&mut v, "tgbot", http_ok, || Box::new(notifier::tgbot::TGBot::new(&cfg.tgbot)));
    }
    if cfg.wechat.enabled {
        add(&mut v, "wechat", http_ok, || Box::new(notifier::wechat::WeChat::new(&cfg.wechat)));
    }
    if cfg.email.enabled {
        add(&mut v, "email", true, || Box::new(notifier::email::Email::new(&cfg.email)));
    }
    if cfg.log.enabled {
        add(&mut v, "log", true, || Box::new(notifier::log::Log::new(&cfg.log)));
    }
    if cfg.webhook.enabled {
        add(&mut v, "webhook", http_ok, || Box::new(notifier::webhook::Webhook::new(&cfg.webhook)));
    }
    v
}

/// Swap in a new config: global pointer, notifiers, host tables of the stats manager.
pub fn publish(cfg: Config, version: &str) {
    let cfg = G_CONFIG.set(cfg);
    super::store::store().set_running_version(version.to_string());
    // notifier constructors need a tokio handle; only rebuild once the server runs
    if notifier::NOTIFIER_HANDLE.lock().unwrap().is_some() {
        let list = build_notifiers(cfg);
        *notifiers().lock().unwrap() = list;
    }
    if let Some(mgr) = G_STATS_MGR.get() {
        mgr.sync_hosts(cfg);
    }
    info!("config published, version {version}");
}

/// Settings saved in the file that differ from what the process started with.
#[derive(Debug, Serialize)]
pub struct Pending {
    pub field: &'static str,
    pub running: String,
    pub saved: String,
}

pub fn restart_pending() -> Vec<Pending> {
    let (Some(b), Some(c)) = (BOOT.get(), G_CONFIG.get()) else {
        return vec![];
    };
    let mut v = vec![];
    let mut push = |field, running: String, saved: String| {
        if running != saved {
            v.push(Pending { field, running, saved });
        }
    };
    push("http_addr", b.http_addr.clone(), c.http_addr.clone());
    push("grpc_addr", b.grpc_addr.clone(), c.grpc_addr.clone());
    push("grpc_tls", b.grpc_tls.to_string(), c.grpc_tls.to_string());
    push("tls_dir", b.tls_dir.clone(), c.tls_dir.clone());
    v
}

pub fn boot() -> Option<&'static Boot> {
    BOOT.get()
}
