//! Phase 12: Prometheus `/metrics` text exposition exporter (Grafana-ready, zero InfluxDB overhead).

use crate::state::AppState;
use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use rustcast_core::EngineStatus;

fn escape_label(val: &str) -> String {
    val.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Renders Prometheus text format metrics for all active RustCast stations, mounts, and audio engines.
pub async fn prometheus_metrics(State(state): State<AppState>) -> impl IntoResponse {
    let mounts = state.hub.mounts();
    let mut out = String::with_capacity(1024);

    out.push_str("# HELP rustcast_stations_total Total number of active streaming mounts.\n");
    out.push_str("# TYPE rustcast_stations_total gauge\n");
    out.push_str(&format!("rustcast_stations_total {}\n", mounts.len()));

    out.push_str("# HELP rustcast_active_listeners Current listeners connected per station mount.\n");
    out.push_str("# TYPE rustcast_active_listeners gauge\n");
    let mut total_listeners: usize = 0;
    for m in &mounts {
        let count = m.listener_count();
        total_listeners += count;
        out.push_str(&format!(
            "rustcast_active_listeners{{station=\"{}\",mount=\"{}\"}} {}\n",
            escape_label(&m.station.shortcode),
            escape_label(&m.station.mount_path),
            count
        ));
    }

    out.push_str("# HELP rustcast_active_listeners_total Total listeners across all stations.\n");
    out.push_str("# TYPE rustcast_active_listeners_total gauge\n");
    out.push_str(&format!(
        "rustcast_active_listeners_total {total_listeners}\n"
    ));

    out.push_str("# HELP rustcast_station_online Whether a station mount source is online (1) or offline (0).\n");
    out.push_str("# TYPE rustcast_station_online gauge\n");
    for m in &mounts {
        let online = if m.is_online() { 1 } else { 0 };
        out.push_str(&format!(
            "rustcast_station_online{{station=\"{}\",mount=\"{}\"}} {}\n",
            escape_label(&m.station.shortcode),
            escape_label(&m.station.mount_path),
            online
        ));
    }

    out.push_str("# HELP rustcast_station_live Whether a Live DJ is currently broadcasting (1) or not (0).\n");
    out.push_str("# TYPE rustcast_station_live gauge\n");
    for m in &mounts {
        let live = if m.now_playing().is_live { 1 } else { 0 };
        out.push_str(&format!(
            "rustcast_station_live{{station=\"{}\"}} {}\n",
            escape_label(&m.station.shortcode),
            live
        ));
    }

    out.push_str("# HELP rustcast_engine_running Whether the station audio engine is running (1) or stopped (0).\n");
    out.push_str("# TYPE rustcast_engine_running gauge\n");
    for m in &mounts {
        if let Some(eng) = state.engine(&m.station.shortcode) {
            let running = matches!(eng.status().await, EngineStatus::Running { .. });
            out.push_str(&format!(
                "rustcast_engine_running{{station=\"{}\",engine=\"{}\"}} {}\n",
                escape_label(&m.station.shortcode),
                escape_label(eng.name()),
                if running { 1 } else { 0 }
            ));
        }
    }

    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        out,
    )
}
