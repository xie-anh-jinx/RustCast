//! Zero-copy broadcast mount hub for Icecast-compatible ingest and listener fan-out.

use bytes::Bytes;
use chrono::Utc;
use rustcast_core::{NowPlaying, StationConfig};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

/// Capacity of the in-memory audio chunk ring buffer per mount.
const AUDIO_BROADCAST_CAPACITY: usize = 128;
/// Capacity of the real-time NowPlaying event channel.
const NOWPLAYING_BROADCAST_CAPACITY: usize = 64;

#[derive(Debug, Default, Clone)]
struct MetadataSnapshot {
    artist: Option<String>,
    title: Option<String>,
    stream_title: String,
    is_live: bool,
}

/// Shared state for a single streaming mount (e.g. `/radio.mp3`).
pub struct MountState {
    pub station: StationConfig,
    audio_tx: broadcast::Sender<Bytes>,
    nowplaying_tx: broadcast::Sender<NowPlaying>,
    metadata: RwLock<MetadataSnapshot>,
    listener_count: AtomicUsize,
    is_online: AtomicBool,
}

impl MountState {
    pub fn new(station: StationConfig) -> Arc<Self> {
        let (audio_tx, _) = broadcast::channel(AUDIO_BROADCAST_CAPACITY);
        let (nowplaying_tx, _) = broadcast::channel(NOWPLAYING_BROADCAST_CAPACITY);
        let default_title = station.name.clone();

        Arc::new(Self {
            station,
            audio_tx,
            nowplaying_tx,
            metadata: RwLock::new(MetadataSnapshot {
                artist: None,
                title: None,
                stream_title: default_title,
                is_live: false,
            }),
            listener_count: AtomicUsize::new(0),
            is_online: AtomicBool::new(false),
        })
    }

    /// Marks the source ingest as online or offline and broadcasts a NowPlaying update.
    pub fn set_online(&self, online: bool) {
        self.is_online.store(online, Ordering::SeqCst);
        self.broadcast_now_playing();
    }

    pub fn is_online(&self) -> bool {
        self.is_online.load(Ordering::SeqCst)
    }

    /// Broadcasts an encoded audio chunk to all connected listeners (zero-copy `Bytes`).
    pub fn publish_audio(&self, chunk: Bytes) {
        if !chunk.is_empty() {
            let _ = self.audio_tx.send(chunk);
        }
    }

    /// Updates track metadata (called by Liquidsoap webhook or `/admin/metadata`).
    pub fn update_metadata(
        &self,
        artist: Option<String>,
        title: Option<String>,
        raw_stream_title: Option<String>,
        is_live: Option<bool>,
    ) -> NowPlaying {
        let computed_title = match raw_stream_title.filter(|s| !s.trim().is_empty()) {
            Some(raw) => raw,
            None => match (
                artist.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                title.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            ) {
                (Some(a), Some(t)) => format!("{a} - {t}"),
                (None, Some(t)) => t.to_string(),
                (Some(a), None) => a.to_string(),
                (None, None) => self.station.name.clone(),
            },
        };

        {
            let mut guard = self.metadata.write().expect("metadata lock poisoned");
            guard.artist = artist.filter(|s| !s.trim().is_empty());
            guard.title = title.filter(|s| !s.trim().is_empty());
            guard.stream_title = computed_title;
            if let Some(live) = is_live {
                guard.is_live = live;
            }
        }

        self.broadcast_now_playing()
    }

    pub fn current_stream_title(&self) -> String {
        self.metadata
            .read()
            .expect("metadata lock poisoned")
            .stream_title
            .clone()
    }

    pub fn listener_count(&self) -> usize {
        self.listener_count.load(Ordering::Relaxed)
    }

    pub fn now_playing(&self) -> NowPlaying {
        let meta = self.metadata.read().expect("metadata lock poisoned");
        NowPlaying {
            station_id: self.station.id,
            shortcode: self.station.shortcode.clone(),
            station_name: self.station.name.clone(),
            mount_path: self.station.mount_path.clone(),
            stream_title: meta.stream_title.clone(),
            artist: meta.artist.clone(),
            title: meta.title.clone(),
            listener_count: self.listener_count(),
            is_live: meta.is_live,
            is_online: self.is_online(),
            updated_at: Utc::now(),
        }
    }

    /// Subscribes to real-time NowPlaying snapshots (for SSE / WebSocket).
    pub fn subscribe_now_playing(&self) -> broadcast::Receiver<NowPlaying> {
        self.nowplaying_tx.subscribe()
    }

    /// Subscribes a new audio listener and automatically tracks its disconnect via RAII drop.
    pub fn subscribe_listener(self: &Arc<Self>) -> ListenerSubscription {
        self.listener_count.fetch_add(1, Ordering::Relaxed);
        let rx = self.audio_tx.subscribe();
        self.broadcast_now_playing();
        ListenerSubscription {
            mount: Arc::clone(self),
            rx,
        }
    }

    fn broadcast_now_playing(&self) -> NowPlaying {
        let snapshot = self.now_playing();
        let _ = self.nowplaying_tx.send(snapshot.clone());
        snapshot
    }
}

/// RAII handle for a connected listener; decrements listener count on drop.
pub struct ListenerSubscription {
    mount: Arc<MountState>,
    pub rx: broadcast::Receiver<Bytes>,
}

impl ListenerSubscription {
    pub fn current_stream_title(&self) -> String {
        self.mount.current_stream_title()
    }
}

impl Drop for ListenerSubscription {
    fn drop(&mut self) {
        self.mount.listener_count.fetch_sub(1, Ordering::Relaxed);
        self.mount.broadcast_now_playing();
    }
}

/// Dynamic registry of mounts managed by a RustCast instance.
#[derive(Clone, Default)]
pub struct MountHub {
    mounts: Arc<RwLock<Vec<Arc<MountState>>>>,
}

impl MountHub {
    pub fn new(stations: Vec<StationConfig>) -> Self {
        let mounts = stations.into_iter().map(MountState::new).collect();
        Self {
            mounts: Arc::new(RwLock::new(mounts)),
        }
    }

    /// Dynamically registers a new station mount at runtime.
    pub fn add_station(&self, station: StationConfig) -> Arc<MountState> {
        let mount = MountState::new(station);
        self.mounts
            .write()
            .expect("mounts lock poisoned")
            .push(Arc::clone(&mount));
        mount
    }

    /// Dynamically registers an extra mount point (e.g. `/radio-64.aac`) for an existing station.
    pub fn add_extra_mount(
        &self,
        parent: &StationConfig,
        mount_path: String,
        format: rustcast_core::AudioFormat,
        bitrate_kbps: u32,
    ) -> Arc<MountState> {
        let mut cfg = parent.clone();
        cfg.mount_path = if mount_path.starts_with('/') {
            mount_path
        } else {
            format!("/{mount_path}")
        };
        cfg.format = format;
        cfg.bitrate_kbps = bitrate_kbps;
        self.add_station(cfg)
    }

    /// Removes a specific mount path at runtime.
    pub fn remove_mount_path(&self, mount_path: &str) -> bool {
        let normalized = if mount_path.starts_with('/') {
            mount_path.to_string()
        } else {
            format!("/{mount_path}")
        };
        let mut guard = self.mounts.write().expect("mounts lock poisoned");
        let before = guard.len();
        guard.retain(|m| m.station.mount_path != normalized);
        guard.len() < before
    }

    /// Removes a station mount by shortcode at runtime.
    pub fn remove_station(&self, shortcode: &str) -> bool {
        let mut guard = self.mounts.write().expect("mounts lock poisoned");
        let before = guard.len();
        guard.retain(|m| m.station.shortcode != shortcode);
        guard.len() < before
    }

    pub fn by_mount_path(&self, mount_path: &str) -> Option<Arc<MountState>> {
        let normalized = if mount_path.starts_with('/') {
            mount_path.to_string()
        } else {
            format!("/{mount_path}")
        };
        self.mounts
            .read()
            .expect("mounts lock poisoned")
            .iter()
            .find(|m| m.station.mount_path == normalized)
            .cloned()
    }

    pub fn by_shortcode(&self, shortcode: &str) -> Option<Arc<MountState>> {
        self.mounts
            .read()
            .expect("mounts lock poisoned")
            .iter()
            .find(|m| m.station.shortcode == shortcode)
            .cloned()
    }

    pub fn all_now_playing(&self) -> Vec<NowPlaying> {
        self.mounts
            .read()
            .expect("mounts lock poisoned")
            .iter()
            .map(|m| m.now_playing())
            .collect()
    }

    pub fn mounts(&self) -> Vec<Arc<MountState>> {
        self.mounts
            .read()
            .expect("mounts lock poisoned")
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fanout_delivers_audio_and_tracks_listeners() {
        let hub = MountHub::new(vec![StationConfig::default_station()]);
        let mount = hub.by_mount_path("/radio.mp3").expect("default mount");

        assert_eq!(mount.listener_count(), 0);
        let mut sub1 = mount.subscribe_listener();
        let mut sub2 = mount.subscribe_listener();
        assert_eq!(mount.listener_count(), 2);

        mount.publish_audio(Bytes::from_static(b"mp3-frame-bytes"));
        assert_eq!(
            sub1.rx.recv().await.unwrap(),
            Bytes::from_static(b"mp3-frame-bytes")
        );
        assert_eq!(
            sub2.rx.recv().await.unwrap(),
            Bytes::from_static(b"mp3-frame-bytes")
        );

        drop(sub1);
        assert_eq!(mount.listener_count(), 1);
        drop(sub2);
        assert_eq!(mount.listener_count(), 0);
    }

    #[test]
    fn supports_dynamic_station_add_and_remove() {
        let hub = MountHub::new(vec![]);
        let st = StationConfig::default_station();
        hub.add_station(st.clone());
        assert!(hub.by_shortcode(&st.shortcode).is_some());
        assert!(hub.remove_station(&st.shortcode));
        assert!(hub.by_shortcode(&st.shortcode).is_none());
    }
}
