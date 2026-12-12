use anyhow::Result;
use minijinja::{value::Value, Environment};
use once_cell::sync::Lazy;
use std::sync::Mutex;

pub static JINJA_ENV: Lazy<Mutex<Environment>> = Lazy::new(|| Mutex::new(Environment::new()));

// Modified in this fork: a template that does not compile is logged (and rejected when the
// config is saved, see config::validate) instead of panicking.
pub fn add_template(kind: &str, tag: &str, tpl: String) {
    let name = format!("{kind}.{tag}");
    if let Ok(mut env) = JINJA_ENV.lock() {
        if let Err(e) = env.add_template_owned(name.clone(), tpl) {
            error!("template `{name}` is invalid, ignored: {e}");
            env.remove_template(&name);
        }
    }
}

/// Compile check used when the config is loaded.
pub fn check_template(tpl: &str) -> std::result::Result<(), String> {
    Environment::new().template_from_str(tpl).map(|_| ()).map_err(|e| {
        let line = e.line().map(|l| format!("第 {l} 行：")).unwrap_or_default();
        format!("{line}{}", e.detail().unwrap_or(&e.to_string()))
    })
}

pub fn render_template<'a>(kind: &'a str, tag: &'a str, ctx: Value, trim: bool) -> Result<String> {
    let name = format!("{kind}.{tag}");
    Ok(JINJA_ENV
        .lock().map_or_else(|err| {
            error!("render_template err => {err:?}");
            Ok(String::new())
        }, |e| {
            e.get_template(name.as_str()).map(|tmpl| {
                tmpl.render(ctx).map_or_else(|err| {
                        error!("tmpl.render err => {err:?}");
                        String::new()
                    }, |content| {
                        if trim {
                            return content
                                .split('\n')
                                .map(str::trim)
                                .filter(|&t| !t.is_empty())
                                .collect::<Vec<&str>>()
                                .join("\n");
                        }
                        content
                    })
            })
        })?)
}
