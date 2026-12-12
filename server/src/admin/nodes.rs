//! Registry of nodes that have reported at least once ("last seen" records), persisted next to
//! the config as `nodes_state.json`. Display data (name, note, group, order) lives in config.toml
//! under `[node_profiles]`; this file only holds runtime facts.
use once_cell::sync::{Lazy, OnceCell};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::payload::HostStat;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SeenNode {
    pub id: String,
    /// Registration template (hosts_group.gid); empty for static hosts.
    #[serde(default)]
    pub gid: String,
    pub first_seen: u64,
    pub last_seen: u64,
    /// Alias the client reported (group mode `--alias`, usually the hostname).
    #[serde(default)]
    pub reported_alias: String,
    #[serde(default)]
    pub host_name: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Default)]
struct Registry {
    nodes: BTreeMap<String, SeenNode>,
    dirty: bool,
}

static PATH: OnceCell<PathBuf> = OnceCell::new();
static REG: Lazy<Mutex<Registry>> = Lazy::new(Default::default);

pub fn init(path: PathBuf) {
    if let Ok(content) = fs::read_to_string(&path) {
        match serde_json::from_str::<Vec<SeenNode>>(&content) {
            Ok(list) => {
                let mut reg = REG.lock().unwrap();
                for n in list {
                    reg.nodes.insert(n.id.clone(), n);
                }
            }
            Err(e) => warn!("ignore invalid {}: {e}", path.display()),
        }
        super::store::restrict(&path);
    }
    let _ = PATH.set(path);
}

pub fn touch(stat: &HostStat, now: u64) {
    let mut reg = REG.lock().unwrap();
    let e = reg.nodes.entry(stat.name.clone()).or_insert_with(|| SeenNode {
        id: stat.name.clone(),
        first_seen: now,
        ..Default::default()
    });
    let mut changed = e.last_seen / 60 != now / 60; // persist at most ~once a minute per node
    e.last_seen = now;
    let mut set = |dst: &mut String, src: &str| {
        if !src.is_empty() && dst != src {
            *dst = src.to_string();
            changed = true;
        }
    };
    set(&mut e.gid, &stat.gid);
    if !stat.gid.is_empty() {
        set(&mut e.reported_alias, &stat.base_alias);
    }
    if let Some(si) = &stat.sys_info {
        set(&mut e.host_name, &si.host_name);
        set(&mut e.os, &si.os_release);
        set(&mut e.arch, &si.os_arch);
        set(&mut e.version, &si.version);
    }
    if let Some(ip) = &stat.ip_info {
        set(&mut e.ip, &ip.query);
    }
    if changed {
        reg.dirty = true;
    }
}

pub fn snapshot() -> Vec<SeenNode> {
    REG.lock().unwrap().nodes.values().cloned().collect()
}

pub fn get(id: &str) -> Option<SeenNode> {
    REG.lock().unwrap().nodes.get(id).cloned()
}

pub fn forget(id: &str) -> bool {
    let mut reg = REG.lock().unwrap();
    let removed = reg.nodes.remove(id).is_some();
    if removed {
        reg.dirty = true;
    }
    drop(reg);
    save_if_dirty();
    removed
}

pub fn save_if_dirty() {
    let Some(path) = PATH.get() else { return };
    let data = {
        let mut reg = REG.lock().unwrap();
        if !reg.dirty {
            return;
        }
        reg.dirty = false;
        serde_json::to_string_pretty(&reg.nodes.values().collect::<Vec<_>>()).unwrap_or_default()
    };
    let tmp = path.with_extension("json.tmp");
    if super::store::write_private(&tmp, data.as_bytes()).and_then(|()| fs::rename(&tmp, path)).is_err() {
        warn!("save {} fail", path.display());
        REG.lock().unwrap().dirty = true;
    }
}
