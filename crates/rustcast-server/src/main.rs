use rustcast_autodj::LiquidsoapConfig;
use rustcast_core::StationConfig;
use rustcast_db::Database;
use rustcast_server::state::{AppState, EngineKind};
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

    let jwt_secret = env::var("RUSTCAST_JWT_SECRET")
        .unwrap_or_else(|_| "change-me-in-production-rustcast-jwt-secret".to_string());

    let mut fallback_station = StationConfig::default_station();
    if let Ok(media_dir) = env::var("RUSTCAST_MEDIA_DIR") {
        fallback_station.media_dir = media_dir;
    }
    if let Ok(source_pass) = env::var("RUSTCAST_SOURCE_PASSWORD") {
        fallback_station.source_password = source_pass;
    }

    let enable_hls = env::var("RUSTCAST_ENABLE_HLS")
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
        .unwrap_or(true);

    let liq_cfg = LiquidsoapConfig {
        binary_path: env::var("RUSTCAST_LIQUIDSOAP_BIN").unwrap_or_else(|_| "liquidsoap".into()),
        rustcast_host: "127.0.0.1".to_string(),
        rustcast_port: bind_addr.port(),
        data_dir: PathBuf::from(
            env::var("RUSTCAST_DATA_DIR").unwrap_or_else(|_| "data/stations".into()),
        ),
        enable_hls,
    };

    let (db, stations) = match env::var("DATABASE_URL") {
        Ok(database_url) if !database_url.trim().is_empty() => {
            info!("connecting to PostgreSQL...");
            let db = Database::connect_and_migrate(&database_url)
                .await
                .expect("failed to connect to PostgreSQL and run migrations");
            let stations = db
                .ensure_default_station(&fallback_station)
                .await
                .expect("failed to load stations from PostgreSQL");
            info!(count = stations.len(), "loaded stations from PostgreSQL");
            (Some(db), stations)
        }
        _ => {
            warn!(
                "DATABASE_URL is not set; running in ephemeral in-memory mode. Set DATABASE_URL=postgres://... for PostgreSQL persistence."
            );
            (None, vec![fallback_station])
        }
    };

    let default_engine = env::var("RUSTCAST_AUDIO_ENGINE")
        .map(|v| EngineKind::from_str_lossy(&v))
        .unwrap_or(EngineKind::Liquidsoap);

    let require_auth = env::var("RUSTCAST_REQUIRE_AUTH")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let auto_start = env::var("RUSTCAST_AUTO_START")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let state = AppState::new(
        db.clone(),
        stations.clone(),
        liq_cfg,
        default_engine,
        jwt_secret,
        require_auth,
    );

    // Register any additional multi-mount points stored in PostgreSQL
    if let Some(database) = &db {
        for station in &stations {
            if let Ok(extra_mounts) = database.list_mounts(station.id).await {
                for m in extra_mounts {
                    if m.mount_path != station.mount_path {
                        state.hub.add_extra_mount(
                            station,
                            m.mount_path,
                            m.format,
                            m.bitrate_kbps,
                        );
                    }
                }
            }
        }
    }

    if auto_start {
        for station in &stations {
            if let Some(engine) = state.engine(&station.shortcode) {
                if let Err(err) = engine.start().await {
                    warn!(
                        station = %station.shortcode,
                        error = %err,
                        "auto-start Liquidsoap failed; server will continue running"
                    );
                }
            }
        }
    }

    let app = rustcast_server::build_router(state.clone());
    let listener = TcpListener::bind(bind_addr)
        .await
        .expect("failed to bind TCP listener");

    info!(
        version = env!("CARGO_PKG_VERSION"),
        addr = %bind_addr,
        station_count = stations.len(),
        "RustCast server listening"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("RustCast server exited unexpectedly");

    info!("shutting down all audio engines...");
    state.stop_all_engines().await;
    info!("RustCast shutdown complete");
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
