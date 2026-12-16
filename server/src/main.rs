// Modified in this fork: admin backend (/admin), hot config reload, install endpoints,
// theme selection; admin password is no longer printed at startup.
#![deny(warnings)]
// #![allow(unused)]
#[macro_use]
extern crate log;
extern crate pretty_env_logger;
#[macro_use]
extern crate prettytable;

use clap::Parser;
use once_cell::sync::OnceCell;
use std::process;
use std::thread;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::signal;

use axum::{
    http::{Method, Uri},
    response::IntoResponse,
    routing::{get, post},
    Router,
};
use std::net::SocketAddr;
use tower_http::cors::{Any, CorsLayer};

mod admin;
mod assets;
mod auth;
mod config;
mod grpc;
mod http;
mod jinja;
mod jwt;
mod notifier;
mod payload;
mod stats;

static G_CONFIG: crate::config::ConfigCell = crate::config::ConfigCell::new();
static G_STATS_MGR: OnceCell<crate::stats::StatsMgr> = OnceCell::new();

#[derive(Parser, Debug)]
#[command(author, version = env!("APP_VERSION"), about, long_about = None)]
struct Args {
    #[arg(short, long, default_value = "config.toml")]
    config: String,
    #[arg(short = 't', long, help = "config test, default:false")]
    config_test: bool,
    #[arg(long = "notify-test", help = "notify test, default:false")]
    notify_test: bool,
    #[arg(long = "cloud", help = "cloud mode, load cfg from env var: SRV_CONF")]
    cloud: bool,
    #[arg(
        long = "admin-passwd",
        help = "set the admin password (read from stdin) in the config file and exit"
    )]
    admin_passwd: bool,
    #[arg(long = "admin-user", help = "with --admin-passwd: also set the admin user name")]
    admin_user: Option<String>,
    #[arg(long = "dist-dir", help = "client packages served at /dl/ (default: <config dir>/dist)")]
    dist_dir: Option<String>,
}

fn create_app_router() -> Router {
    let cors_layer = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST])
        .allow_origin(Any);

    let public = Router::new()
        .route("/report", post(http::report))
        .route("/json/stats.json", get(http::get_stats_json)) // 兼容就旧主题
        .route("/themes/{theme}/json/stats.json", get(http::get_stats_json))
        .route("/api/admin/authorize", post(jwt::authorize))
        .route("/api/admin/{path}", get(http::admin_api)) // stats.json || config.json
        .route("/detail", get(http::get_detail))
        .route("/map", get(http::get_map))
        .route("/i", get(admin::install::init_client))
        .route("/i/check", get(admin::install::check))
        .route("/i/ping", get(admin::install::ping))
        .route("/dl/{file}", get(admin::install::download))
        .route("/", get(assets::index_handler))
        .layer(cors_layer);

    // same-origin only: no CORS layer
    let admin_api = Router::new()
        .route("/admin/api/login", post(admin::api::login))
        .route("/admin/api/logout", post(admin::api::logout))
        .route("/admin/api/session", get(admin::api::session_info))
        .route("/admin/api/password", post(admin::api::change_password))
        .route("/admin/api/secret/rotate", post(admin::api::rotate_secret))
        .route("/admin/api/config", get(admin::api::get_config).post(admin::api::save_config))
        .route("/admin/api/config/reload", post(admin::api::reload_config))
        .route("/admin/api/addr", get(admin::api::get_addr).post(admin::api::save_addr))
        .route("/admin/api/addr/probe", post(admin::api::probe_addr))
        .route("/admin/api/nodes", get(admin::api::list_nodes))
        .route("/admin/api/node", post(admin::api::save_node))
        .route("/admin/api/node/forget", post(admin::api::forget_node))
        .route("/admin/api/nodes/reorder", post(admin::api::reorder_nodes))
        .route("/admin/api/group", post(admin::api::save_group))
        .route("/admin/api/group/delete", post(admin::api::delete_group))
        .route("/admin/api/install", get(admin::api::install_info))
        .route("/admin/api/install/rotate", post(admin::api::rotate_group_key))
        .route("/admin/api/notify/test", post(admin::api::notify_test))
        .route("/admin", get(assets::admin_index_handler))
        .route("/admin/", get(assets::admin_index_handler));

    public.merge(admin_api).fallback(fallback)
}

async fn fallback(uri: Uri, headers: axum::http::HeaderMap) -> impl IntoResponse {
    assets::static_handler_cond(&uri, &headers)
}

/// Waits for Ctrl-C or SIGTERM to initiate graceful shutdown.
#[allow(clippy::missing_panics_doc)]
pub async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c().await.expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }

    println!("signal received, starting graceful shutdown");
}

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    pretty_env_logger::init();
    let args = Args::parse();

    eprintln!("✨ {} {}", env!("CARGO_BIN_NAME"), env!("APP_VERSION"));

    // config test
    if args.config_test {
        if let Err(e) = config::test_from_file(&args.config) {
            eprintln!("❌ {e}");
            process::exit(1);
        }
        eprintln!("✨ the conf file {} syntax is ok", &args.config);
        eprintln!("✨ the conf file {} test is successful", &args.config);
        process::exit(0);
    }

    // config load
    let loaded = if args.cloud {
        // export SRV_CONF=$(cat config.toml)
        eprintln!("✨ run in cloud mode, load config from env");
        config::from_env()
    } else {
        eprintln!("✨ run in normal mode, load conf from local file `{}", &args.config);
        config::from_file(&args.config)
    };
    let (content, cfg) = match loaded {
        Ok(v) => v,
        Err(e) => {
            eprintln!("❌ can't parse config: {e}");
            process::exit(1);
        }
    };
    for w in &cfg.warnings {
        eprintln!("⚠️  {w}");
    }
    admin::store::init(&args.config, args.cloud, &content);

    if args.admin_passwd {
        G_CONFIG.set(cfg);
        if let Err(e) = admin::cli_set_password(args.admin_user.clone()) {
            eprintln!("❌ {e}");
            process::exit(1);
        }
        process::exit(0);
    }

    admin::runtime::init_boot(&cfg);
    *notifier::NOTIFIER_HANDLE.lock().unwrap() = Some(Handle::current());
    admin::runtime::publish(cfg, &admin::store::version_of(&content));
    admin::bootstrap();

    // `systemctl reload stat_server` (SIGHUP) re-reads config.toml, like the reload button in
    // the admin panel. An invalid file is rejected and the running config is kept.
    #[cfg(unix)]
    tokio::spawn(async {
        let Ok(mut hup) = signal::unix::signal(signal::unix::SignalKind::hangup()) else {
            return;
        };
        while hup.recv().await.is_some() {
            match admin::store::store().reload() {
                Ok(v) => {
                    admin::bootstrap();
                    info!("SIGHUP: config reloaded, version {v}");
                }
                Err(e) => error!("SIGHUP: config not reloaded, keeping the running one: {}", config::errors_to_string(&e)),
            }
        }
    });
    admin::nodes::init(admin::data_path("nodes_state.json"));
    admin::install::init_dist_dir(
        args.dist_dir
            .as_ref()
            .map_or_else(|| admin::data_path("dist"), std::path::PathBuf::from),
    );
    eprintln!("✨ admin_user: {}", G_CONFIG.get().unwrap().admin_user.as_deref().unwrap_or_default());

    // init tpl
    http::init_jinja_tpl().unwrap();

    let notifies = admin::runtime::notifiers();

    // notify test
    if args.notify_test {
        for notifier in &*notifies.lock().unwrap() {
            eprintln!("send test message to {}", notifier.kind());
            notifier.notify_test().unwrap();
        }
        thread::sleep(Duration::from_millis(7000)); // TODO: wait
        eprintln!("Please check for notifications");
        process::exit(0);
    }

    // init mgr
    let mut mgr = crate::stats::StatsMgr::new();
    mgr.init(notifies)?;
    if G_STATS_MGR.set(mgr).is_err() {
        error!("can't set G_STATS_MGR");
        process::exit(1);
    }

    let cfg = G_CONFIG.get().unwrap();
    // serv grpc
    tokio::spawn(async move {
        if let Err(e) = grpc::serv_grpc(cfg).await {
            eprintln!("❌ grpc server error: {e}");
        }
    });

    let http_addr = cfg.http_addr.clone();
    eprintln!("🚀 listening on http://{http_addr}");
    eprintln!("🚀 admin panel: http://{http_addr}/admin");

    let listener = TcpListener::bind(&http_addr).await.unwrap();
    axum::serve(
        listener,
        create_app_router().into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .unwrap();

    Ok(())
}
