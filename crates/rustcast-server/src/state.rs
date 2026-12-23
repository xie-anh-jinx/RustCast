//! Shared application state for RustCast server.

use rustcast_autodj::{AudioEngine, LiquidsoapConfig, LiquidsoapEngine};
use rustcast_core::StationConfig;
use rustcast_stream::MountHub;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub hub: MountHub,
    pub engines: Arc<HashMap<String, Arc<dyn AudioEngine>>>,
}

impl AppState {
    pub fn new(stations: Vec<StationConfig>, liq_cfg: LiquidsoapConfig) -> Self {
        let mut engines: HashMap<String, Arc<dyn AudioEngine>> = HashMap::new();
        for station in &stations {
            let engine = LiquidsoapEngine::new(station.clone(), liq_cfg.clone());
            engines.insert(station.shortcode.clone(), Arc::new(engine));
        }

        Self {
            hub: MountHub::new(stations),
            engines: Arc::new(engines),
        }
    }

    pub fn engine(&self, shortcode: &str) -> Option<Arc<dyn AudioEngine>> {
        self.engines.get(shortcode).cloned()
    }
}
