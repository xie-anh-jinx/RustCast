use rustcast_autodj::LiquidsoapConfig;
use rustcast_core::StationConfig;
use rustcast_server::state::AppState;
use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let bind_addr: SocketAddr = env::var("RUSTCAST_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8000".to_string())
        .parse()
        .expect("invalid RUSTCAST_BIND address");

    let mut station = StationConfig::default_station();
    if let Ok(media_dir) = env::var("RUSTCAST_MEDIA_DIR") {
        station.media_dir = media_dir;
    }
    if let Ok(source_pass) = env::var("RUSTCAST_SOURCE_PASSWORD") {
        station.source_password = source_pass;
    }

    let liq_cfg = LiquidsoapConfig {
        binary_path: env::var("RUSTCAST_LIQUIDSOAP_BIN").unwrap_or_else(|_| "liquidsoap".into()),
        rustcast_host: "127.0.0.1".to_string(),
        rustcast_port: bind_addr.port(),
        data_dir: PathBuf::from(
            env::var("RUSTCAST_DATA_DIR").unwrap_or_else(|_| "data/stations".into()),
        ),
    };

    let auto_start = env::var("RUSTCAST_AUTO_START")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let state = AppState::new(vec![station.clone()], liq_cfg);

    if auto_start {
        if let Some(engine) = state.engine(&station.shortcode) {
            if let Err(err) = engine.start().await {
                warn!(error = %err, "auto-start Liquidsoap failed; server will continue running");
            }
        }
    }

    let app = rustcast_server::build_router(state);
    let listener = TcpListener::bind(bind_addr)
        .await
        .expect("failed to bind TCP listener");

    info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %bind_addr,
        mount = %station.mount_path,
        "RustCast server listening"
    );

    axum::serve(listener, app)
        .await
        .expect("RustCast server exited unexpectedly");
}
