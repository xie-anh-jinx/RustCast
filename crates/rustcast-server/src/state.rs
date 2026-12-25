//! Shared application state for RustCast server (PostgreSQL + dynamic mounts + pluggable AudioEngine).

use crate::rtmp_ingest::RtmpIngestManager;
use crate::tips::TipHub;
use crate::visual_autodj::VisualAutoDjManager;
use rustcast_autodj::{AudioEngine, LiquidsoapConfig, LiquidsoapEngine, NativePassthroughEngine};
use rustcast_core::StationConfig;
use rustcast_db::Database;
use rustcast_stream::{MountHub, MountState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Selectable AutoDJ engine backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Liquidsoap,
    Native,
}

impl EngineKind {
    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "native" | "native_passthrough" | "rust" => Self::Native,
            _ => Self::Liquidsoap,
        }
    }
}

/// Runtime status of an active browser video simulcast session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoLiveStatus {
    pub is_live: bool,
    pub dj: String,
    pub hls_url: Option<String>,
    pub rtmp_targets: Vec<String>,
    pub started_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone)]
pub struct AppState {
    pub db: Option<Database>,
    pub hub: MountHub,
    pub engines: Arc<RwLock<HashMap<String, Arc<dyn AudioEngine>>>>,
    pub liq_cfg: LiquidsoapConfig,
    pub default_engine: EngineKind,
    pub jwt_secret: String,
    pub require_auth: bool,
    pub http_client: reqwest::Client,
    pub video_live: Arc<RwLock<HashMap<String, VideoLiveStatus>>>,
    pub visual_autodj: VisualAutoDjManager,
    pub rtmp_ingest: RtmpIngestManager,
    pub tip_hub: TipHub,
}

impl AppState {
    pub fn new(
        db: Option<Database>,
        stations: Vec<StationConfig>,
        liq_cfg: LiquidsoapConfig,
        default_engine: EngineKind,
        jwt_secret: String,
        require_auth: bool,
    ) -> Self {
        let hub = MountHub::new(stations);
        let mut engines: HashMap<String, Arc<dyn AudioEngine>> = HashMap::new();
        for mount in hub.mounts() {
            let engine = build_engine(default_engine, &mount, &liq_cfg);
            engines.insert(mount.station.shortcode.clone(), engine);
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .expect("failed to build HTTP client");

        Self {
            db,
            hub,
            engines: Arc::new(RwLock::new(engines)),
            liq_cfg,
            default_engine,
            jwt_secret,
            require_auth,
            http_client,
            video_live: Arc::new(RwLock::new(HashMap::new())),
            visual_autodj: VisualAutoDjManager::new(),
            rtmp_ingest: RtmpIngestManager::new(),
            tip_hub: TipHub::new(),
        }
    }

    /// Dynamically registers a newly created station in the mount hub and engine map.
    pub fn register_station(&self, station: StationConfig) {
        let mount = self.hub.add_station(station);
        let engine = build_engine(self.default_engine, &mount, &self.liq_cfg);
        self.engines
            .write()
            .expect("engines lock poisoned")
            .insert(mount.station.shortcode.clone(), engine);
    }

    /// Switches a station's audio engine backend at runtime (stops the previous engine first).
    pub async fn switch_engine(
        &self,
        shortcode: &str,
        kind: EngineKind,
    ) -> Option<Arc<dyn AudioEngine>> {
        let mount = self.hub.by_shortcode(shortcode)?;
        let previous = self
            .engines
            .read()
            .expect("engines lock poisoned")
            .get(shortcode)
            .cloned();
        if let Some(prev) = previous {
            let _ = prev.stop().await;
        }

        let next = build_engine(kind, &mount, &self.liq_cfg);
        self.engines
            .write()
            .expect("engines lock poisoned")
            .insert(shortcode.to_string(), Arc::clone(&next));
        Some(next)
    }

    /// Removes a station from both the mount hub and engine registry.
    pub async fn unregister_station(&self, shortcode: &str) {
        let engine = self
            .engines
            .write()
            .expect("engines lock poisoned")
            .remove(shortcode);
        if let Some(eng) = engine {
            let _ = eng.stop().await;
        }
        self.hub.remove_station(shortcode);
    }

    pub fn engine(&self, shortcode: &str) -> Option<Arc<dyn AudioEngine>> {
        self.engines
            .read()
            .expect("engines lock poisoned")
            .get(shortcode)
            .cloned()
    }

    /// Gracefully stops all active audio engines (Liquidsoap child processes & Native tasks).
    pub async fn stop_all_engines(&self) {
        let all: Vec<Arc<dyn AudioEngine>> = self
            .engines
            .read()
            .expect("engines lock poisoned")
            .values()
            .cloned()
            .collect();
        for eng in all {
            let _ = eng.stop().await;
        }
        self.visual_autodj.stop_all().await;
        self.rtmp_ingest.stop_all().await;
    }
}

fn build_engine(
    kind: EngineKind,
    mount: &Arc<MountState>,
    liq_cfg: &LiquidsoapConfig,
) -> Arc<dyn AudioEngine> {
    match kind {
        EngineKind::Liquidsoap => Arc::new(LiquidsoapEngine::new(
            mount.station.clone(),
            liq_cfg.clone(),
        )),
        EngineKind::Native => Arc::new(NativePassthroughEngine::new(
            mount.station.clone(),
            Arc::clone(mount),
        )),
    }
}
