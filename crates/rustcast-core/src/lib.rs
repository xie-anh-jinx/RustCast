//! Core domain models and shared types for RustCast.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Supported streaming audio formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Mp3,
    Aac,
    Ogg,
    Opus,
}

impl AudioFormat {
    /// MIME type sent to HTTP/ICY listeners.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Mp3 => "audio/mpeg",
            Self::Aac => "audio/aac",
            Self::Ogg => "application/ogg",
            Self::Opus => "audio/ogg",
        }
    }

    /// Liquidsoap 2.x encoder expression for the given bitrate.
    pub fn liquidsoap_encoder(self, bitrate_kbps: u32) -> String {
        match self {
            Self::Mp3 => format!("%mp3(bitrate={bitrate_kbps})"),
            Self::Aac => format!("%ffmpeg(format=\"adts\", %audio(codec=\"aac\", b=\"{bitrate_kbps}k\"))"),
            Self::Ogg => format!("%vorbis.cbr(bitrate={bitrate_kbps})"),
            Self::Opus => format!("%opus(bitrate={bitrate_kbps})"),
        }
    }
}

/// Configuration for a radio station managed by RustCast.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationConfig {
    pub id: u64,
    pub name: String,
    pub shortcode: String,
    pub description: String,
    pub mount_path: String,
    pub format: AudioFormat,
    pub bitrate_kbps: u32,
    pub media_dir: String,
    #[serde(skip_serializing)]
    pub source_password: String,
    pub harbor_port: u16,
    #[serde(skip_serializing)]
    pub harbor_password: String,
    pub telnet_port: u16,
    pub crossfade_secs: f32,
}

impl StationConfig {
    /// Creates a sensible default station configuration for quick start.
    pub fn default_station() -> Self {
        Self {
            id: 1,
            name: "RustCast Radio".to_string(),
            shortcode: "rustcast".to_string(),
            description: "Lightweight web radio powered by Rust + Liquidsoap".to_string(),
            mount_path: "/radio.mp3".to_string(),
            format: AudioFormat::Mp3,
            bitrate_kbps: 128,
            media_dir: "media/rustcast".to_string(),
            source_password: "rustcast-source-secret".to_string(),
            harbor_port: 8005,
            harbor_password: "rustcast-dj-secret".to_string(),
            telnet_port: 1234,
            crossfade_secs: 2.0,
        }
    }
}

/// Represents an audio media track in the station library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub file_path: String,
    pub duration_secs: u64,
}

/// Real-time "Now Playing" snapshot for a station.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NowPlaying {
    pub station_id: u64,
    pub shortcode: String,
    pub station_name: String,
    pub mount_path: String,
    pub stream_title: String,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub listener_count: usize,
    pub is_live: bool,
    pub is_online: bool,
    pub updated_at: DateTime<Utc>,
}

/// Lifecycle status of an AutoDJ / audio engine backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineStatus {
    Stopped,
    Running { pid: u32 },
    Unavailable { reason: String },
}

/// Core error type shared across RustCast crates.
#[derive(Debug, Error)]
pub enum RustCastError {
    #[error("station not found: {0}")]
    StationNotFound(String),

    #[error("unauthorized source connection")]
    Unauthorized,

    #[error("audio engine error: {0}")]
    Engine(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
