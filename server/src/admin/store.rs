//! config.toml as the source of truth: versioned reads, conflict detection, validated,
//! comment-preserving edits (toml_edit), backup + atomic replace, and runtime reload.
use anyhow::{anyhow, Result};
use once_cell::sync::OnceCell;
use serde::Serialize;
use serde_json::{Map, Value as Json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::config::{self, LoadError};

const MAX_BACKUPS: usize = 10;

pub struct ConfigStore {
    pub path: PathBuf,
    /// Loaded from SRV_CONF (cloud mode): nothing can be written back.
    pub env_mode: bool,
    lock: Mutex<()>,
    /// Version (hash) of the text the running config was built from.
    running_version: Mutex<String>,
}

static STORE: OnceCell<ConfigStore> = OnceCell::new();

pub fn init(path: &str, env_mode: bool, loaded_content: &str) {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    let st = ConfigStore {
        path: abs,
        env_mode,
        lock: Mutex::new(()),
        running_version: Mutex::new(version_of(loaded_content)),
    };
    if !env_mode {
        st.tighten_permissions();
    }
    let _ = STORE.set(st);
}

/// Create (or truncate) a file readable and writable by its owner only — from the moment it
/// exists, so its content is never visible to other local users, whatever the umask is.
pub fn create_private(path: &Path) -> std::io::Result<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(path)?;
    // an existing file keeps its old mode on open: narrow it as well
    restrict(path);
    Ok(f)
}

/// chmod 0600 when group/other have any access; returns true when it changed something.
pub fn restrict(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::metadata(path) {
            if m.is_file() && m.permissions().mode() & 0o077 != 0 {
                return fs::set_permissions(path, fs::Permissions::from_mode(0o600)).is_ok();
            }
        }
    }
    let _ = path;
    false
}

pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut f = create_private(path)?;
    f.write_all(data)?;
    f.sync_all()
}

pub fn store() -> &'static ConfigStore {
    STORE.get().expect("config store not initialised")
}

pub fn version_of(content: &str) -> String {
    format!("{:x}", md5::compute(content.as_bytes()))
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommitError {
    /// The file changed since `base_version` was read (another admin or a manual edit).
    Conflict { current_version: String },
    /// The edit produced a config that does not validate. Nothing was written.
    Invalid { errors: Vec<LoadError> },
    /// The file on disk is not valid TOML; fix it by hand first.
    Unparsable { errors: Vec<LoadError> },
    /// Writing failed (read-only file, permissions, disk). The original file is untouched.
    Io { message: String },
    /// The request itself was malformed.
    BadRequest { message: String },
}

impl std::fmt::Display for CommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CommitError::Conflict { .. } => write!(f, "配置文件已被其他人修改，请重新载入后再保存"),
            CommitError::Invalid { errors } | CommitError::Unparsable { errors } => {
                write!(f, "{}", config::errors_to_string(errors))
            }
            CommitError::Io { message } | CommitError::BadRequest { message } => write!(f, "{message}"),
        }
    }
}

pub struct Committed {
    pub version: String,
    pub changed: bool,
    pub backup: Option<PathBuf>,
}

impl ConfigStore {
    pub fn read(&self) -> Result<(String, String)> {
        if self.env_mode {
            let c = std::env::var("SRV_CONF").unwrap_or_default();
            let v = version_of(&c);
            return Ok((c, v));
        }
        let content = fs::read_to_string(&self.path).map_err(|e| anyhow!("读取 {} 失败: {e}", self.path.display()))?;
        let v = version_of(&content);
        Ok((content, v))
    }

    pub fn running_version(&self) -> String {
        self.running_version.lock().unwrap().clone()
    }

    pub fn set_running_version(&self, v: String) {
        *self.running_version.lock().unwrap() = v;
    }

    pub fn writable(&self) -> std::result::Result<(), String> {
        if self.env_mode {
            return Err("云模式下配置来自环境变量 SRV_CONF，无法写回文件".into());
        }
        let meta = fs::metadata(&self.path).map_err(|e| format!("无法读取文件信息: {e}"))?;
        if meta.permissions().readonly() {
            return Err(format!("{} 是只读文件", self.path.display()));
        }
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let probe = dir.join(format!(".ssr-write-probe-{}", std::process::id()));
        match fs::File::create(&probe) {
            Ok(_) => {
                let _ = fs::remove_file(&probe);
                Ok(())
            }
            Err(e) => Err(format!("目录 {} 不可写: {e}", dir.display())),
        }
    }

    /// Apply `edit` to the current file under the store lock. With `base_version`, refuse if the
    /// file changed since then. The result must validate before anything is written; `strict`
    /// also rejects soft problems (missing TLS files, unknown theme) and is used for admin saves.
    /// On success the new config is published to the running server.
    pub fn commit<F>(
        &self,
        base_version: Option<&str>,
        strict: bool,
        edit: F,
    ) -> std::result::Result<Committed, CommitError>
    where
        F: FnOnce(&mut DocumentMut) -> std::result::Result<(), String>,
    {
        let _guard = self.lock.lock().unwrap();
        if let Err(message) = self.writable() {
            return Err(CommitError::Io { message });
        }
        let (content, version) = self.read().map_err(|e| CommitError::Io { message: e.to_string() })?;
        if let Some(base) = base_version {
            if base != version {
                return Err(CommitError::Conflict { current_version: version });
            }
        }
        let mut doc = content.parse::<DocumentMut>().map_err(|e| CommitError::Unparsable {
            errors: vec![toml_edit_error(&content, &e)],
        })?;
        edit(&mut doc).map_err(|message| CommitError::BadRequest { message })?;
        let new_content = doc.to_string();
        if new_content == content {
            return Ok(Committed {
                version,
                changed: false,
                backup: None,
            });
        }
        let cfg = config::parse(&new_content, strict).map_err(|errors| CommitError::Invalid { errors })?;

        let backup = self.backup(&content).map_err(|e| CommitError::Io {
            message: format!("备份失败，未写入: {e}"),
        })?;
        self.atomic_write(&new_content).map_err(|e| CommitError::Io {
            message: format!("写入失败，原文件未改动: {e}"),
        })?;
        let new_version = version_of(&new_content);
        drop(_guard);

        crate::admin::runtime::publish(cfg, &new_version);
        Ok(Committed {
            version: new_version,
            changed: true,
            backup: Some(backup),
        })
    }

    fn backup(&self, content: &str) -> Result<PathBuf> {
        let ts = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
        let name = format!(
            "{}.bak-{ts}",
            self.path.file_name().and_then(|s| s.to_str()).unwrap_or("config.toml")
        );
        let dst = self.path.with_file_name(name);
        write_private(&dst, content.as_bytes())?;
        self.prune_backups();
        Ok(dst)
    }

    fn backup_files(&self) -> Vec<PathBuf> {
        let Some(dir) = self.path.parent() else { return vec![] };
        let prefix = format!(
            "{}.bak-",
            self.path.file_name().and_then(|s| s.to_str()).unwrap_or("config.toml")
        );
        let mut list: Vec<PathBuf> = fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.file_name().and_then(|s| s.to_str()).is_some_and(|n| n.starts_with(&prefix)))
                    .collect()
            })
            .unwrap_or_default();
        list.sort();
        list
    }

    /// Config and backups (which may hold secrets, and for configs migrated from an old version
    /// the plaintext admin password) are for the service account only. Narrow files left
    /// group/world-readable by earlier versions or by a manual copy.
    fn tighten_permissions(&self) {
        let mut fixed = vec![];
        for p in std::iter::once(self.path.clone()).chain(self.backup_files()) {
            if restrict(&p) {
                fixed.push(p.display().to_string());
            }
        }
        if !fixed.is_empty() {
            eprintln!("🔒 已将 {} 个配置/备份文件的权限收紧为 0600: {}", fixed.len(), fixed.join(", "));
        }
    }

    fn prune_backups(&self) {
        let mut list = self.backup_files();
        while list.len() > MAX_BACKUPS {
            let p = list.remove(0);
            let _ = fs::remove_file(p);
        }
    }

    fn atomic_write(&self, content: &str) -> Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let tmp = dir.join(format!(
            ".{}.tmp-{}",
            self.path.file_name().and_then(|s| s.to_str()).unwrap_or("config.toml"),
            std::process::id()
        ));
        let res = (|| -> Result<()> {
            // 0600 from creation; the old file's wider mode is deliberately not copied
            write_private(&tmp, content.as_bytes())?;
            if let Ok(meta) = fs::metadata(&self.path) {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    // keep owner/group when running as root; ignore failures otherwise
                    let _ = std::os::unix::fs::chown(&tmp, Some(meta.uid()), Some(meta.gid()));
                }
            }
            fs::rename(&tmp, &self.path)?;
            if let Ok(d) = fs::File::open(dir) {
                let _ = d.sync_all();
            }
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }

    /// Re-read the file (e.g. after a manual edit) and publish it if valid.
    /// On failure the previous running config stays in effect.
    pub fn reload(&self) -> std::result::Result<String, Vec<LoadError>> {
        let (content, version) = self.read().map_err(|e| {
            vec![LoadError {
                message: e.to_string(),
                line: None,
                column: None,
                field: None,
            }]
        })?;
        let cfg = config::parse(&content, false)?;
        crate::admin::runtime::publish(cfg, &version);
        Ok(version)
    }
}

fn toml_edit_error(content: &str, e: &toml_edit::TomlError) -> LoadError {
    let (line, column) = e.span().map_or((None, None), |s| {
        let before = &content[..s.start.min(content.len())];
        let line = before.matches('\n').count() + 1;
        let col = before.rsplit('\n').next().map_or(0, |x| x.chars().count()) + 1;
        (Some(line), Some(col))
    });
    LoadError {
        message: e.message().to_string(),
        line,
        column,
        field: None,
    }
}

// ---------------------------------------------------------------------------------------------
// JSON -> toml_edit helpers
// ---------------------------------------------------------------------------------------------

pub fn json_to_value(v: &Json) -> std::result::Result<Value, String> {
    Ok(match v {
        Json::Bool(b) => Value::from(*b),
        Json::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::from(i)
            } else if let Some(f) = n.as_f64() {
                Value::from(f)
            } else {
                return Err(format!("数值超出范围: {n}"));
            }
        }
        Json::String(s) => Value::from(s.as_str()),
        Json::Array(a) => {
            let mut arr = Array::new();
            for x in a {
                arr.push(json_to_value(x)?);
            }
            Value::Array(arr)
        }
        Json::Object(o) => {
            let mut t = InlineTable::new();
            for (k, x) in o {
                if x.is_null() {
                    continue;
                }
                t.insert(k, json_to_value(x)?);
            }
            t.fmt();
            Value::InlineTable(t)
        }
        Json::Null => return Err("null 不能写入 TOML".into()),
    })
}

fn same_value(old: &Value, new: &Json) -> bool {
    match (old, new) {
        (Value::String(a), Json::String(b)) => a.value() == b,
        (Value::Integer(a), Json::Number(b)) => b.as_i64() == Some(*a.value()),
        (Value::Float(a), Json::Number(b)) => b.as_f64() == Some(*a.value()),
        (Value::Boolean(a), Json::Bool(b)) => a.value() == b,
        _ => false,
    }
}

/// Set `key` in a table-like container to a JSON value, keeping the existing key's decoration
/// (comments, spacing) and leaving equal values untouched.
fn set_in(parent: &mut dyn TableLike, key: &str, v: &Json) -> std::result::Result<(), String> {
    if v.is_null() {
        parent.remove(key);
        return Ok(());
    }
    match parent.get_mut(key) {
        Some(item) => match item {
            Item::Value(old) => {
                if same_value(old, v) {
                    return Ok(());
                }
                let mut new = json_to_value(v)?;
                *new.decor_mut() = old.decor().clone();
                *old = new;
            }
            Item::Table(t) if v.is_object() => {
                let obj = v.as_object().unwrap();
                let existing: Vec<String> = t.iter().map(|(k, _)| k.to_string()).collect();
                for k in existing {
                    if !obj.contains_key(&k) {
                        t.remove(&k);
                    }
                }
                for (k, x) in obj {
                    set_in(t, k, x)?;
                }
            }
            other => {
                *other = Item::Value(json_to_value(v)?);
            }
        },
        None => {
            parent.insert(key, Item::Value(json_to_value(v)?));
        }
    }
    Ok(())
}

fn child_table<'a>(parent: &'a mut dyn TableLike, key: &str) -> std::result::Result<&'a mut dyn TableLike, String> {
    if parent.get(key).is_none() {
        let mut t = Table::new();
        t.set_implicit(false);
        parent.insert(key, Item::Table(t));
    }
    parent
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| format!("`{key}` 不是表，无法写入其子项"))
}

fn navigate<'a>(doc: &'a mut DocumentMut, path: &[String]) -> std::result::Result<&'a mut dyn TableLike, String> {
    let mut cur: &mut dyn TableLike = doc.as_table_mut();
    for seg in path {
        cur = child_table(cur, seg)?;
    }
    Ok(cur)
}

/// Set a value at a path such as `["tgbot", "enabled"]`. `null` removes the key.
pub fn set_path(doc: &mut DocumentMut, path: &[String], v: &Json) -> std::result::Result<(), String> {
    let (last, parents) = path.split_last().ok_or("空路径")?;
    let parent = navigate(doc, parents)?;
    set_in(parent, last, v)
}

/// Replace an array of tables (inline `[{..}]` or `[[..]]` style, whichever the file uses).
/// Each item may carry `_orig`: the index of the element it came from; that element is reused so
/// its comments and untouched keys (including secrets the UI never received) survive.
/// Within an item, a missing key keeps the original value and `null` deletes it.
pub fn set_table_array(doc: &mut DocumentMut, path: &[String], items: &[Json]) -> std::result::Result<(), String> {
    let (last, parents) = path.split_last().ok_or("空路径")?;
    let parent = navigate(doc, parents)?;

    let fields = |item: &Json| -> std::result::Result<(Option<usize>, Map<String, Json>), String> {
        let mut obj = item.as_object().cloned().ok_or("数组元素必须是对象")?;
        let orig = obj.remove("_orig").and_then(|v| v.as_u64()).map(|v| v as usize);
        Ok((orig, obj))
    };

    match parent.get_mut(last) {
        Some(Item::Value(Value::Array(arr))) => {
            let old: Vec<Value> = arr.iter().cloned().collect();
            let template_decor = old.first().map(|v| v.decor().clone());
            let mut new_arr = arr.clone();
            new_arr.clear();
            for item in items {
                let (orig, obj) = fields(item)?;
                let reused = orig.and_then(|i| old.get(i)).and_then(|v| v.as_inline_table()).cloned();
                let is_new = reused.is_none();
                let mut t = reused.unwrap_or_default();
                for (k, x) in &obj {
                    set_in(&mut t, k, x)?;
                }
                if is_new {
                    t.fmt();
                }
                let mut v = Value::InlineTable(t);
                if is_new {
                    if let Some(d) = &template_decor {
                        v.decor_mut().set_prefix(d.prefix().cloned().unwrap_or_default());
                        v.decor_mut().set_suffix("");
                    }
                }
                new_arr.push_formatted(v);
            }
            *arr = new_arr;
        }
        Some(Item::ArrayOfTables(aot)) => {
            let old: Vec<Table> = aot.iter().cloned().collect();
            let mut new_aot = ArrayOfTables::new();
            for item in items {
                let (orig, obj) = fields(item)?;
                let mut t = orig.and_then(|i| old.get(i)).cloned().unwrap_or_default();
                for (k, x) in &obj {
                    set_in(&mut t, k, x)?;
                }
                new_aot.push(t);
            }
            *aot = new_aot;
        }
        Some(_) => return Err(format!("`{last}` 不是表数组")),
        None => {
            if items.is_empty() {
                return Ok(());
            }
            let mut new_aot = ArrayOfTables::new();
            for item in items {
                let (_, obj) = fields(item)?;
                let mut t = Table::new();
                for (k, x) in &obj {
                    set_in(&mut t, k, x)?;
                }
                new_aot.push(t);
            }
            parent.insert(last, Item::ArrayOfTables(new_aot));
        }
    }
    Ok(())
}

/// Set `key` on the element of the array of tables `array` whose `id_key` equals `id`
/// (inline `[{..}]` or `[[..]]`). Comments and other keys of that element are kept.
pub fn set_in_table_array(
    doc: &mut DocumentMut,
    array: &str,
    id_key: &str,
    id: &str,
    key: &str,
    v: &Json,
) -> std::result::Result<(), String> {
    let matches = |t: &dyn TableLike| t.get(id_key).and_then(|x| x.as_str()) == Some(id);
    match doc.get_mut(array) {
        Some(Item::Value(Value::Array(arr))) => {
            for el in arr.iter_mut() {
                if let Some(t) = el.as_inline_table_mut() {
                    if matches(t) {
                        return set_in(t, key, v);
                    }
                }
            }
        }
        Some(Item::ArrayOfTables(aot)) => {
            for t in aot.iter_mut() {
                if matches(t) {
                    return set_in(t, key, v);
                }
            }
        }
        _ => {}
    }
    Err(format!("`{array}` 中没有 {id_key} = \"{id}\""))
}

/// Read-only view of the file for the admin UI: parsed as data, secrets replaced by markers.
pub fn masked_json(content: &str) -> Result<Json> {
    let t: toml::Table = toml::from_str(content)?;
    let mut v = serde_json::to_value(t)?;
    mask_secrets(&mut v);
    Ok(v)
}

pub const SECRET_PATHS: [&[&str]; 5] = [
    &["admin_pass"],
    &["jwt_secret"],
    &["tgbot", "bot_token"],
    &["wechat", "corp_secret"],
    &["email", "password"],
];
pub const SECRET_ARRAY_FIELDS: [(&[&str], &str); 3] = [
    (&["hosts"], "password"),
    (&["hosts_group"], "password"),
    (&["webhook", "receiver"], "password"),
];

fn secret_marker(v: Option<&Json>) -> Json {
    let set = v.is_some_and(|x| !x.as_str().is_some_and(str::is_empty) && !x.is_null());
    serde_json::json!({ "__secret": true, "set": set })
}

fn get_mut_path<'a>(v: &'a mut Json, path: &[&str]) -> Option<&'a mut Json> {
    let mut cur = v;
    for p in path {
        cur = cur.get_mut(*p)?;
    }
    Some(cur)
}

pub fn mask_secrets(v: &mut Json) {
    for path in SECRET_PATHS {
        let (last, parents) = path.split_last().unwrap();
        if let Some(Json::Object(o)) = get_mut_path(v, parents) {
            if o.contains_key(*last) {
                let m = secret_marker(o.get(*last));
                o.insert((*last).to_string(), m);
            }
        }
    }
    for (path, field) in SECRET_ARRAY_FIELDS {
        if let Some(Json::Array(a)) = get_mut_path(v, path) {
            for el in a {
                if let Json::Object(o) = el {
                    let m = secret_marker(o.get(field));
                    o.insert(field.to_string(), m);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(s: &str) -> Vec<String> {
        s.split('.').map(String::from).collect()
    }

    #[test]
    fn keeps_comments_and_unknown_keys() {
        let src = "# top comment\nhttp_addr = \"0.0.0.0:8080\" # listen\nunknown_key = 1\n\n[tgbot]\n# tg\nenabled = false\ntitle = \"x\"\n";
        let mut doc: DocumentMut = src.parse().unwrap();
        set_path(&mut doc, &p("tgbot.enabled"), &json!(true)).unwrap();
        set_path(&mut doc, &p("http_addr"), &json!("0.0.0.0:9090")).unwrap();
        let out = doc.to_string();
        assert!(out.contains("# top comment"));
        assert!(out.contains("http_addr = \"0.0.0.0:9090\" # listen"));
        assert!(out.contains("unknown_key = 1"));
        assert!(out.contains("# tg\nenabled = true"));
        assert!(out.contains("title = \"x\""));
    }

    #[test]
    fn inline_array_edit_reuses_elements() {
        let src = "hosts = [\n  # first\n  {name = \"h1\", password = \"p1\", alias = \"a\"},\n  {name = \"h2\", password = \"p2\"},\n]\n";
        let mut doc: DocumentMut = src.parse().unwrap();
        let items = vec![
            json!({"_orig": 1, "alias": "B"}),
            json!({"_orig": 0}),
            json!({"name": "h3", "password": "p3"}),
        ];
        set_table_array(&mut doc, &p("hosts"), &items).unwrap();
        let out = doc.to_string();
        let v: toml::Table = toml::from_str(&out).unwrap();
        let hosts = v["hosts"].as_array().unwrap();
        assert_eq!(hosts[0]["name"].as_str(), Some("h2"));
        assert_eq!(hosts[0]["password"].as_str(), Some("p2"));
        assert_eq!(hosts[0]["alias"].as_str(), Some("B"));
        assert_eq!(hosts[1]["name"].as_str(), Some("h1"));
        assert_eq!(hosts[2]["name"].as_str(), Some("h3"));
        assert!(out.contains("# first"));
    }

    #[test]
    fn aot_edit_and_multiline() {
        let src = "[webhook]\nenabled = false\n  [[webhook.receiver]] # generic\n  enabled = false\n  url = \"http://a\"\n  headers = { content-type = \"application/json\" }\n  password = \"secret\"\n  timeout = 5\n  script = \"\"\"\nline1\nline2\n\"\"\"\n";
        let mut doc: DocumentMut = src.parse().unwrap();
        let items = vec![
            json!({"_orig": 0, "enabled": true, "headers": {"content-type": "text/plain", "x": "y"}}),
            json!({"enabled": false, "url": "http://b", "timeout": 3, "script": "a\nb\n", "headers": {}}),
        ];
        set_table_array(&mut doc, &p("webhook.receiver"), &items).unwrap();
        let out = doc.to_string();
        let v: toml::Table = toml::from_str(&out).unwrap();
        let r = v["webhook"]["receiver"].as_array().unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["password"].as_str(), Some("secret"));
        assert_eq!(r[0]["script"].as_str(), Some("line1\nline2\n"));
        assert_eq!(r[0]["headers"]["x"].as_str(), Some("y"));
        assert_eq!(r[1]["script"].as_str(), Some("a\nb\n"));
        assert!(out.contains("# generic"));
    }

    #[test]
    fn set_field_in_table_array() {
        let mut doc: DocumentMut = "hosts_group = [\n  {gid = \"a\", password = \"x\"}, # keep\n  {gid = \"b\", password = \"y\"},\n]\n".parse().unwrap();
        set_in_table_array(&mut doc, "hosts_group", "gid", "b", "password", &json!("z")).unwrap();
        let s = doc.to_string();
        assert!(s.contains("password = \"x\"}, # keep") && s.contains("password = \"z\""), "{s}");
        assert!(set_in_table_array(&mut doc, "hosts_group", "gid", "c", "password", &json!("z")).is_err());
        let mut doc: DocumentMut = "[[hosts_group]]\ngid = \"a\"\npassword = \"x\"\n".parse().unwrap();
        set_in_table_array(&mut doc, "hosts_group", "gid", "a", "password", &json!("n")).unwrap();
        assert!(doc.to_string().contains("password = \"n\""));
    }

    #[test]
    fn masks_secrets() {
        let mut v = json!({"admin_pass": "x", "jwt_secret": "", "hosts": [{"name": "h", "password": "p"}]});
        mask_secrets(&mut v);
        assert_eq!(v["admin_pass"]["set"], json!(true));
        assert_eq!(v["jwt_secret"]["set"], json!(false));
        assert_eq!(v["hosts"][0]["password"]["__secret"], json!(true));
    }
}
