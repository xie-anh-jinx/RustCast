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
    /// Canonical lowercase string stored in PostgreSQL.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Aac => "aac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
        }
    }

    /// Parses a format string, defaulting to `Mp3` if unknown.
    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "aac" => Self::Aac,
            "ogg" | "vorbis" => Self::Ogg,
            "opus" => Self::Opus,
            _ => Self::Mp3,
        }
    }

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
            Self::Aac => {
                format!("%ffmpeg(format=\"adts\", %audio(codec=\"aac\", b=\"{bitrate_kbps}k\"))")
            }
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
    #[serde(default = "default_true")]
    pub enable_replaygain: bool,
    #[serde(default)]
    pub enable_master_me: bool,
    #[serde(default)]
    pub enable_live_recording: bool,
    #[serde(default = "default_true")]
    pub enable_on_demand: bool,
    #[serde(default)]
    pub custom_liquidsoap_top: String,
    #[serde(default)]
    pub custom_liquidsoap_bottom: String,
}

fn default_true() -> bool {
    true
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
            enable_replaygain: true,
            enable_master_me: false,
            enable_live_recording: false,
            enable_on_demand: true,
            custom_liquidsoap_top: String::new(),
            custom_liquidsoap_bottom: String::new(),
        }
    }
}

/// Payload for creating a new station via REST API.
#[derive(Debug, Clone, Deserialize)]
pub struct CreateStationInput {
    pub name: String,
    pub shortcode: String,
    #[serde(default)]
    pub description: String,
    pub mount_path: Option<String>,
    pub format: Option<AudioFormat>,
    pub bitrate_kbps: Option<u32>,
    pub media_dir: Option<String>,
    pub source_password: Option<String>,
    pub harbor_port: Option<u16>,
    pub harbor_password: Option<String>,
    pub telnet_port: Option<u16>,
    pub crossfade_secs: Option<f32>,
}

/// Represents an audio media track in the station library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub station_id: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub file_path: String,
    pub duration_secs: u64,
}

/// AzuraCast-compatible playlist scheduling mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistType {
    Default,
    Scheduled,
    OncePerXSongs,
    OncePerXMinutes,
    OncePerHour,
}

impl PlaylistType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Scheduled => "scheduled",
            Self::OncePerXSongs => "once_per_x_songs",
            Self::OncePerXMinutes => "once_per_x_minutes",
            Self::OncePerHour => "once_per_hour",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "scheduled" => Self::Scheduled,
            "once_per_x_songs" => Self::OncePerXSongs,
            "once_per_x_minutes" => Self::OncePerXMinutes,
            "once_per_hour" => Self::OncePerHour,
            _ => Self::Default,
        }
    }
}

/// Represents a playlist belonging to a station (with AzuraCast scheduling options).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    pub station_id: u64,
    pub name: String,
    pub is_enabled: bool,
    pub weight: i32,
    pub playlist_type: PlaylistType,
    pub play_per_songs: i32,
    pub play_per_minutes: i32,
    pub play_per_hour_minute: i32,
    pub schedule_start_time: Option<String>,
    pub schedule_end_time: Option<String>,
    pub schedule_days: Vec<u8>,
    pub is_jingle: bool,
    pub schedule_cron: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Additional streaming mount point for a station (e.g. `/radio-64.aac`, `/radio-opus.ogg`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationMount {
    pub id: u64,
    pub station_id: u64,
    pub name: String,
    pub mount_path: String,
    pub format: AudioFormat,
    pub bitrate_kbps: u32,
    pub is_default: bool,
    pub is_public: bool,
    pub created_at: DateTime<Utc>,
}

/// Protocol for an outbound remote relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelayProtocol {
    Icecast,
    Shoutcast,
}

impl RelayProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Icecast => "icecast",
            Self::Shoutcast => "shoutcast",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "shoutcast" => Self::Shoutcast,
            _ => Self::Icecast,
        }
    }
}

/// Outbound remote relay target (re-broadcasts station audio to an external Icecast/SHOUTcast server).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRelay {
    pub id: u64,
    pub station_id: u64,
    pub name: String,
    pub protocol: RelayProtocol,
    pub host: String,
    pub port: u16,
    pub mount: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub format: AudioFormat,
    pub bitrate_kbps: u32,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Historical playback entry for a station.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongHistoryEntry {
    pub id: u64,
    pub station_id: u64,
    pub stream_title: String,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub is_live: bool,
    pub listeners: i32,
    pub played_at: DateTime<Utc>,
}

/// Role assigned to a RustCast control-panel user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    StationManager,
    Dj,
}

impl UserRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::StationManager => "station_manager",
            Self::Dj => "dj",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "station_manager" => Self::StationManager,
            "dj" => Self::Dj,
            _ => Self::Admin,
        }
    }
}

/// Control-panel user account (password hash is never serialized).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: u64,
    pub username: String,
    pub email: String,
    pub role: UserRole,
    pub created_at: DateTime<Utc>,
}

/// Live DJ account authenticated by Liquidsoap's `input.harbor` callback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DjAccount {
    pub id: u64,
    pub station_id: u64,
    pub username: String,
    pub display_name: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

/// Supported outbound webhook targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebhookKind {
    Generic,
    Discord,
    Slack,
}

impl WebhookKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Discord => "discord",
            Self::Slack => "slack",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "discord" => Self::Discord,
            "slack" => Self::Slack,
            _ => Self::Generic,
        }
    }
}

/// Configured outbound webhook for station events.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Webhook {
    pub id: u64,
    pub station_id: u64,
    pub name: String,
    pub kind: WebhookKind,
    pub url: String,
    pub events: Vec<String>,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
}

/// Listener song request queued for a station.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongRequestView {
    pub id: u64,
    pub station_id: u64,
    pub track_id: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub file_path: String,
    pub duration_secs: u64,
    pub status: String,
    pub requested_at: DateTime<Utc>,
}

/// Podcast show belonging to a station.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Podcast {
    pub id: u64,
    pub station_id: u64,
    pub title: String,
    pub description: String,
    pub author: String,
    pub email: String,
    pub language: String,
    pub category: String,
    pub is_published: bool,
    pub created_at: DateTime<Utc>,
}

/// Individual audio episode within a [`Podcast`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodcastEpisode {
    pub id: u64,
    pub podcast_id: u64,
    pub title: String,
    pub description: String,
    pub file_path: String,
    pub file_size: u64,
    pub mime_type: String,
    pub duration_secs: u64,
    pub published_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

/// Recorded listener streaming session for analytics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListenerSession {
    pub id: u64,
    pub station_id: u64,
    pub mount_path: String,
    pub client_ip: String,
    pub user_agent: String,
    pub connected_at: DateTime<Utc>,
    pub disconnected_at: Option<DateTime<Utc>>,
    pub duration_secs: u64,
}

/// Aggregated listener analytics for a station over a time window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticsSummary {
    pub station_id: u64,
    pub window_days: i64,
    pub active_listeners: usize,
    pub total_sessions: i64,
    pub unique_ips: i64,
    pub total_listening_secs: i64,
    pub avg_session_secs: i64,
}

/// Aggregated play-count report for a track/title.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopSongReport {
    pub stream_title: String,
    pub play_count: i64,
    pub avg_listeners: f64,
    pub last_played_at: DateTime<Utc>,
}

/// System audit log entry recording administrative actions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: u64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub details: String,
    pub created_at: DateTime<Utc>,
}

/// API key record for programmatic access via `X-API-Key` header (hash is never serialized).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKey {
    pub id: u64,
    pub user_id: Option<u64>,
    pub name: String,
    pub key_prefix: String,
    pub role: UserRole,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Update payload for station DSP, live recording, on-demand, and custom Liquidsoap settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationDspSettings {
    pub enable_replaygain: bool,
    pub enable_master_me: bool,
    pub enable_live_recording: bool,
    pub enable_on_demand: bool,
    #[serde(default)]
    pub custom_liquidsoap_top: String,
    #[serde(default)]
    pub custom_liquidsoap_bottom: String,
}

/// Archived Live DJ broadcast recording.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveRecording {
    pub id: u64,
    pub station_id: u64,
    pub dj_username: String,
    pub title: String,
    pub file_path: String,
    pub file_size: u64,
    pub duration_secs: u64,
    pub recorded_at: DateTime<Utc>,
}

/// Aggregated listener reaction score for Best & Worst Performing Songs report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongReactionReport {
    pub stream_title: String,
    pub likes: i64,
    pub dislikes: i64,
    pub score: i64,
}

/// Supported external video live-streaming platforms (Phase 17A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RtmpPlatform {
    Youtube,
    Tiktok,
    Twitch,
    Facebook,
    Custom,
}

impl RtmpPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::Tiktok => "tiktok",
            Self::Twitch => "twitch",
            Self::Facebook => "facebook",
            Self::Custom => "custom",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "youtube" | "yt" => Self::Youtube,
            "tiktok" | "tt" => Self::Tiktok,
            "twitch" => Self::Twitch,
            "facebook" | "fb" => Self::Facebook,
            _ => Self::Custom,
        }
    }

    /// Standard RTMP ingest base URL for common platforms.
    pub fn default_rtmp_url(self) -> &'static str {
        match self {
            Self::Youtube => "rtmps://a.rtmps.youtube.com/live2",
            Self::Tiktok => "rtmp://push-rtmp-l11-sg01.tiktokcdn.com/game",
            Self::Twitch => "rtmp://live.twitch.tv/app",
            Self::Facebook => "rtmps://live-api-s.facebook.com:443/rtmp",
            Self::Custom => "",
        }
    }
}

/// Output video orientation for RTMP simulcast targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoOrientation {
    Landscape,
    Portrait,
    Source,
}

impl VideoOrientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Landscape => "landscape",
            Self::Portrait => "portrait",
            Self::Source => "source",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "portrait" | "vertical" | "9:16" => Self::Portrait,
            "source" | "native" => Self::Source,
            _ => Self::Landscape,
        }
    }
}

/// Configured external RTMP push destination (YouTube Live, TikTok Live, Twitch, etc.).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtmpTarget {
    pub id: u64,
    pub station_id: u64,
    pub name: String,
    pub platform: RtmpPlatform,
    pub rtmp_url: String,
    #[serde(skip_serializing)]
    pub stream_key: String,
    pub stream_key_masked: String,
    pub orientation: VideoOrientation,
    pub video_bitrate_kbps: u32,
    pub is_enabled: bool,
    pub created_at: DateTime<Utc>,
}

impl RtmpTarget {
    /// Masks a stream key for safe display in JSON responses and UI tables.
    pub fn mask_key(key: &str) -> String {
        let trimmed = key.trim();
        if trimmed.len() <= 4 {
            "••••".to_string()
        } else {
            format!("••••{}", &trimmed[trimmed.len() - 4..])
        }
    }

    /// Combines the base RTMP URL and stream key without duplicating `/`.
    pub fn full_push_url(&self) -> String {
        let base = self.rtmp_url.trim().trim_end_matches('/');
        let key = self.stream_key.trim().trim_start_matches('/');
        if key.is_empty() {
            base.to_string()
        } else {
            format!("{base}/{key}")
        }
    }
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

    #[error("database error: {0}")]
    Database(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
