//! Core domain types for RustCast.

/// Represents a radio station managed by RustCast.
#[derive(Debug, Clone)]
pub struct Station {
    pub id: u64,
    pub name: String,
    pub shortcode: String,
    pub description: String,
    pub mount_path: String,
    pub bitrate_kbps: u32,
}

/// Represents an audio media track in the station library.
#[derive(Debug, Clone)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub file_path: String,
    pub duration_secs: u64,
}

/// Real-time "Now Playing" snapshot for a station.
#[derive(Debug, Clone)]
pub struct NowPlaying {
    pub station_id: u64,
    pub current_track: Option<Track>,
    pub listener_count: usize,
    pub is_live: bool,
}
