//! Admin backend: config store, sessions, node registry, installer helpers and HTTP API.
pub mod api;
pub mod install;
pub mod nodes;
pub mod password;
pub mod runtime;
pub mod session;
pub mod store;

use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

use crate::G_CONFIG;

pub const INITIAL_PASSWORD_FILE: &str = "admin_initial_password.txt";

fn config_dir() -> PathBuf {
    let st = store::store();
    if st.env_mode {
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    }
    st.path.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_path(name: &str) -> PathBuf {
    config_dir().join(name)
}

/// Make sure there is a hashed admin password and a session secret.
/// - missing password: generate one, store its hash, write the plaintext once to
///   `admin_initial_password.txt` (mode 0600) next to the config — never to the log;
/// - plaintext password from an old config: back up the file and replace it with a hash;
/// - missing jwt_secret: generate one so sessions survive restarts of the signing key.
///
/// If the file cannot be written (read-only, cloud mode) the values are kept in memory only.
pub fn bootstrap() {
    let cfg = G_CONFIG.get().unwrap();
    let mut edits: Vec<(&str, String)> = vec![];
    let mut initial: Option<String> = None;
    let mut migrated = false;

    match cfg.admin_pass.as_deref() {
        None | Some("") => {
            let p = password::random_password();
            edits.push(("admin_pass", password::hash(&p).expect("hash")));
            initial = Some(p);
        }
        Some(p) if !password::is_hash(p) => {
            edits.push(("admin_pass", password::hash(p).expect("hash")));
            migrated = true;
        }
        _ => {}
    }
    if cfg.jwt_secret.as_deref().is_none_or(str::is_empty) {
        edits.push(("jwt_secret", password::random_token(32)));
    }
    // Fresh install (no static node and no registration group): create the `default` group
    // with a random key, so the install page has a working one-line command right away.
    let default_group = (cfg.hosts.is_empty() && cfg.hosts_group.is_empty()).then(new_group_key);
    if edits.is_empty() && default_group.is_none() {
        return;
    }
    let apply = |doc: &mut toml_edit::DocumentMut| -> Result<(), String> {
        for (k, v) in &edits {
            store::set_path(doc, &[(*k).to_string()], &json!(v))?;
        }
        if let Some(key) = &default_group {
            store::set_table_array(doc, &["hosts_group".into()], &[json!({ "gid": DEFAULT_GROUP, "password": key })])?;
        }
        Ok(())
    };

    let st = store::store();
    match st.commit(None, false, &apply) {
        Ok(c) => {
            if migrated {
                eprintln!(
                    "✨ 管理员明文密码已迁移为哈希存储，原文件备份于 {}",
                    c.backup.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
                );
            }
        }
        Err(e) => {
            eprintln!("⚠️  无法写回配置（{e}），本次运行在内存中使用生成的值");
            let (content, version) = st.read().unwrap_or_default();
            let mut doc = content.parse::<toml_edit::DocumentMut>().unwrap_or_default();
            if apply(&mut doc).is_ok() {
                if let Ok(c) = crate::config::parse(&doc.to_string(), false) {
                    runtime::publish(c, &version);
                }
            }
        }
    }
    if default_group.is_some() {
        eprintln!("✨ 已创建注册组 `{DEFAULT_GROUP}`（随机通讯密钥），登录 /admin →「批量安装 Client」复制一键安装命令");
    }

    if let Some(p) = initial {
        let path = data_path(INITIAL_PASSWORD_FILE);
        let user = G_CONFIG.get().unwrap().admin_user.clone().unwrap_or_default();
        match write_private(&path, &format!("用户名: {user}\n初始密码: {p}\n登录 /admin 后请立即修改密码，修改成功后本文件会被删除。\n")) {
            Ok(()) => eprintln!("✨ 已生成初始管理员密码，见 {}（仅 root 可读）", path.display()),
            Err(e) => eprintln!("⚠️  初始管理员密码文件写入失败: {e}；请用 `stat_server -c <config> --admin-passwd` 设置密码"),
        }
    }
}

pub const DEFAULT_GROUP: &str = "default";

/// Communication key of a registration group: 32 hex chars (128 bit), URL- and shell-safe.
pub fn new_group_key() -> String {
    password::random_token(16)
}

fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    store::write_private(path, content.as_bytes())
}

pub fn remove_initial_password_file() {
    let _ = std::fs::remove_file(data_path(INITIAL_PASSWORD_FILE));
}

/// `stat_server -c config.toml --admin-passwd [--admin-user NAME]`: local first-time setup /
/// recovery. Reads the new password from stdin (twice on a terminal) and stores its hash.
pub fn cli_set_password(user: Option<String>) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let read = |prompt: &str| -> anyhow::Result<String> {
        if stdin.is_terminal() {
            eprint!("{prompt}");
            std::io::stderr().flush()?;
        }
        let mut s = String::new();
        stdin.lock().read_line(&mut s)?;
        Ok(s.trim_end_matches(['\r', '\n']).to_string())
    };
    let p1 = read("新管理员密码: ")?;
    if stdin.is_terminal() {
        let p2 = read("再输入一次: ")?;
        anyhow::ensure!(p1 == p2, "两次输入不一致");
    }
    anyhow::ensure!(p1.chars().count() >= 8, "密码至少 8 位");
    let h = password::hash(&p1)?;
    let st = store::store();
    st.commit(None, false, |doc| {
        store::set_path(doc, &["admin_pass".into()], &json!(h))?;
        if let Some(u) = &user {
            store::set_path(doc, &["admin_user".into()], &json!(u))?;
        }
        Ok(())
    })
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    remove_initial_password_file();
    eprintln!("✨ 管理员密码已更新。若服务正在运行，请执行 `systemctl restart stat_server` 使其生效。");
    Ok(())
}
