use chrono::Utc;
use std::process::Command;

fn commit_hash() -> Option<String> {
    Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|hash| hash.trim().into())
}

fn rustc_version() -> Option<String> {
    Command::new("rustc")
        .args(["--version"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|s| {
            s.split_whitespace()
                .enumerate()
                .filter(|&(idx, _)| idx < 2)
                .map(|(_, s)| s)
                .collect::<Vec<&str>>()
                .join(" ")
        })
}

// Modified in this fork: the version string carries the commit time instead of the build
// time (reproducible builds), and the script reruns when HEAD moves.
fn commit_time() -> Option<String> {
    Command::new("git")
        .args(["log", "-1", "--format=%cd", "--date=format-local:%Y-%m-%d %H:%M:%S UTC"])
        .env("TZ", "UTC")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/logs/HEAD");
    println!("cargo:rerun-if-changed=build.rs");
    // web/ is embedded with rust-embed: re-embed when any page, theme or script changes
    println!("cargo:rerun-if-changed=../web");
    let mut app_version = String::from(env!("CARGO_PKG_VERSION"));
    if let Some(commit_hash) = commit_hash() {
        app_version = format!(
            "v{} ({}, {}, {}, {})",
            app_version,
            commit_hash,
            commit_time().unwrap_or_else(|| Utc::now().format("%Y-%m-%d %H:%M:%S %Z").to_string()),
            rustc_version().unwrap(),
            std::env::var("TARGET").unwrap(),
        );
    }
    println!("cargo:rustc-env=APP_VERSION={app_version}");
}
