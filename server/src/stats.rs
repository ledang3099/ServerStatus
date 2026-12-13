// Modified in this fork: hot-reloadable config, node registry, display names / groups / order,
// group clients can no longer take over a static host's identity.
#![allow(unused)]
use anyhow::Result;
use chrono::{Datelike, Local, Timelike};
use once_cell::sync::OnceCell;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::fs::File;
use std::io::Write;
use std::sync::mpsc::sync_channel;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Host;
use crate::notifier::{Event, Notifier};
use crate::payload::{HostStat, StatsResp};

const SAVE_INTERVAL: u64 = 60;
const OS_LIST: [&str; 10] = [
    "centos", "debian", "ubuntu", "arch", "windows", "macos", "pi", "android", "linux", "freebsd",
];

static STAT_SENDER: OnceCell<SyncSender<Cow<HostStat>>> = OnceCell::new();

pub struct StatsMgr {
    resp_json: Arc<Mutex<String>>,
    stats_data: Arc<Mutex<StatsResp>>,
    hosts_map: Arc<Mutex<HashMap<String, Host>>>,
    stat_map: Arc<Mutex<HashMap<String, Arc<HostStat>>>>,
}

/// Live metrics for the admin node list.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LiveSummary {
    pub online: bool,
    pub cpu: f64,
    pub memory_used: u64,
    pub memory_total: u64,
    pub hdd_used: u64,
    pub hdd_total: u64,
    pub uptime: String,
    pub latest_ts: u64,
}

fn baseline_cmp(a: &HostStat, b: &HostStat) -> std::cmp::Ordering {
    if a.weight != b.weight {
        return a.weight.cmp(&b.weight).reverse();
    }
    if a.pos != b.pos {
        return a.pos.cmp(&b.pos);
    }
    // same group
    a.alias.cmp(&b.alias)
}

/// Display order: display group (by group order, then id; ungrouped last), then the node's
/// explicit order (ascending, ties by stable id), then nodes without an explicit order in the
/// baseline order (weight / config position / name).
pub fn display_cmp(cfg: &crate::config::Config, a: &HostStat, b: &HostStat) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let group_key = |s: &HostStat| {
        cfg.node_profiles
            .get(&s.name)
            .and_then(|p| cfg.display_group(&p.group))
            .map_or((1, 0, String::new()), |g| (0, g.order, g.id.clone()))
    };
    let ord = |s: &HostStat| cfg.node_profiles.get(&s.name).and_then(|p| p.order);
    group_key(a).cmp(&group_key(b)).then_with(|| match (ord(a), ord(b)) {
        (Some(x), Some(y)) => x.cmp(&y).then_with(|| a.name.cmp(&b.name)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => baseline_cmp(a, b),
    })
}

impl StatsMgr {
    pub fn new() -> Self {
        Self {
            resp_json: Arc::new(Mutex::new("{}".to_string())),
            stats_data: Arc::new(Mutex::new(StatsResp::new())),
            hosts_map: Arc::new(Mutex::new(HashMap::new())),
            stat_map: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Apply a newly published config to the live host table: add/update/remove static hosts,
    /// refresh or drop dynamic hosts whose template changed or disappeared.
    pub fn sync_hosts(&self, cfg: &crate::config::Config) {
        let mut removed = vec![];
        if let Ok(mut hm) = self.hosts_map.lock() {
            hm.retain(|name, h| {
                let keep = if h.gid.is_empty() {
                    cfg.hosts_map.contains_key(name)
                } else {
                    cfg.hosts_group_map.contains_key(&h.gid) && !cfg.hosts_map.contains_key(name)
                };
                if !keep {
                    removed.push(name.clone());
                }
                keep
            });
            for (name, h) in &cfg.hosts_map {
                let mut nh = h.clone();
                if let Some(old) = hm.get(name) {
                    nh.last_network_in = old.last_network_in;
                    nh.last_network_out = old.last_network_out;
                    nh.latest_ts = old.latest_ts;
                }
                hm.insert(name.clone(), nh);
            }
            for h in hm.values_mut() {
                if h.gid.is_empty() {
                    continue;
                }
                if let Some(g) = cfg.hosts_group_map.get(&h.gid) {
                    let mut nh = g.inst_host(&h.name);
                    nh.last_network_in = h.last_network_in;
                    nh.last_network_out = h.last_network_out;
                    nh.latest_ts = h.latest_ts;
                    *h = nh;
                }
            }
        }
        if let Ok(mut sm) = self.stat_map.lock() {
            for name in &removed {
                sm.remove(name);
            }
        }
    }

    pub fn live_summary(&self) -> HashMap<String, LiveSummary> {
        let data = self.stats_data.lock().unwrap();
        data.servers
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    LiveSummary {
                        online: s.online4 || s.online6,
                        cpu: s.cpu,
                        memory_used: s.memory_used,
                        memory_total: s.memory_total,
                        hdd_used: s.hdd_used,
                        hdd_total: s.hdd_total,
                        uptime: s.uptime_str.clone(),
                        latest_ts: s.latest_ts,
                    },
                )
            })
            .collect()
    }

    fn load_last_network(hosts_map: &mut HashMap<String, Host>) {
        let contents = fs::read_to_string("stats.json").unwrap_or_default();
        if contents.is_empty() {
            return;
        }

        if let Ok(stats_json) = serde_json::from_str::<serde_json::Value>(contents.as_str()) {
            if let Some(servers) = stats_json["servers"].as_array() {
                for v in servers {
                    if let (Some(name), Some(last_network_in), Some(last_network_out)) = (
                        v["name"].as_str(),
                        v["last_network_in"].as_u64(),
                        v["last_network_out"].as_u64(),
                    ) {
                        if let Some(srv) = hosts_map.get_mut(name) {
                            srv.last_network_in = last_network_in;
                            srv.last_network_out = last_network_out;

                            trace!("{} => last in/out ({}/{}))", &name, last_network_in, last_network_out);
                        }
                    } else {
                        error!("invalid json => {v:?}");
                    }
                }
                trace!("load stats.json succ!");
            }
        } else {
            warn!("ignore invalid stats.json");
        }
    }

    #[allow(clippy::too_many_lines)]
    #[allow(clippy::unnecessary_wraps)]
    pub fn init(&mut self, notifies: Arc<Mutex<Vec<Box<dyn Notifier + Send>>>>) -> Result<()> {
        let cfg0 = crate::G_CONFIG.get().unwrap();
        *self.hosts_map.lock().unwrap() = cfg0.hosts_map.clone();
        let hosts_map_base = self.hosts_map.clone();

        // load last_network_in/out
        if let Ok(mut hosts_map_guard) = hosts_map_base.lock() {
            Self::load_last_network(&mut hosts_map_guard);
        }

        let (stat_tx, stat_rx) = sync_channel(512);
        STAT_SENDER.set(stat_tx).unwrap();
        let (notifier_tx, notifier_rx) = sync_channel(512);

        let stat_map = self.stat_map.clone();
        // dynamic nodes removed by group_gc after their NodeDown went out: a later report from
        // one of them is a NodeUp although no previous stat is left to compare with
        let down_gone: Arc<Mutex<HashSet<String>>> = Arc::default();

        // stat_rx thread
        thread::spawn({
            let hosts_map = hosts_map_base.clone();
            let stat_map = stat_map.clone();
            let notifier_tx = notifier_tx.clone();
            let down_gone = down_gone.clone();

            move || loop {
                while let Ok(mut stat) = stat_rx.recv() {
                    trace!("recv stat `{stat:?}");
                    let cfg = crate::G_CONFIG.get().unwrap();

                    let mut stat_t = stat.to_mut();

                    // group mode
                    if !stat_t.gid.is_empty() {
                        if stat_t.alias.is_empty() {
                            stat_t.alias = stat_t.name.clone();
                        }

                        if let Ok(mut hosts_map) = hosts_map.lock() {
                            let host = hosts_map.get(&stat_t.name);
                            // a group client must not take over a static host's identity
                            if cfg.hosts_map.contains_key(&stat_t.name) {
                                warn!("reject group report using static host name `{}`", stat_t.name);
                                continue;
                            }
                            if host.is_none() || !host.unwrap().gid.eq(&stat_t.gid) {
                                if let Some(group) = cfg.hosts_group_map.get(&stat_t.gid) {
                                    // 名称不变，换组了，更新组配置 & last in/out
                                    let mut inst = group.inst_host(&stat_t.name);
                                    if let Some(o) = host {
                                        inst.last_network_in = o.last_network_in;
                                        inst.last_network_out = o.last_network_out;
                                    }
                                    hosts_map.insert(stat_t.name.clone(), inst);
                                } else {
                                    continue;
                                }
                            }
                        }
                    }

                    //
                    if let Ok(mut hosts_map) = hosts_map.lock() {
                        let host_info = hosts_map.get_mut(&stat_t.name);
                        if host_info.is_none() {
                            error!("invalid stat `{stat_t:?}");
                            continue;
                        }
                        let info = host_info.unwrap();

                        if info.disabled {
                            continue;
                        }

                        // 补齐
                        if stat_t.location.is_empty() {
                            stat_t.location = info.location.clone();
                        }
                        if stat_t.host_type.is_empty() {
                            stat_t.host_type = info.r#type.clone();
                        }
                        stat_t.notify = info.notify && stat_t.notify;
                        stat_t.pos = info.pos;
                        stat_t.disabled = info.disabled;
                        stat_t.weight += info.weight;
                        stat_t.labels = info.labels.clone();

                        // !group
                        if !info.alias.is_empty() {
                            stat_t.alias = info.alias.clone();
                        }
                        stat_t.base_alias = stat_t.alias.clone();
                        // admin display name right away: a NodeUp sent below must not wait for
                        // the timer thread to apply it
                        if let Some(p) = cfg.node_profiles.get(&stat_t.name).filter(|p| !p.display_name.is_empty()) {
                            stat_t.alias = p.display_name.clone();
                        }

                        info.latest_ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
                        stat_t.latest_ts = info.latest_ts;
                        crate::admin::nodes::touch(stat_t, info.latest_ts);

                        // last_network_in/out
                        if !stat_t.vnstat {
                            let local_now = Local::now();
                            if info.last_network_in == 0
                                || (stat_t.network_in != 0 && info.last_network_in > stat_t.network_in)
                                || (local_now.day() == info.monthstart
                                    && local_now.hour() == 0
                                    && local_now.minute() < 5)
                            {
                                info.last_network_in = stat_t.network_in;
                                info.last_network_out = stat_t.network_out;
                            } else {
                                stat_t.last_network_in = info.last_network_in;
                                stat_t.last_network_out = info.last_network_out;
                            }
                        }

                        // uptime str
                        let day = stat_t.uptime / (3600 * 24);
                        if day > 0 {
                            stat_t.uptime_str = format!("{day} 天");
                        } else {
                            stat_t.uptime_str = format!(
                                "{:02}:{:02}:{:02}",
                                stat_t.uptime / 3600,
                                (stat_t.uptime / 60) % 60,
                                stat_t.uptime % 60
                            );
                        }

                        info!("update stat `{stat_t:?}");
                        if let Ok(mut host_stat_map) = stat_map.lock() {
                            let mut notify_up = false;
                            if let Some(pre_stat) = host_stat_map.get(&stat_t.name) {
                                if stat_t.ip_info.is_none() {
                                    stat_t.ip_info = pre_stat.ip_info.clone();
                                }

                                if stat_t.notify && (pre_stat.latest_ts + cfg.offline_threshold < stat_t.latest_ts) {
                                    notify_up = true;
                                }
                            } else if let Ok(mut d) = down_gone.lock() {
                                if d.remove(&stat_t.name) && stat_t.notify {
                                    notify_up = true;
                                }
                            }
                            let arc_stat = Arc::new(stat.into_owned());
                            if notify_up {
                                // node up notify
                                notifier_tx.send((Event::NodeUp, Arc::clone(&arc_stat)));
                            }
                            host_stat_map.insert(arc_stat.name.clone(), arc_stat);
                            //trace!("{:?}", host_stat_map);
                        }
                    }
                }
            }
        });

        // timer thread
        thread::spawn({
            let resp_json = self.resp_json.clone();
            let stats_data = self.stats_data.clone();
            let hosts_map = hosts_map_base.clone();
            let stat_map = stat_map.clone();
            let notifier_tx = notifier_tx.clone();
            let down_gone = down_gone.clone();
            let mut latest_notify_ts = 0_u64;
            let mut latest_save_ts = 0_u64;
            let mut latest_group_gc = 0_u64;
            let mut latest_alert_check_ts = 0_u64;
            let mut latest_registry_save = 0_u64;
            move || loop {
                thread::sleep(Duration::from_millis(500));
                let cfg = crate::G_CONFIG.get().unwrap();

                let mut resp = StatsResp::new();
                let now = resp.updated;
                let mut any_notified = false;

                // group gc
                if latest_group_gc + cfg.group_gc < now {
                    latest_group_gc = now;
                    //
                    if let Ok(mut hm) = hosts_map.lock() {
                        hm.retain(|_, o| o.gid.is_empty() || o.latest_ts + cfg.group_gc >= now);
                    }
                    //
                    if let Ok(mut sm) = stat_map.lock() {
                        let mut gone = down_gone.lock().ok();
                        sm.retain(|name, o| {
                            // an offline dynamic node stays until its NodeDown went out (`disabled`
                            // is set when it is sent); otherwise group_gc <= notify_interval could
                            // drop it first and neither NodeDown nor the later NodeUp would fire
                            let keep = o.gid.is_empty() || o.latest_ts + cfg.group_gc >= now || (o.notify && !o.disabled);
                            if !keep && o.notify {
                                if let Some(g) = gone.as_mut() {
                                    if g.len() < 100_000 {
                                        g.insert(name.clone());
                                    }
                                }
                            }
                            keep
                        });
                    }
                }

                if let Ok(mut host_stat_map) = stat_map.lock() {
                    for (_, stat) in host_stat_map.iter_mut() {
                        if stat.disabled {
                            // keep the presentation fields current for silenced/offline hosts too
                            let o = Arc::make_mut(stat);
                            if o.latest_ts + cfg.offline_threshold < now {
                                o.online4 = false;
                                o.online6 = false;
                            }
                            let profile = cfg.node_profiles.get(&o.name);
                            if let Some(p) = profile.filter(|p| !p.display_name.is_empty()) {
                                o.alias = p.display_name.clone();
                            } else if !o.base_alias.is_empty() {
                                o.alias = o.base_alias.clone();
                            }
                            o.group = profile
                                .and_then(|p| cfg.display_group(&p.group))
                                .map(|g| g.name.clone())
                                .unwrap_or_default();
                            resp.servers.push(Arc::clone(stat));
                            continue;
                        }
                        let notify_event = {
                            let o = Arc::make_mut(stat);
                            // presentation: admin display name / group (refreshed every tick)
                            let profile = cfg.node_profiles.get(&o.name);
                            let alias = profile
                                .filter(|p| !p.display_name.is_empty())
                                .map_or_else(|| o.base_alias.clone(), |p| p.display_name.clone());
                            if !alias.is_empty() {
                                o.alias = alias;
                            }
                            o.group = profile
                                .and_then(|p| cfg.display_group(&p.group))
                                .map(|g| g.name.clone())
                                .unwrap_or_default();
                            // 30s 下线
                            if o.latest_ts + cfg.offline_threshold < now {
                                o.online4 = false;
                                o.online6 = false;
                            }

                            // labels
                            if !o.labels.contains("os=") {
                                if let Some(sys_info) = &o.sys_info {
                                    let os_r = sys_info.os_release.to_lowercase();
                                    for s in &OS_LIST {
                                        if os_r.contains(s) {
                                            if o.labels.is_empty() {
                                                write!(o.labels, "os={s}");
                                            } else {
                                                write!(o.labels, ";os={s}");
                                            }
                                            break;
                                        }
                                    }
                                }
                            }

                            // determine notify event (o is dropped after this block)
                            if o.notify && latest_notify_ts + cfg.notify_interval < now {
                                if o.online4 || o.online6 {
                                    Some(Event::Custom)
                                } else {
                                    o.disabled = true;
                                    Some(Event::NodeDown)
                                }
                            } else {
                                None
                            }
                        };

                        // client notify — Arc::clone is O(1), no HostStat copy
                        if let Some(event) = notify_event {
                            notifier_tx.send((event, Arc::clone(stat)));
                            any_notified = true;
                        }

                        resp.servers.push(Arc::clone(stat));
                    }
                    if any_notified {
                        latest_notify_ts = now;
                    }
                }

                resp.servers.sort_by(|a, b| display_cmp(cfg, a, b));

                if latest_registry_save + 30 < now {
                    latest_registry_save = now;
                    crate::admin::nodes::save_if_dirty();
                }

                // last_network_in/out save /60s
                if latest_save_ts + SAVE_INTERVAL < now {
                    latest_save_ts = now;
                    if !resp.servers.is_empty() {
                        if let Ok(mut file) = crate::admin::store::create_private(std::path::Path::new("stats.json")) {
                            file.write_all(serde_json::to_string(&resp).unwrap().as_bytes());
                            file.flush();
                            trace!("save stats.json succ!");
                        } else {
                            error!("save stats.json fail!");
                        }
                    }
                }
                //
                if let Ok(mut o) = resp_json.lock() {
                    *o = serde_json::to_string(&resp).unwrap();
                }
                if let Ok(mut o) = stats_data.lock() {
                    *o = resp;
                }
            }
        });

        // notify thread
        thread::spawn(move || loop {
            while let Ok(msg) = notifier_rx.recv() {
                let (e, stat) = msg;
                let notify_list = &*notifies.lock().unwrap();
                trace!("recv notify => {e:?}, {stat:?}");
                if !matches!(e, Event::Custom) {
                    crate::notifier::alert_reset(&stat.name);
                }
                for n in notify_list {
                    trace!("{} notify {:?} => {:?}", n.kind(), e, stat);
                    n.notify(&e, &stat);
                }
            }
        });

        Ok(())
    }

    pub fn get_stats(&self) -> Arc<Mutex<StatsResp>> {
        self.stats_data.clone()
    }

    pub fn get_stats_json(&self) -> String {
        self.resp_json.lock().unwrap().to_string()
    }

    #[allow(clippy::unused_self)]
    #[allow(clippy::unnecessary_wraps)]
    pub fn report(&self, data: serde_json::Value) -> Result<()> {
        static SENDER: LazyLock<SyncSender<Cow<'static, HostStat>>> =
            LazyLock::new(|| STAT_SENDER.get().unwrap().clone());

        match serde_json::from_value(data) {
            Ok(stat) => {
                trace!("send stat => {stat:?} ");
                SENDER.send(Cow::Owned(stat));
            }
            Err(err) => {
                error!("report error => {err:?}");
            }
        }
        Ok(())
    }

    pub fn get_all_info(&self) -> Result<serde_json::Value> {
        let data = self.stats_data.lock().unwrap();
        let mut resp_json = serde_json::to_value(&*data)?;
        // for skip_serializing
        if let Some(srv_list) = resp_json["servers"].as_array_mut() {
            for (idx, stat) in data.servers.iter().enumerate() {
                if let Some(srv) = srv_list[idx].as_object_mut() {
                    srv.insert("ip_info".into(), serde_json::to_value(stat.ip_info.as_ref())?);
                    srv.insert("sys_info".into(), serde_json::to_value(stat.sys_info.as_ref())?);
                }
            }
        } else {
            // todo!()
        }

        Ok(resp_json)
    }
}
