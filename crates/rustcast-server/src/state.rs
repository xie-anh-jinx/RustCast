//! Shared application state for RustCast server (PostgreSQL + dynamic mounts + Liquidsoap).

use rustcast_autodj::{AudioEngine, LiquidsoapConfig, LiquidsoapEngine};
use rustcast_core::StationConfig;
use rustcast_db::Database;
use rustcast_stream::MountHub;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Clone)]
pub struct AppState {
    pub db: Option<Database>,
    pub hub: MountHub,
    pub engines: Arc<RwLock<HashMap<String, Arc<dyn AudioEngine>>>>,
    pub liq_cfg: LiquidsoapConfig,
}

impl AppState {
    pub fn new(
        db: Option<Database>,
        stations: Vec<StationConfig>,
        liq_cfg: LiquidsoapConfig,
    ) -> Self {
        let mut engines: HashMap<String, Arc<dyn AudioEngine>> = HashMap::new();
        for station in &stations {
            let engine = LiquidsoapEngine::new(station.clone(), liq_cfg.clone());
            engines.insert(station.shortcode.clone(), Arc::new(engine));
        }

        Self {
            db,
            hub: MountHub::new(stations),
            engines: Arc::new(RwLock::new(engines)),
            liq_cfg,
        }
    }

    /// Dynamically registers a newly created station in the mount hub and engine map.
    pub fn register_station(&self, station: StationConfig) {
        let engine = Arc::new(LiquidsoapEngine::new(station.clone(), self.liq_cfg.clone()));
        self.engines
            .write()
            .expect("engines lock poisoned")
            .insert(station.shortcode.clone(), engine);
        self.hub.add_station(station);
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
}
