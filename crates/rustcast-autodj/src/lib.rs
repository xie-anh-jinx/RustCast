//! Pluggable AutoDJ engine abstractions and Liquidsoap integration for RustCast.

pub mod liquidsoap;
pub mod native;

use async_trait::async_trait;
use rustcast_core::{EngineStatus, RustCastError, Track};
use std::collections::VecDeque;

pub use liquidsoap::{
    render_advanced_liquidsoap_script, render_liquidsoap_script, render_m3u_playlist,
    write_m3u_playlist, LiquidsoapConfig, LiquidsoapEngine,
};
pub use native::{strip_id3v1_trailer, strip_id3v2_header, NativePassthroughEngine};

/// Pluggable audio engine backend trait.
///
/// Option 2 uses [`LiquidsoapEngine`] as the primary AutoDJ & DSP backend,
/// while keeping this trait clean so a native Rust mixer/passthrough engine
/// can be added later without changing the server or streaming layer.
#[async_trait]
pub trait AudioEngine: Send + Sync {
    fn name(&self) -> &'static str;
    async fn status(&self) -> EngineStatus;
    async fn start(&self) -> Result<EngineStatus, RustCastError>;
    /// Starts the engine using an optional pre-rendered configuration script (e.g. from PostgreSQL).
    async fn start_with_script(&self, _script: Option<String>) -> Result<EngineStatus, RustCastError> {
        self.start().await
    }
    async fn stop(&self) -> Result<(), RustCastError>;
    async fn skip(&self) -> Result<(), RustCastError>;
    /// Pushes a listener-requested audio file path to the engine's priority request queue.
    async fn enqueue_request(&self, file_path: &str) -> Result<(), RustCastError>;
    fn render_config(&self) -> String;
}

/// Simple in-memory FIFO AutoDJ queue helper.
#[derive(Debug, Default)]
pub struct AutoDjQueue {
    tracks: VecDeque<Track>,
}

impl AutoDjQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, track: Track) {
        self.tracks.push_back(track);
    }

    pub fn next_track(&mut self) -> Option<Track> {
        self.tracks.pop_front()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_returns_tracks_in_order() {
        let mut queue = AutoDjQueue::new();
        queue.enqueue(Track {
            id: 1,
            station_id: 1,
            title: "First".into(),
            artist: "Artist A".into(),
            album: None,
            file_path: "first.mp3".into(),
            duration_secs: 180,
            is_independent: false,
            artist_tipping_enabled: false,
            artist_wallet_address: None,
            artist_payout_info: None,
        });
        queue.enqueue(Track {
            id: 2,
            station_id: 1,
            title: "Second".into(),
            artist: "Artist B".into(),
            album: None,
            file_path: "second.mp3".into(),
            duration_secs: 200,
            is_independent: false,
            artist_tipping_enabled: false,
            artist_wallet_address: None,
            artist_payout_info: None,
        });

        assert_eq!(queue.len(), 2);
        assert_eq!(queue.next_track().unwrap().id, 1);
        assert_eq!(queue.next_track().unwrap().id, 2);
        assert!(queue.is_empty());
    }
}
