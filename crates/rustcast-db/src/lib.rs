//! PostgreSQL persistence layer for RustCast using `sqlx`.

use chrono::{DateTime, Utc};
use rustcast_core::{
    AnalyticsSummary, ApiKey, AudioFormat, AuditLogEntry, CreateStationInput, DjAccount,
    ListenerSession, LiveRecording, PendingPayoutRow, Playlist, PlaylistType, Podcast,
    PodcastEpisode, RelayProtocol, RemoteRelay, RtmpPlatform, RtmpTarget, RustCastError,
    SongHistoryEntry, SongReactionReport, SongRequestView, StationConfig, StationDspSettings,
    StationMount, TipEarningsLedgerRow, TipPaymentProvider, TipPayoutBatch, TipRecord, TipStatus,
    TipTargetType, TopSongReport, TopSupporterRow, Track, User, UserRole, VideoOrientation,
    Webhook, WebhookKind,
};
use sqlx::postgres::PgPoolOptions;
use sqlx::{FromRow, PgPool};
use tracing::info;

#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

#[derive(Debug, FromRow)]
struct StationRow {
    id: i64,
    name: String,
    shortcode: String,
    description: String,
    mount_path: String,
    format: String,
    bitrate_kbps: i32,
    media_dir: String,
    source_password: String,
    harbor_port: i32,
    harbor_password: String,
    telnet_port: i32,
    crossfade_secs: f32,
    enable_replaygain: bool,
    enable_master_me: bool,
    enable_live_recording: bool,
    enable_on_demand: bool,
    custom_liquidsoap_top: String,
    custom_liquidsoap_bottom: String,
}

impl From<StationRow> for StationConfig {
    fn from(r: StationRow) -> Self {
        Self {
            id: r.id as u64,
            name: r.name,
            shortcode: r.shortcode,
            description: r.description,
            mount_path: r.mount_path,
            format: AudioFormat::from_str_lossy(&r.format),
            bitrate_kbps: r.bitrate_kbps as u32,
            media_dir: r.media_dir,
            source_password: r.source_password,
            harbor_port: r.harbor_port as u16,
            harbor_password: r.harbor_password,
            telnet_port: r.telnet_port as u16,
            crossfade_secs: r.crossfade_secs,
            enable_replaygain: r.enable_replaygain,
            enable_master_me: r.enable_master_me,
            enable_live_recording: r.enable_live_recording,
            enable_on_demand: r.enable_on_demand,
            custom_liquidsoap_top: r.custom_liquidsoap_top,
            custom_liquidsoap_bottom: r.custom_liquidsoap_bottom,
        }
    }
}

#[derive(Debug, FromRow)]
struct LiveRecordingRow {
    id: i64,
    station_id: i64,
    dj_username: String,
    title: String,
    file_path: String,
    file_size: i64,
    duration_secs: i64,
    recorded_at: DateTime<Utc>,
}

impl From<LiveRecordingRow> for LiveRecording {
    fn from(r: LiveRecordingRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            dj_username: r.dj_username,
            title: r.title,
            file_path: r.file_path,
            file_size: r.file_size.max(0) as u64,
            duration_secs: r.duration_secs.max(0) as u64,
            recorded_at: r.recorded_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct SongReactionReportRow {
    stream_title: String,
    likes: i64,
    dislikes: i64,
    score: i64,
}

#[derive(Debug, FromRow)]
struct RtmpTargetRow {
    id: i64,
    station_id: i64,
    name: String,
    platform: String,
    rtmp_url: String,
    stream_key: String,
    orientation: String,
    video_bitrate_kbps: i32,
    is_enabled: bool,
    created_at: DateTime<Utc>,
}

impl From<RtmpTargetRow> for RtmpTarget {
    fn from(r: RtmpTargetRow) -> Self {
        let masked = RtmpTarget::mask_key(&r.stream_key);
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            platform: RtmpPlatform::from_str_lossy(&r.platform),
            rtmp_url: r.rtmp_url,
            stream_key: r.stream_key,
            stream_key_masked: masked,
            orientation: VideoOrientation::from_str_lossy(&r.orientation),
            video_bitrate_kbps: r.video_bitrate_kbps.clamp(300, 12000) as u32,
            is_enabled: r.is_enabled,
            created_at: r.created_at,
        }
    }
}

impl From<SongReactionReportRow> for SongReactionReport {
    fn from(r: SongReactionReportRow) -> Self {
        Self {
            stream_title: r.stream_title,
            likes: r.likes,
            dislikes: r.dislikes,
            score: r.score,
        }
    }
}

#[derive(Debug, FromRow)]
struct TrackRow {
    id: i64,
    station_id: i64,
    title: String,
    artist: String,
    album: Option<String>,
    file_path: String,
    duration_secs: i64,
    is_independent: bool,
    artist_tipping_enabled: bool,
    artist_wallet_address: Option<String>,
    artist_payout_info: Option<String>,
}

impl From<TrackRow> for Track {
    fn from(r: TrackRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            title: r.title,
            artist: r.artist,
            album: r.album,
            file_path: r.file_path,
            duration_secs: r.duration_secs.max(0) as u64,
            is_independent: r.is_independent,
            artist_tipping_enabled: r.artist_tipping_enabled,
            artist_wallet_address: r.artist_wallet_address,
            artist_payout_info: r.artist_payout_info,
        }
    }
}

#[derive(Debug, FromRow)]
struct PlaylistRow {
    id: i64,
    station_id: i64,
    name: String,
    is_enabled: bool,
    weight: i32,
    playlist_type: String,
    play_per_songs: i32,
    play_per_minutes: i32,
    play_per_hour_minute: i32,
    schedule_start_time: Option<String>,
    schedule_end_time: Option<String>,
    schedule_days: String,
    is_jingle: bool,
    schedule_cron: Option<String>,
    created_at: DateTime<Utc>,
}

impl From<PlaylistRow> for Playlist {
    fn from(r: PlaylistRow) -> Self {
        let schedule_days = r
            .schedule_days
            .split(',')
            .filter_map(|s| s.trim().parse::<u8>().ok())
            .filter(|&d| (1..=7).contains(&d))
            .collect();
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            is_enabled: r.is_enabled,
            weight: r.weight,
            playlist_type: PlaylistType::from_str_lossy(&r.playlist_type),
            play_per_songs: r.play_per_songs,
            play_per_minutes: r.play_per_minutes,
            play_per_hour_minute: r.play_per_hour_minute,
            schedule_start_time: r.schedule_start_time,
            schedule_end_time: r.schedule_end_time,
            schedule_days,
            is_jingle: r.is_jingle,
            schedule_cron: r.schedule_cron,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct StationMountRow {
    id: i64,
    station_id: i64,
    name: String,
    mount_path: String,
    format: String,
    bitrate_kbps: i32,
    is_default: bool,
    is_public: bool,
    created_at: DateTime<Utc>,
}

impl From<StationMountRow> for StationMount {
    fn from(r: StationMountRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            mount_path: r.mount_path,
            format: AudioFormat::from_str_lossy(&r.format),
            bitrate_kbps: r.bitrate_kbps.max(32) as u32,
            is_default: r.is_default,
            is_public: r.is_public,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct RemoteRelayRow {
    id: i64,
    station_id: i64,
    name: String,
    protocol: String,
    host: String,
    port: i32,
    mount: String,
    password: String,
    format: String,
    bitrate_kbps: i32,
    is_enabled: bool,
    created_at: DateTime<Utc>,
}

impl From<RemoteRelayRow> for RemoteRelay {
    fn from(r: RemoteRelayRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            protocol: RelayProtocol::from_str_lossy(&r.protocol),
            host: r.host,
            port: r.port as u16,
            mount: r.mount,
            password: r.password,
            format: AudioFormat::from_str_lossy(&r.format),
            bitrate_kbps: r.bitrate_kbps.max(32) as u32,
            is_enabled: r.is_enabled,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct SongHistoryRow {
    id: i64,
    station_id: i64,
    stream_title: String,
    artist: Option<String>,
    title: Option<String>,
    is_live: bool,
    listeners: i32,
    played_at: DateTime<Utc>,
}

impl From<SongHistoryRow> for SongHistoryEntry {
    fn from(r: SongHistoryRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            stream_title: r.stream_title,
            artist: r.artist,
            title: r.title,
            is_live: r.is_live,
            listeners: r.listeners,
            played_at: r.played_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct UserRow {
    id: i64,
    username: String,
    email: String,
    password_hash: String,
    role: String,
    created_at: DateTime<Utc>,
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        Self {
            id: r.id as u64,
            username: r.username,
            email: r.email,
            role: UserRole::from_str_lossy(&r.role),
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct DjAccountRow {
    id: i64,
    station_id: i64,
    username: String,
    password_hash: String,
    display_name: String,
    is_active: bool,
    tipping_enabled: bool,
    wallet_address: Option<String>,
    payout_info: Option<String>,
    created_at: DateTime<Utc>,
}

impl From<DjAccountRow> for DjAccount {
    fn from(r: DjAccountRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            username: r.username,
            display_name: r.display_name,
            is_active: r.is_active,
            tipping_enabled: r.tipping_enabled,
            wallet_address: r.wallet_address,
            payout_info: r.payout_info,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct TipRecordRow {
    id: i64,
    station_id: i64,
    target_type: String,
    dj_id: Option<i64>,
    track_id: Option<i64>,
    recipient_name: String,
    recipient_wallet: Option<String>,
    sender_name: String,
    message: String,
    provider: String,
    currency: String,
    amount_gross: f64,
    platform_fee_bps: i32,
    platform_fee_amount: f64,
    recipient_net_amount: f64,
    tx_reference: Option<String>,
    status: String,
    created_at: DateTime<Utc>,
}

impl From<TipRecordRow> for TipRecord {
    fn from(r: TipRecordRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            target_type: TipTargetType::from_str_lossy(&r.target_type),
            dj_id: r.dj_id.map(|v| v as u64),
            track_id: r.track_id.map(|v| v as u64),
            recipient_name: r.recipient_name,
            recipient_wallet: r.recipient_wallet,
            sender_name: r.sender_name,
            message: r.message,
            provider: TipPaymentProvider::from_str_lossy(&r.provider),
            currency: r.currency,
            amount_gross: r.amount_gross,
            platform_fee_bps: r.platform_fee_bps.max(0) as u32,
            platform_fee_amount: r.platform_fee_amount,
            recipient_net_amount: r.recipient_net_amount,
            tx_reference: r.tx_reference,
            status: TipStatus::from_str_lossy(&r.status),
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct TipLedgerRowDb {
    target_type: String,
    recipient_name: String,
    currency: String,
    tip_count: i64,
    gross_total: f64,
    platform_fee_total: f64,
    net_total: f64,
}

impl From<TipLedgerRowDb> for TipEarningsLedgerRow {
    fn from(r: TipLedgerRowDb) -> Self {
        Self {
            target_type: TipTargetType::from_str_lossy(&r.target_type),
            recipient_name: r.recipient_name,
            currency: r.currency,
            tip_count: r.tip_count,
            gross_total: r.gross_total,
            platform_fee_total: r.platform_fee_total,
            net_total: r.net_total,
        }
    }
}

#[derive(Debug, FromRow)]
struct TopSupporterRowDb {
    sender_name: String,
    currency: String,
    tip_count: i64,
    total_amount: f64,
}

impl From<TopSupporterRowDb> for TopSupporterRow {
    fn from(r: TopSupporterRowDb) -> Self {
        Self {
            sender_name: r.sender_name,
            currency: r.currency,
            tip_count: r.tip_count,
            total_amount: r.total_amount,
        }
    }
}

#[derive(Debug, FromRow)]
struct PendingPayoutRowDb {
    target_type: String,
    recipient_name: String,
    recipient_wallet: Option<String>,
    currency: String,
    tip_count: i64,
    gross_total: f64,
    platform_fee_total: f64,
    net_payout_total: f64,
}

impl From<PendingPayoutRowDb> for PendingPayoutRow {
    fn from(r: PendingPayoutRowDb) -> Self {
        Self {
            target_type: TipTargetType::from_str_lossy(&r.target_type),
            recipient_name: r.recipient_name,
            recipient_wallet: r.recipient_wallet,
            currency: r.currency,
            tip_count: r.tip_count,
            gross_total: r.gross_total,
            platform_fee_total: r.platform_fee_total,
            net_payout_total: r.net_payout_total,
        }
    }
}

#[derive(Debug, FromRow)]
struct TipPayoutBatchRowDb {
    id: i64,
    station_id: i64,
    target_type: String,
    recipient_name: String,
    recipient_wallet: Option<String>,
    currency: String,
    tip_count: i64,
    gross_total: f64,
    platform_fee_total: f64,
    net_payout_total: f64,
    payout_tx_ref: Option<String>,
    notes: String,
    settled_by: String,
    settled_at: DateTime<Utc>,
}

impl From<TipPayoutBatchRowDb> for TipPayoutBatch {
    fn from(r: TipPayoutBatchRowDb) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            target_type: TipTargetType::from_str_lossy(&r.target_type),
            recipient_name: r.recipient_name,
            recipient_wallet: r.recipient_wallet,
            currency: r.currency,
            tip_count: r.tip_count,
            gross_total: r.gross_total,
            platform_fee_total: r.platform_fee_total,
            net_payout_total: r.net_payout_total,
            payout_tx_ref: r.payout_tx_ref,
            notes: r.notes,
            settled_by: r.settled_by,
            settled_at: r.settled_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct WebhookRow {
    id: i64,
    station_id: i64,
    name: String,
    kind: String,
    url: String,
    events: String,
    is_enabled: bool,
    created_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct SongRequestRow {
    id: i64,
    station_id: i64,
    track_id: i64,
    title: String,
    artist: String,
    album: Option<String>,
    file_path: String,
    duration_secs: i64,
    status: String,
    requested_at: DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct PodcastRow {
    id: i64,
    station_id: i64,
    title: String,
    description: String,
    author: String,
    email: String,
    language: String,
    category: String,
    is_published: bool,
    created_at: DateTime<Utc>,
}

impl From<PodcastRow> for Podcast {
    fn from(r: PodcastRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            title: r.title,
            description: r.description,
            author: r.author,
            email: r.email,
            language: r.language,
            category: r.category,
            is_published: r.is_published,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct PodcastEpisodeRow {
    id: i64,
    podcast_id: i64,
    title: String,
    description: String,
    file_path: String,
    file_size: i64,
    mime_type: String,
    duration_secs: i64,
    published_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
}

impl From<PodcastEpisodeRow> for PodcastEpisode {
    fn from(r: PodcastEpisodeRow) -> Self {
        Self {
            id: r.id as u64,
            podcast_id: r.podcast_id as u64,
            title: r.title,
            description: r.description,
            file_path: r.file_path,
            file_size: r.file_size.max(0) as u64,
            mime_type: r.mime_type,
            duration_secs: r.duration_secs.max(0) as u64,
            published_at: r.published_at,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct ListenerSessionRow {
    id: i64,
    station_id: i64,
    mount_path: String,
    client_ip: String,
    user_agent: String,
    connected_at: DateTime<Utc>,
    disconnected_at: Option<DateTime<Utc>>,
    duration_secs: i64,
}

impl From<ListenerSessionRow> for ListenerSession {
    fn from(r: ListenerSessionRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            mount_path: r.mount_path,
            client_ip: r.client_ip,
            user_agent: r.user_agent,
            connected_at: r.connected_at,
            disconnected_at: r.disconnected_at,
            duration_secs: r.duration_secs.max(0) as u64,
        }
    }
}

#[derive(Debug, FromRow)]
struct TopSongRow {
    stream_title: String,
    play_count: i64,
    avg_listeners: f64,
    last_played_at: DateTime<Utc>,
}

impl From<TopSongRow> for TopSongReport {
    fn from(r: TopSongRow) -> Self {
        Self {
            stream_title: r.stream_title,
            play_count: r.play_count,
            avg_listeners: r.avg_listeners,
            last_played_at: r.last_played_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct AuditLogRow {
    id: i64,
    actor: String,
    action: String,
    target: String,
    details: String,
    created_at: DateTime<Utc>,
}

impl From<AuditLogRow> for AuditLogEntry {
    fn from(r: AuditLogRow) -> Self {
        Self {
            id: r.id as u64,
            actor: r.actor,
            action: r.action,
            target: r.target,
            details: r.details,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, FromRow)]
struct ApiKeyRow {
    id: i64,
    user_id: Option<i64>,
    name: String,
    key_prefix: String,
    role: String,
    last_used_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl From<ApiKeyRow> for ApiKey {
    fn from(r: ApiKeyRow) -> Self {
        Self {
            id: r.id as u64,
            user_id: r.user_id.map(|v| v as u64),
            name: r.name,
            key_prefix: r.key_prefix,
            role: UserRole::from_str_lossy(&r.role),
            last_used_at: r.last_used_at,
            created_at: r.created_at,
        }
    }
}

impl From<SongRequestRow> for SongRequestView {
    fn from(r: SongRequestRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            track_id: r.track_id as u64,
            title: r.title,
            artist: r.artist,
            album: r.album,
            file_path: r.file_path,
            duration_secs: r.duration_secs.max(0) as u64,
            status: r.status,
            requested_at: r.requested_at,
        }
    }
}

impl From<WebhookRow> for Webhook {
    fn from(r: WebhookRow) -> Self {
        let events = r
            .events
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            kind: WebhookKind::from_str_lossy(&r.kind),
            url: r.url,
            events,
            is_enabled: r.is_enabled,
            created_at: r.created_at,
        }
    }
}

fn map_db_err(err: sqlx::Error) -> RustCastError {
    RustCastError::Database(err.to_string())
}

impl Database {
    /// Connects to PostgreSQL and runs embedded SQL migrations.
    pub async fn connect_and_migrate(database_url: &str) -> Result<Self, RustCastError> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await
            .map_err(map_db_err)?;

        let db = Self { pool };
        db.migrate().await?;
        Ok(db)
    }

    pub async fn migrate(&self) -> Result<(), RustCastError> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(|e| RustCastError::Database(format!("migration failed: {e}")))?;
        info!("PostgreSQL migrations applied successfully");
        Ok(())
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    // -------------------------------------------------------------------------
    // Stations
    // -------------------------------------------------------------------------

    pub async fn list_stations(&self) -> Result<Vec<StationConfig>, RustCastError> {
        let rows = sqlx::query_as::<_, StationRow>(
            r#"
            SELECT id, name, shortcode, description, mount_path, format, bitrate_kbps,
                   media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs,
                   enable_replaygain, enable_master_me, enable_live_recording, enable_on_demand,
                   custom_liquidsoap_top, custom_liquidsoap_bottom
            FROM stations
            ORDER BY id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_station_by_shortcode(
        &self,
        shortcode: &str,
    ) -> Result<Option<StationConfig>, RustCastError> {
        let row = sqlx::query_as::<_, StationRow>(
            r#"
            SELECT id, name, shortcode, description, mount_path, format, bitrate_kbps,
                   media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs,
                   enable_replaygain, enable_master_me, enable_live_recording, enable_on_demand,
                   custom_liquidsoap_top, custom_liquidsoap_bottom
            FROM stations
            WHERE shortcode = $1
            "#,
        )
        .bind(shortcode)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn create_station(
        &self,
        input: &CreateStationInput,
    ) -> Result<StationConfig, RustCastError> {
        let shortcode = sanitize_shortcode(&input.shortcode);
        let mount_path = match &input.mount_path {
            Some(m) if m.starts_with('/') => m.clone(),
            Some(m) => format!("/{m}"),
            None => format!("/{shortcode}.mp3"),
        };
        let format = input.format.unwrap_or(AudioFormat::Mp3);
        let bitrate_kbps = input.bitrate_kbps.unwrap_or(128) as i32;
        let media_dir = input
            .media_dir
            .clone()
            .unwrap_or_else(|| format!("media/{shortcode}"));
        let source_password = input
            .source_password
            .clone()
            .unwrap_or_else(|| format!("{shortcode}-source-secret"));
        let harbor_password = input
            .harbor_password
            .clone()
            .unwrap_or_else(|| format!("{shortcode}-dj-secret"));
        let crossfade_secs = input.crossfade_secs.unwrap_or(2.0);

        // Pick non-conflicting default harbor/telnet ports when omitted.
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM stations")
            .fetch_one(&self.pool)
            .await
            .map_err(map_db_err)?;
        let harbor_port = input
            .harbor_port
            .map(i32::from)
            .unwrap_or(8005 + (count as i32) * 10);
        let telnet_port = input
            .telnet_port
            .map(i32::from)
            .unwrap_or(1234 + (count as i32));

        let row = sqlx::query_as::<_, StationRow>(
            r#"
            INSERT INTO stations (
                name, shortcode, description, mount_path, format, bitrate_kbps,
                media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            RETURNING id, name, shortcode, description, mount_path, format, bitrate_kbps,
                      media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs,
                      enable_replaygain, enable_master_me, enable_live_recording, enable_on_demand,
                      custom_liquidsoap_top, custom_liquidsoap_bottom
            "#,
        )
        .bind(&input.name)
        .bind(&shortcode)
        .bind(&input.description)
        .bind(&mount_path)
        .bind(format.as_str())
        .bind(bitrate_kbps)
        .bind(&media_dir)
        .bind(&source_password)
        .bind(harbor_port)
        .bind(&harbor_password)
        .bind(telnet_port)
        .bind(crossfade_secs)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn delete_station(&self, shortcode: &str) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM stations WHERE shortcode = $1")
            .bind(shortcode)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    /// Ensures at least one default station exists in PostgreSQL on first boot.
    pub async fn ensure_default_station(
        &self,
        fallback: &StationConfig,
    ) -> Result<Vec<StationConfig>, RustCastError> {
        let existing = self.list_stations().await?;
        if !existing.is_empty() {
            return Ok(existing);
        }

        let created = self
            .create_station(&CreateStationInput {
                name: fallback.name.clone(),
                shortcode: fallback.shortcode.clone(),
                description: fallback.description.clone(),
                mount_path: Some(fallback.mount_path.clone()),
                format: Some(fallback.format),
                bitrate_kbps: Some(fallback.bitrate_kbps),
                media_dir: Some(fallback.media_dir.clone()),
                source_password: Some(fallback.source_password.clone()),
                harbor_port: Some(fallback.harbor_port),
                harbor_password: Some(fallback.harbor_password.clone()),
                telnet_port: Some(fallback.telnet_port),
                crossfade_secs: Some(fallback.crossfade_secs),
            })
            .await?;

        Ok(vec![created])
    }

    // -------------------------------------------------------------------------
    // Media Tracks
    // -------------------------------------------------------------------------

    pub async fn upsert_track(
        &self,
        station_id: u64,
        title: &str,
        artist: &str,
        album: Option<&str>,
        file_path: &str,
        duration_secs: u64,
    ) -> Result<Track, RustCastError> {
        let row = sqlx::query_as::<_, TrackRow>(
            r#"
            INSERT INTO tracks (station_id, title, artist, album, file_path, duration_secs)
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (station_id, file_path)
            DO UPDATE SET
                title = EXCLUDED.title,
                artist = EXCLUDED.artist,
                album = EXCLUDED.album,
                duration_secs = EXCLUDED.duration_secs
            RETURNING id, station_id, title, artist, album, file_path, duration_secs,
                      is_independent, artist_tipping_enabled, artist_wallet_address, artist_payout_info
            "#,
        )
        .bind(station_id as i64)
        .bind(title)
        .bind(artist)
        .bind(album)
        .bind(file_path)
        .bind(duration_secs as i64)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_tracks(&self, station_id: u64) -> Result<Vec<Track>, RustCastError> {
        let rows = sqlx::query_as::<_, TrackRow>(
            r#"
            SELECT id, station_id, title, artist, album, file_path, duration_secs,
                   is_independent, artist_tipping_enabled, artist_wallet_address, artist_payout_info
            FROM tracks
            WHERE station_id = $1
            ORDER BY id DESC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn delete_track(&self, station_id: u64, track_id: u64) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM tracks WHERE id = $1 AND station_id = $2")
            .bind(track_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn get_track(
        &self,
        station_id: u64,
        track_id: u64,
    ) -> Result<Option<Track>, RustCastError> {
        let row = sqlx::query_as::<_, TrackRow>(
            r#"
            SELECT id, station_id, title, artist, album, file_path, duration_secs,
                   is_independent, artist_tipping_enabled, artist_wallet_address, artist_payout_info
            FROM tracks
            WHERE id = $1 AND station_id = $2
            "#,
        )
        .bind(track_id as i64)
        .bind(station_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    // -------------------------------------------------------------------------
    // Playlists (Advanced Scheduling)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn create_playlist_advanced(
        &self,
        station_id: u64,
        name: &str,
        weight: i32,
        playlist_type: PlaylistType,
        play_per_songs: i32,
        play_per_minutes: i32,
        play_per_hour_minute: i32,
        schedule_start_time: Option<&str>,
        schedule_end_time: Option<&str>,
        schedule_days: &[u8],
        is_jingle: bool,
        schedule_cron: Option<&str>,
    ) -> Result<Playlist, RustCastError> {
        let days_csv = schedule_days
            .iter()
            .filter(|&&d| (1..=7).contains(&d))
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join(",");

        let row = sqlx::query_as::<_, PlaylistRow>(
            r#"
            INSERT INTO playlists (
                station_id, name, weight, playlist_type, play_per_songs, play_per_minutes,
                play_per_hour_minute, schedule_start_time, schedule_end_time, schedule_days,
                is_jingle, schedule_cron
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            RETURNING id, station_id, name, is_enabled, weight, playlist_type, play_per_songs,
                      play_per_minutes, play_per_hour_minute, schedule_start_time, schedule_end_time,
                      schedule_days, is_jingle, schedule_cron, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(weight)
        .bind(playlist_type.as_str())
        .bind(play_per_songs)
        .bind(play_per_minutes)
        .bind(play_per_hour_minute)
        .bind(schedule_start_time)
        .bind(schedule_end_time)
        .bind(days_csv)
        .bind(is_jingle)
        .bind(schedule_cron)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_playlists(&self, station_id: u64) -> Result<Vec<Playlist>, RustCastError> {
        let rows = sqlx::query_as::<_, PlaylistRow>(
            r#"
            SELECT id, station_id, name, is_enabled, weight, playlist_type, play_per_songs,
                   play_per_minutes, play_per_hour_minute, schedule_start_time, schedule_end_time,
                   schedule_days, is_jingle, schedule_cron, created_at
            FROM playlists
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn delete_playlist(
        &self,
        station_id: u64,
        playlist_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM playlists WHERE id = $1 AND station_id = $2")
            .bind(playlist_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn add_track_to_playlist(
        &self,
        playlist_id: u64,
        track_id: u64,
        position: i32,
    ) -> Result<(), RustCastError> {
        sqlx::query(
            r#"
            INSERT INTO playlist_tracks (playlist_id, track_id, position)
            VALUES ($1, $2, $3)
            ON CONFLICT (playlist_id, track_id) DO UPDATE SET position = EXCLUDED.position
            "#,
        )
        .bind(playlist_id as i64)
        .bind(track_id as i64)
        .bind(position)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    pub async fn list_playlist_tracks(&self, playlist_id: u64) -> Result<Vec<Track>, RustCastError> {
        let rows = sqlx::query_as::<_, TrackRow>(
            r#"
            SELECT t.id, t.station_id, t.title, t.artist, t.album, t.file_path, t.duration_secs,
                   t.is_independent, t.artist_tipping_enabled, t.artist_wallet_address, t.artist_payout_info
            FROM tracks t
            INNER JOIN playlist_tracks pt ON pt.track_id = t.id
            WHERE pt.playlist_id = $1
            ORDER BY pt.position ASC, t.id ASC
            "#,
        )
        .bind(playlist_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    // -------------------------------------------------------------------------
    // Song History
    // -------------------------------------------------------------------------

    pub async fn record_song_history(
        &self,
        station_id: u64,
        stream_title: &str,
        artist: Option<&str>,
        title: Option<&str>,
        is_live: bool,
        listeners: i32,
    ) -> Result<SongHistoryEntry, RustCastError> {
        let row = sqlx::query_as::<_, SongHistoryRow>(
            r#"
            INSERT INTO song_history (station_id, stream_title, artist, title, is_live, listeners)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, station_id, stream_title, artist, title, is_live, listeners, played_at
            "#,
        )
        .bind(station_id as i64)
        .bind(stream_title)
        .bind(artist)
        .bind(title)
        .bind(is_live)
        .bind(listeners)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn recent_song_history(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<SongHistoryEntry>, RustCastError> {
        let rows = sqlx::query_as::<_, SongHistoryRow>(
            r#"
            SELECT id, station_id, stream_title, artist, title, is_live, listeners, played_at
            FROM song_history
            WHERE station_id = $1
            ORDER BY played_at DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    // -------------------------------------------------------------------------
    // Users (Admin / Station Manager / DJ Auth)
    // -------------------------------------------------------------------------

    pub async fn user_count(&self) -> Result<i64, RustCastError> {
        sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(map_db_err)
    }

    pub async fn create_user(
        &self,
        username: &str,
        email: &str,
        password_hash: &str,
        role: UserRole,
    ) -> Result<User, RustCastError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"
            INSERT INTO users (username, email, password_hash, role)
            VALUES ($1, $2, $3, $4)
            RETURNING id, username, email, password_hash, role, created_at
            "#,
        )
        .bind(username)
        .bind(email)
        .bind(password_hash)
        .bind(role.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn get_user_with_hash_by_username(
        &self,
        username: &str,
    ) -> Result<Option<(User, String)>, RustCastError> {
        let row = sqlx::query_as::<_, UserRow>(
            r#"
            SELECT id, username, email, password_hash, role, created_at
            FROM users
            WHERE username = $1
            "#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(|r| {
            let hash = r.password_hash.clone();
            (r.into(), hash)
        }))
    }

    // -------------------------------------------------------------------------
    // Live DJ Accounts (Harbor Auth)
    // -------------------------------------------------------------------------

    pub async fn create_dj_account(
        &self,
        station_id: u64,
        username: &str,
        password_hash: &str,
        display_name: &str,
    ) -> Result<DjAccount, RustCastError> {
        let row = sqlx::query_as::<_, DjAccountRow>(
            r#"
            INSERT INTO dj_accounts (station_id, username, password_hash, display_name)
            VALUES ($1, $2, $3, $4)
            RETURNING id, station_id, username, password_hash, display_name, is_active,
                      tipping_enabled, wallet_address, payout_info, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(username)
        .bind(password_hash)
        .bind(display_name)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_dj_accounts(&self, station_id: u64) -> Result<Vec<DjAccount>, RustCastError> {
        let rows = sqlx::query_as::<_, DjAccountRow>(
            r#"
            SELECT id, station_id, username, password_hash, display_name, is_active,
                   tipping_enabled, wallet_address, payout_info, created_at
            FROM dj_accounts
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_active_dj_with_hash(
        &self,
        station_id: u64,
        username: &str,
    ) -> Result<Option<(DjAccount, String)>, RustCastError> {
        let row = sqlx::query_as::<_, DjAccountRow>(
            r#"
            SELECT id, station_id, username, password_hash, display_name, is_active,
                   tipping_enabled, wallet_address, payout_info, created_at
            FROM dj_accounts
            WHERE station_id = $1 AND username = $2 AND is_active = TRUE
            "#,
        )
        .bind(station_id as i64)
        .bind(username)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(|r| {
            let hash = r.password_hash.clone();
            (r.into(), hash)
        }))
    }

    pub async fn delete_dj_account(
        &self,
        station_id: u64,
        dj_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM dj_accounts WHERE id = $1 AND station_id = $2")
            .bind(dj_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Webhooks
    // -------------------------------------------------------------------------

    pub async fn create_webhook(
        &self,
        station_id: u64,
        name: &str,
        kind: WebhookKind,
        url: &str,
        events: &[String],
    ) -> Result<Webhook, RustCastError> {
        let events_csv = if events.is_empty() {
            "song_changed,live_connect,live_disconnect".to_string()
        } else {
            events.join(",")
        };

        let row = sqlx::query_as::<_, WebhookRow>(
            r#"
            INSERT INTO webhooks (station_id, name, kind, url, events)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, station_id, name, kind, url, events, is_enabled, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(kind.as_str())
        .bind(url)
        .bind(events_csv)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_webhooks(&self, station_id: u64) -> Result<Vec<Webhook>, RustCastError> {
        let rows = sqlx::query_as::<_, WebhookRow>(
            r#"
            SELECT id, station_id, name, kind, url, events, is_enabled, created_at
            FROM webhooks
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_enabled_webhooks_for_event(
        &self,
        station_id: u64,
        event: &str,
    ) -> Result<Vec<Webhook>, RustCastError> {
        let all = self.list_webhooks(station_id).await?;
        Ok(all
            .into_iter()
            .filter(|w| w.is_enabled && w.events.iter().any(|e| e == event || e == "*"))
            .collect())
    }

    pub async fn delete_webhook(
        &self,
        station_id: u64,
        webhook_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM webhooks WHERE id = $1 AND station_id = $2")
            .bind(webhook_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Listener Song Requests
    // -------------------------------------------------------------------------

    pub async fn count_recent_requests_by_ip(
        &self,
        station_id: u64,
        requester_ip: &str,
        within_secs: i64,
    ) -> Result<i64, RustCastError> {
        sqlx::query_scalar(
            r#"
            SELECT COUNT(*)
            FROM song_requests
            WHERE station_id = $1
              AND requester_ip = $2
              AND requested_at > NOW() - ($3 * INTERVAL '1 second')
            "#,
        )
        .bind(station_id as i64)
        .bind(requester_ip)
        .bind(within_secs)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)
    }

    pub async fn has_pending_request_for_track(
        &self,
        station_id: u64,
        track_id: u64,
    ) -> Result<bool, RustCastError> {
        let count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*)
            FROM song_requests
            WHERE station_id = $1 AND track_id = $2 AND status IN ('queued', 'pushed')
            "#,
        )
        .bind(station_id as i64)
        .bind(track_id as i64)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(count > 0)
    }

    pub async fn create_song_request(
        &self,
        station_id: u64,
        track_id: u64,
        requester_ip: &str,
        status: &str,
    ) -> Result<SongRequestView, RustCastError> {
        let row = sqlx::query_as::<_, SongRequestRow>(
            r#"
            WITH inserted AS (
                INSERT INTO song_requests (station_id, track_id, requester_ip, status)
                VALUES ($1, $2, $3, $4)
                RETURNING id, station_id, track_id, status, requested_at
            )
            SELECT i.id, i.station_id, i.track_id, t.title, t.artist, t.album,
                   t.file_path, t.duration_secs, i.status, i.requested_at
            FROM inserted i
            INNER JOIN tracks t ON t.id = i.track_id
            "#,
        )
        .bind(station_id as i64)
        .bind(track_id as i64)
        .bind(requester_ip)
        .bind(status)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_pending_requests(
        &self,
        station_id: u64,
    ) -> Result<Vec<SongRequestView>, RustCastError> {
        let rows = sqlx::query_as::<_, SongRequestRow>(
            r#"
            SELECT r.id, r.station_id, r.track_id, t.title, t.artist, t.album,
                   t.file_path, t.duration_secs, r.status, r.requested_at
            FROM song_requests r
            INNER JOIN tracks t ON t.id = r.track_id
            WHERE r.station_id = $1 AND r.status IN ('queued', 'pushed')
            ORDER BY r.requested_at ASC
            LIMIT 50
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_song_request(
        &self,
        station_id: u64,
        request_id: u64,
    ) -> Result<Option<SongRequestView>, RustCastError> {
        let row = sqlx::query_as::<_, SongRequestRow>(
            r#"
            SELECT r.id, r.station_id, r.track_id, t.title, t.artist, t.album,
                   t.file_path, t.duration_secs, r.status, r.requested_at
            FROM song_requests r
            INNER JOIN tracks t ON t.id = r.track_id
            WHERE r.id = $1 AND r.station_id = $2
            "#,
        )
        .bind(request_id as i64)
        .bind(station_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn mark_song_request_status(
        &self,
        station_id: u64,
        request_id: u64,
        status: &str,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query(
            "UPDATE song_requests SET status = $3 WHERE id = $1 AND station_id = $2",
        )
        .bind(request_id as i64)
        .bind(station_id as i64)
        .bind(status)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn delete_song_request(
        &self,
        station_id: u64,
        request_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM song_requests WHERE id = $1 AND station_id = $2")
            .bind(request_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Multi-Mount Points
    // -------------------------------------------------------------------------

    pub async fn create_mount(
        &self,
        station_id: u64,
        name: &str,
        mount_path: &str,
        format: AudioFormat,
        bitrate_kbps: u32,
        is_default: bool,
        is_public: bool,
    ) -> Result<StationMount, RustCastError> {
        let normalized_mount = if mount_path.starts_with('/') {
            mount_path.to_string()
        } else {
            format!("/{mount_path}")
        };

        let row = sqlx::query_as::<_, StationMountRow>(
            r#"
            INSERT INTO station_mounts (station_id, name, mount_path, format, bitrate_kbps, is_default, is_public)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, station_id, name, mount_path, format, bitrate_kbps, is_default, is_public, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(normalized_mount)
        .bind(format.as_str())
        .bind(bitrate_kbps as i32)
        .bind(is_default)
        .bind(is_public)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_mounts(&self, station_id: u64) -> Result<Vec<StationMount>, RustCastError> {
        let rows = sqlx::query_as::<_, StationMountRow>(
            r#"
            SELECT id, station_id, name, mount_path, format, bitrate_kbps, is_default, is_public, created_at
            FROM station_mounts
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn delete_mount(
        &self,
        station_id: u64,
        mount_id: u64,
    ) -> Result<Option<String>, RustCastError> {
        let mount_path: Option<String> = sqlx::query_scalar(
            "DELETE FROM station_mounts WHERE id = $1 AND station_id = $2 RETURNING mount_path",
        )
        .bind(mount_id as i64)
        .bind(station_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(mount_path)
    }

    // -------------------------------------------------------------------------
    // Remote Relays
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn create_relay(
        &self,
        station_id: u64,
        name: &str,
        protocol: RelayProtocol,
        host: &str,
        port: u16,
        mount: &str,
        password: &str,
        format: AudioFormat,
        bitrate_kbps: u32,
    ) -> Result<RemoteRelay, RustCastError> {
        let row = sqlx::query_as::<_, RemoteRelayRow>(
            r#"
            INSERT INTO remote_relays (station_id, name, protocol, host, port, mount, password, format, bitrate_kbps)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING id, station_id, name, protocol, host, port, mount, password, format, bitrate_kbps, is_enabled, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(protocol.as_str())
        .bind(host)
        .bind(port as i32)
        .bind(mount)
        .bind(password)
        .bind(format.as_str())
        .bind(bitrate_kbps as i32)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_relays(&self, station_id: u64) -> Result<Vec<RemoteRelay>, RustCastError> {
        let rows = sqlx::query_as::<_, RemoteRelayRow>(
            r#"
            SELECT id, station_id, name, protocol, host, port, mount, password, format, bitrate_kbps, is_enabled, created_at
            FROM remote_relays
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn delete_relay(
        &self,
        station_id: u64,
        relay_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM remote_relays WHERE id = $1 AND station_id = $2")
            .bind(relay_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Podcasts & Episodes
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn create_podcast(
        &self,
        station_id: u64,
        title: &str,
        description: &str,
        author: &str,
        email: &str,
        language: &str,
        category: &str,
    ) -> Result<Podcast, RustCastError> {
        let row = sqlx::query_as::<_, PodcastRow>(
            r#"
            INSERT INTO podcasts (station_id, title, description, author, email, language, category)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, station_id, title, description, author, email, language, category, is_published, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(title)
        .bind(description)
        .bind(author)
        .bind(email)
        .bind(language)
        .bind(category)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_podcasts(&self, station_id: u64) -> Result<Vec<Podcast>, RustCastError> {
        let rows = sqlx::query_as::<_, PodcastRow>(
            r#"
            SELECT id, station_id, title, description, author, email, language, category, is_published, created_at
            FROM podcasts
            WHERE station_id = $1
            ORDER BY id DESC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_podcast(
        &self,
        station_id: u64,
        podcast_id: u64,
    ) -> Result<Option<Podcast>, RustCastError> {
        let row = sqlx::query_as::<_, PodcastRow>(
            r#"
            SELECT id, station_id, title, description, author, email, language, category, is_published, created_at
            FROM podcasts
            WHERE id = $1 AND station_id = $2
            "#,
        )
        .bind(podcast_id as i64)
        .bind(station_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn delete_podcast(
        &self,
        station_id: u64,
        podcast_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM podcasts WHERE id = $1 AND station_id = $2")
            .bind(podcast_id as i64)
            .bind(station_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_podcast_episode(
        &self,
        podcast_id: u64,
        title: &str,
        description: &str,
        file_path: &str,
        file_size: u64,
        mime_type: &str,
        duration_secs: u64,
    ) -> Result<PodcastEpisode, RustCastError> {
        let row = sqlx::query_as::<_, PodcastEpisodeRow>(
            r#"
            INSERT INTO podcast_episodes (podcast_id, title, description, file_path, file_size, mime_type, duration_secs)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, podcast_id, title, description, file_path, file_size, mime_type, duration_secs, published_at, created_at
            "#,
        )
        .bind(podcast_id as i64)
        .bind(title)
        .bind(description)
        .bind(file_path)
        .bind(file_size as i64)
        .bind(mime_type)
        .bind(duration_secs as i64)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_podcast_episodes(
        &self,
        podcast_id: u64,
    ) -> Result<Vec<PodcastEpisode>, RustCastError> {
        let rows = sqlx::query_as::<_, PodcastEpisodeRow>(
            r#"
            SELECT id, podcast_id, title, description, file_path, file_size, mime_type, duration_secs, published_at, created_at
            FROM podcast_episodes
            WHERE podcast_id = $1
            ORDER BY published_at DESC
            "#,
        )
        .bind(podcast_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_podcast_episode(
        &self,
        podcast_id: u64,
        episode_id: u64,
    ) -> Result<Option<PodcastEpisode>, RustCastError> {
        let row = sqlx::query_as::<_, PodcastEpisodeRow>(
            r#"
            SELECT id, podcast_id, title, description, file_path, file_size, mime_type, duration_secs, published_at, created_at
            FROM podcast_episodes
            WHERE id = $1 AND podcast_id = $2
            "#,
        )
        .bind(episode_id as i64)
        .bind(podcast_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn delete_podcast_episode(
        &self,
        podcast_id: u64,
        episode_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM podcast_episodes WHERE id = $1 AND podcast_id = $2")
            .bind(episode_id as i64)
            .bind(podcast_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Phase 8: Listener Analytics, Top Songs, & Audit Logs
    // -------------------------------------------------------------------------

    pub async fn start_listener_session(
        &self,
        station_id: u64,
        mount_path: &str,
        client_ip: &str,
        user_agent: &str,
    ) -> Result<i64, RustCastError> {
        sqlx::query_scalar(
            r#"
            INSERT INTO listener_sessions (station_id, mount_path, client_ip, user_agent)
            VALUES ($1, $2, $3, $4)
            RETURNING id
            "#,
        )
        .bind(station_id as i64)
        .bind(mount_path)
        .bind(client_ip)
        .bind(user_agent)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)
    }

    pub async fn end_listener_session(&self, session_id: i64) -> Result<(), RustCastError> {
        sqlx::query(
            r#"
            UPDATE listener_sessions
            SET disconnected_at = NOW(),
                duration_secs = GREATEST(0, EXTRACT(EPOCH FROM (NOW() - connected_at))::BIGINT)
            WHERE id = $1
            "#,
        )
        .bind(session_id)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    pub async fn station_analytics_summary(
        &self,
        station_id: u64,
        days: i64,
        active_listeners: usize,
    ) -> Result<AnalyticsSummary, RustCastError> {
        let window_days = days.clamp(1, 365);
        let row: (i64, i64, i64) = sqlx::query_as(
            r#"
            SELECT
                COUNT(*)::BIGINT AS total_sessions,
                COUNT(DISTINCT client_ip)::BIGINT AS unique_ips,
                COALESCE(SUM(
                    CASE
                        WHEN disconnected_at IS NOT NULL THEN duration_secs
                        ELSE GREATEST(0, EXTRACT(EPOCH FROM (NOW() - connected_at))::BIGINT)
                    END
                ), 0)::BIGINT AS total_listening_secs
            FROM listener_sessions
            WHERE station_id = $1
              AND connected_at > NOW() - ($2 * INTERVAL '1 day')
            "#,
        )
        .bind(station_id as i64)
        .bind(window_days)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        let avg_session_secs = if row.0 > 0 { row.2 / row.0 } else { 0 };
        Ok(AnalyticsSummary {
            station_id,
            window_days,
            active_listeners,
            total_sessions: row.0,
            unique_ips: row.1,
            total_listening_secs: row.2,
            avg_session_secs,
        })
    }

    pub async fn list_recent_listener_sessions(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<ListenerSession>, RustCastError> {
        let rows = sqlx::query_as::<_, ListenerSessionRow>(
            r#"
            SELECT id, station_id, mount_path, client_ip, user_agent, connected_at, disconnected_at, duration_secs
            FROM listener_sessions
            WHERE station_id = $1
            ORDER BY connected_at DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn top_played_songs(
        &self,
        station_id: u64,
        days: i64,
        limit: i64,
    ) -> Result<Vec<TopSongReport>, RustCastError> {
        let rows = sqlx::query_as::<_, TopSongRow>(
            r#"
            SELECT
                stream_title,
                COUNT(*)::BIGINT AS play_count,
                COALESCE(AVG(listeners)::DOUBLE PRECISION, 0.0) AS avg_listeners,
                MAX(played_at) AS last_played_at
            FROM song_history
            WHERE station_id = $1
              AND played_at > NOW() - ($2 * INTERVAL '1 day')
            GROUP BY stream_title
            ORDER BY play_count DESC, last_played_at DESC
            LIMIT $3
            "#,
        )
        .bind(station_id as i64)
        .bind(days.clamp(1, 365))
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn record_audit_log(
        &self,
        actor: &str,
        action: &str,
        target: &str,
        details: &str,
    ) -> Result<(), RustCastError> {
        sqlx::query(
            r#"
            INSERT INTO audit_logs (actor, action, target, details)
            VALUES ($1, $2, $3, $4)
            "#,
        )
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(details)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    pub async fn list_audit_logs(&self, limit: i64) -> Result<Vec<AuditLogEntry>, RustCastError> {
        let rows = sqlx::query_as::<_, AuditLogRow>(
            r#"
            SELECT id, actor, action, target, details, created_at
            FROM audit_logs
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    // -------------------------------------------------------------------------
    // Phase 9: API Keys (X-API-Key)
    // -------------------------------------------------------------------------

    pub async fn create_api_key(
        &self,
        user_id: Option<u64>,
        name: &str,
        key_prefix: &str,
        key_hash: &str,
        role: UserRole,
    ) -> Result<ApiKey, RustCastError> {
        let row = sqlx::query_as::<_, ApiKeyRow>(
            r#"
            INSERT INTO api_keys (user_id, name, key_prefix, key_hash, role)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, user_id, name, key_prefix, role, last_used_at, created_at
            "#,
        )
        .bind(user_id.map(|v| v as i64))
        .bind(name)
        .bind(key_prefix)
        .bind(key_hash)
        .bind(role.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_api_keys(&self) -> Result<Vec<ApiKey>, RustCastError> {
        let rows = sqlx::query_as::<_, ApiKeyRow>(
            r#"
            SELECT id, user_id, name, key_prefix, role, last_used_at, created_at
            FROM api_keys
            ORDER BY id DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn verify_api_key_hash(&self, key_hash: &str) -> Result<Option<ApiKey>, RustCastError> {
        let row = sqlx::query_as::<_, ApiKeyRow>(
            r#"
            UPDATE api_keys
            SET last_used_at = NOW()
            WHERE key_hash = $1
            RETURNING id, user_id, name, key_prefix, role, last_used_at, created_at
            "#,
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn delete_api_key(&self, key_id: u64) -> Result<bool, RustCastError> {
        let res = sqlx::query("DELETE FROM api_keys WHERE id = $1")
            .bind(key_id as i64)
            .execute(&self.pool)
            .await
            .map_err(map_db_err)?;
        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Phase 10: Station DSP Settings & Live Broadcast Recordings
    // -------------------------------------------------------------------------

    pub async fn update_station_dsp_settings(
        &self,
        station_id: u64,
        settings: &StationDspSettings,
    ) -> Result<StationConfig, RustCastError> {
        let row = sqlx::query_as::<_, StationRow>(
            r#"
            UPDATE stations
            SET enable_replaygain = $2,
                enable_master_me = $3,
                enable_live_recording = $4,
                enable_on_demand = $5,
                custom_liquidsoap_top = $6,
                custom_liquidsoap_bottom = $7
            WHERE id = $1
            RETURNING id, name, shortcode, description, mount_path, format, bitrate_kbps,
                      media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs,
                      enable_replaygain, enable_master_me, enable_live_recording, enable_on_demand,
                      custom_liquidsoap_top, custom_liquidsoap_bottom
            "#,
        )
        .bind(station_id as i64)
        .bind(settings.enable_replaygain)
        .bind(settings.enable_master_me)
        .bind(settings.enable_live_recording)
        .bind(settings.enable_on_demand)
        .bind(&settings.custom_liquidsoap_top)
        .bind(&settings.custom_liquidsoap_bottom)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn create_live_recording(
        &self,
        station_id: u64,
        dj_username: &str,
        title: &str,
        file_path: &str,
        file_size: u64,
        duration_secs: u64,
    ) -> Result<LiveRecording, RustCastError> {
        let row = sqlx::query_as::<_, LiveRecordingRow>(
            r#"
            INSERT INTO live_recordings (station_id, dj_username, title, file_path, file_size, duration_secs)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, station_id, dj_username, title, file_path, file_size, duration_secs, recorded_at
            "#,
        )
        .bind(station_id as i64)
        .bind(dj_username)
        .bind(title)
        .bind(file_path)
        .bind(file_size as i64)
        .bind(duration_secs as i64)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_live_recordings(
        &self,
        station_id: u64,
    ) -> Result<Vec<LiveRecording>, RustCastError> {
        let rows = sqlx::query_as::<_, LiveRecordingRow>(
            r#"
            SELECT id, station_id, dj_username, title, file_path, file_size, duration_secs, recorded_at
            FROM live_recordings
            WHERE station_id = $1
            ORDER BY recorded_at DESC
            LIMIT 100
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn get_live_recording(
        &self,
        station_id: u64,
        recording_id: u64,
    ) -> Result<Option<LiveRecording>, RustCastError> {
        let row = sqlx::query_as::<_, LiveRecordingRow>(
            r#"
            SELECT id, station_id, dj_username, title, file_path, file_size, duration_secs, recorded_at
            FROM live_recordings
            WHERE id = $1 AND station_id = $2
            "#,
        )
        .bind(recording_id as i64)
        .bind(station_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    // -------------------------------------------------------------------------
    // Phase 12: Listener Song Reactions
    // -------------------------------------------------------------------------

    pub async fn record_song_reaction(
        &self,
        station_id: u64,
        stream_title: &str,
        reaction: i16,
        client_ip: &str,
    ) -> Result<(), RustCastError> {
        sqlx::query(
            r#"
            INSERT INTO song_reactions (station_id, stream_title, reaction, client_ip)
            VALUES ($1, $2, $3, $4)
            "#,
        )
        .bind(station_id as i64)
        .bind(stream_title)
        .bind(reaction)
        .bind(client_ip)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;
        Ok(())
    }

    pub async fn song_reaction_report(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<SongReactionReport>, RustCastError> {
        let rows = sqlx::query_as::<_, SongReactionReportRow>(
            r#"
            SELECT
                stream_title,
                COUNT(*) FILTER (WHERE reaction > 0)::BIGINT AS likes,
                COUNT(*) FILTER (WHERE reaction < 0)::BIGINT AS dislikes,
                COALESCE(SUM(reaction), 0)::BIGINT AS score
            FROM song_reactions
            WHERE station_id = $1
            GROUP BY stream_title
            ORDER BY score DESC, likes DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    // -------------------------------------------------------------------------
    // Phase 17A: Video Live Streaming & Multi-RTMP Targets (YouTube / TikTok)
    // -------------------------------------------------------------------------

    pub async fn list_rtmp_targets(
        &self,
        station_id: u64,
    ) -> Result<Vec<RtmpTarget>, RustCastError> {
        let rows = sqlx::query_as::<_, RtmpTargetRow>(
            r#"
            SELECT id, station_id, name, platform, rtmp_url, stream_key,
                   orientation, video_bitrate_kbps, is_enabled, created_at
            FROM station_rtmp_targets
            WHERE station_id = $1
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_enabled_rtmp_targets(
        &self,
        station_id: u64,
    ) -> Result<Vec<RtmpTarget>, RustCastError> {
        let rows = sqlx::query_as::<_, RtmpTargetRow>(
            r#"
            SELECT id, station_id, name, platform, rtmp_url, stream_key,
                   orientation, video_bitrate_kbps, is_enabled, created_at
            FROM station_rtmp_targets
            WHERE station_id = $1 AND is_enabled = TRUE
            ORDER BY id ASC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_rtmp_target(
        &self,
        station_id: u64,
        name: &str,
        platform: RtmpPlatform,
        rtmp_url: &str,
        stream_key: &str,
        orientation: VideoOrientation,
        video_bitrate_kbps: u32,
        is_enabled: bool,
    ) -> Result<RtmpTarget, RustCastError> {
        let row = sqlx::query_as::<_, RtmpTargetRow>(
            r#"
            INSERT INTO station_rtmp_targets (
                station_id, name, platform, rtmp_url, stream_key,
                orientation, video_bitrate_kbps, is_enabled
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING id, station_id, name, platform, rtmp_url, stream_key,
                      orientation, video_bitrate_kbps, is_enabled, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(platform.as_str())
        .bind(rtmp_url)
        .bind(stream_key)
        .bind(orientation.as_str())
        .bind(video_bitrate_kbps.clamp(300, 12000) as i32)
        .bind(is_enabled)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn toggle_rtmp_target(
        &self,
        station_id: u64,
        target_id: u64,
        is_enabled: bool,
    ) -> Result<Option<RtmpTarget>, RustCastError> {
        let row = sqlx::query_as::<_, RtmpTargetRow>(
            r#"
            UPDATE station_rtmp_targets
            SET is_enabled = $3
            WHERE station_id = $1 AND id = $2
            RETURNING id, station_id, name, platform, rtmp_url, stream_key,
                      orientation, video_bitrate_kbps, is_enabled, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(target_id as i64)
        .bind(is_enabled)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn delete_rtmp_target(
        &self,
        station_id: u64,
        target_id: u64,
    ) -> Result<bool, RustCastError> {
        let res = sqlx::query(
            "DELETE FROM station_rtmp_targets WHERE station_id = $1 AND id = $2",
        )
        .bind(station_id as i64)
        .bind(target_id as i64)
        .execute(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(res.rows_affected() > 0)
    }

    // -------------------------------------------------------------------------
    // Phase 18A: Hybrid Tipping / Sawer System & Indie Artist Whitelist
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn update_track_indie_tipping(
        &self,
        station_id: u64,
        track_id: u64,
        is_independent: bool,
        artist_tipping_enabled: bool,
        artist_wallet_address: Option<&str>,
        artist_payout_info: Option<&str>,
    ) -> Result<Option<Track>, RustCastError> {
        let row = sqlx::query_as::<_, TrackRow>(
            r#"
            UPDATE tracks
            SET is_independent = $3,
                artist_tipping_enabled = $4,
                artist_wallet_address = $5,
                artist_payout_info = $6
            WHERE station_id = $1 AND id = $2
            RETURNING id, station_id, title, artist, album, file_path, duration_secs,
                      is_independent, artist_tipping_enabled, artist_wallet_address, artist_payout_info
            "#,
        )
        .bind(station_id as i64)
        .bind(track_id as i64)
        .bind(is_independent)
        .bind(is_independent && artist_tipping_enabled)
        .bind(artist_wallet_address)
        .bind(artist_payout_info)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn list_indie_tippable_tracks(
        &self,
        station_id: u64,
    ) -> Result<Vec<Track>, RustCastError> {
        let rows = sqlx::query_as::<_, TrackRow>(
            r#"
            SELECT id, station_id, title, artist, album, file_path, duration_secs,
                   is_independent, artist_tipping_enabled, artist_wallet_address, artist_payout_info
            FROM tracks
            WHERE station_id = $1 AND is_independent = TRUE AND artist_tipping_enabled = TRUE
            ORDER BY id DESC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn update_dj_tipping(
        &self,
        station_id: u64,
        dj_id: u64,
        tipping_enabled: bool,
        wallet_address: Option<&str>,
        payout_info: Option<&str>,
    ) -> Result<Option<DjAccount>, RustCastError> {
        let row = sqlx::query_as::<_, DjAccountRow>(
            r#"
            UPDATE dj_accounts
            SET tipping_enabled = $3,
                wallet_address = $4,
                payout_info = $5
            WHERE station_id = $1 AND id = $2
            RETURNING id, station_id, username, password_hash, display_name, is_active,
                      tipping_enabled, wallet_address, payout_info, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(dj_id as i64)
        .bind(tipping_enabled)
        .bind(wallet_address)
        .bind(payout_info)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn get_dj_account(
        &self,
        station_id: u64,
        dj_id: u64,
    ) -> Result<Option<DjAccount>, RustCastError> {
        let row = sqlx::query_as::<_, DjAccountRow>(
            r#"
            SELECT id, station_id, username, password_hash, display_name, is_active,
                   tipping_enabled, wallet_address, payout_info, created_at
            FROM dj_accounts
            WHERE station_id = $1 AND id = $2
            "#,
        )
        .bind(station_id as i64)
        .bind(dj_id as i64)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_tip(
        &self,
        station_id: u64,
        target_type: TipTargetType,
        dj_id: Option<u64>,
        track_id: Option<u64>,
        recipient_name: &str,
        recipient_wallet: Option<&str>,
        sender_name: &str,
        message: &str,
        provider: TipPaymentProvider,
        currency: &str,
        amount_gross: f64,
        platform_fee_bps: u32,
        platform_fee_amount: f64,
        recipient_net_amount: f64,
        tx_reference: Option<&str>,
        status: TipStatus,
    ) -> Result<TipRecord, RustCastError> {
        let row = sqlx::query_as::<_, TipRecordRow>(
            r#"
            INSERT INTO station_tips (
                station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                platform_fee_amount, recipient_net_amount, tx_reference, status
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
            RETURNING id, station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                      sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                      platform_fee_amount, recipient_net_amount, tx_reference, status, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(target_type.as_str())
        .bind(dj_id.map(|v| v as i64))
        .bind(track_id.map(|v| v as i64))
        .bind(recipient_name)
        .bind(recipient_wallet)
        .bind(sender_name)
        .bind(message)
        .bind(provider.as_str())
        .bind(currency)
        .bind(amount_gross)
        .bind(platform_fee_bps as i32)
        .bind(platform_fee_amount)
        .bind(recipient_net_amount)
        .bind(tx_reference)
        .bind(status.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_tips(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<TipRecord>, RustCastError> {
        let rows = sqlx::query_as::<_, TipRecordRow>(
            r#"
            SELECT id, station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                   sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                   platform_fee_amount, recipient_net_amount, tx_reference, status, created_at
            FROM station_tips
            WHERE station_id = $1
            ORDER BY created_at DESC, id DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn update_tip_status(
        &self,
        station_id: u64,
        tip_id: u64,
        status: TipStatus,
    ) -> Result<Option<TipRecord>, RustCastError> {
        let row = sqlx::query_as::<_, TipRecordRow>(
            r#"
            UPDATE station_tips
            SET status = $3
            WHERE station_id = $1 AND id = $2
            RETURNING id, station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                      sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                      platform_fee_amount, recipient_net_amount, tx_reference, status, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(tip_id as i64)
        .bind(status.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn find_tip_by_tx_reference(
        &self,
        station_id: u64,
        tx_reference: &str,
    ) -> Result<Option<TipRecord>, RustCastError> {
        let row = sqlx::query_as::<_, TipRecordRow>(
            r#"
            SELECT id, station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                   sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                   platform_fee_amount, recipient_net_amount, tx_reference, status, created_at
            FROM station_tips
            WHERE station_id = $1 AND tx_reference = $2
            LIMIT 1
            "#,
        )
        .bind(station_id as i64)
        .bind(tx_reference)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn update_tip_status_by_tx_reference(
        &self,
        station_id: u64,
        tx_reference: &str,
        status: TipStatus,
    ) -> Result<Option<TipRecord>, RustCastError> {
        let row = sqlx::query_as::<_, TipRecordRow>(
            r#"
            UPDATE station_tips
            SET status = $3
            WHERE station_id = $1 AND tx_reference = $2
            RETURNING id, station_id, target_type, dj_id, track_id, recipient_name, recipient_wallet,
                      sender_name, message, provider, currency, amount_gross, platform_fee_bps,
                      platform_fee_amount, recipient_net_amount, tx_reference, status, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(tx_reference)
        .bind(status.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.map(Into::into))
    }

    pub async fn tip_earnings_ledger(
        &self,
        station_id: u64,
    ) -> Result<Vec<TipEarningsLedgerRow>, RustCastError> {
        let rows = sqlx::query_as::<_, TipLedgerRowDb>(
            r#"
            SELECT
                target_type,
                recipient_name,
                currency,
                COUNT(*)::BIGINT AS tip_count,
                COALESCE(SUM(amount_gross), 0.0)::DOUBLE PRECISION AS gross_total,
                COALESCE(SUM(platform_fee_amount), 0.0)::DOUBLE PRECISION AS platform_fee_total,
                COALESCE(SUM(recipient_net_amount), 0.0)::DOUBLE PRECISION AS net_total
            FROM station_tips
            WHERE station_id = $1 AND status IN ('confirmed', 'settled')
            GROUP BY target_type, recipient_name, currency
            ORDER BY gross_total DESC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn top_supporters(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<TopSupporterRow>, RustCastError> {
        let rows = sqlx::query_as::<_, TopSupporterRowDb>(
            r#"
            SELECT
                sender_name,
                currency,
                COUNT(*)::BIGINT AS tip_count,
                COALESCE(SUM(amount_gross), 0.0)::DOUBLE PRECISION AS total_amount
            FROM station_tips
            WHERE station_id = $1 AND status IN ('confirmed', 'settled')
            GROUP BY sender_name, currency
            ORDER BY total_amount DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 50))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    // -------------------------------------------------------------------------
    // Phase 18C: Payout Settlement Batches (95% Recipient / 5% Platform Fee)
    // -------------------------------------------------------------------------

    pub async fn list_pending_payouts(
        &self,
        station_id: u64,
    ) -> Result<Vec<PendingPayoutRow>, RustCastError> {
        let rows = sqlx::query_as::<_, PendingPayoutRowDb>(
            r#"
            SELECT
                target_type,
                recipient_name,
                MAX(recipient_wallet) AS recipient_wallet,
                currency,
                COUNT(*)::BIGINT AS tip_count,
                COALESCE(SUM(amount_gross), 0.0)::DOUBLE PRECISION AS gross_total,
                COALESCE(SUM(platform_fee_amount), 0.0)::DOUBLE PRECISION AS platform_fee_total,
                COALESCE(SUM(recipient_net_amount), 0.0)::DOUBLE PRECISION AS net_payout_total
            FROM station_tips
            WHERE station_id = $1 AND status = 'confirmed'
            GROUP BY target_type, recipient_name, currency
            ORDER BY net_payout_total DESC
            "#,
        )
        .bind(station_id as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn settle_recipient_payout(
        &self,
        station_id: u64,
        target_type: TipTargetType,
        recipient_name: &str,
        currency: &str,
        payout_tx_ref: Option<&str>,
        notes: &str,
        settled_by: &str,
    ) -> Result<Option<TipPayoutBatch>, RustCastError> {
        let mut tx = self.pool.begin().await.map_err(map_db_err)?;

        let summary = sqlx::query_as::<_, PendingPayoutRowDb>(
            r#"
            SELECT
                target_type,
                recipient_name,
                MAX(recipient_wallet) AS recipient_wallet,
                currency,
                COUNT(*)::BIGINT AS tip_count,
                COALESCE(SUM(amount_gross), 0.0)::DOUBLE PRECISION AS gross_total,
                COALESCE(SUM(platform_fee_amount), 0.0)::DOUBLE PRECISION AS platform_fee_total,
                COALESCE(SUM(recipient_net_amount), 0.0)::DOUBLE PRECISION AS net_payout_total
            FROM station_tips
            WHERE station_id = $1
              AND status = 'confirmed'
              AND target_type = $2
              AND recipient_name = $3
              AND currency = $4
            GROUP BY target_type, recipient_name, currency
            "#,
        )
        .bind(station_id as i64)
        .bind(target_type.as_str())
        .bind(recipient_name)
        .bind(currency)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let Some(s) = summary else {
            return Ok(None);
        };

        sqlx::query(
            r#"
            UPDATE station_tips
            SET status = 'settled'
            WHERE station_id = $1
              AND status = 'confirmed'
              AND target_type = $2
              AND recipient_name = $3
              AND currency = $4
            "#,
        )
        .bind(station_id as i64)
        .bind(target_type.as_str())
        .bind(recipient_name)
        .bind(currency)
        .execute(&mut *tx)
        .await
        .map_err(map_db_err)?;

        let batch = sqlx::query_as::<_, TipPayoutBatchRowDb>(
            r#"
            INSERT INTO station_tip_payouts (
                station_id, target_type, recipient_name, recipient_wallet, currency,
                tip_count, gross_total, platform_fee_total, net_payout_total,
                payout_tx_ref, notes, settled_by
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
            RETURNING id, station_id, target_type, recipient_name, recipient_wallet, currency,
                      tip_count, gross_total, platform_fee_total, net_payout_total,
                      payout_tx_ref, notes, settled_by, settled_at
            "#,
        )
        .bind(station_id as i64)
        .bind(target_type.as_str())
        .bind(&s.recipient_name)
        .bind(&s.recipient_wallet)
        .bind(&s.currency)
        .bind(s.tip_count)
        .bind(s.gross_total)
        .bind(s.platform_fee_total)
        .bind(s.net_payout_total)
        .bind(payout_tx_ref)
        .bind(notes)
        .bind(settled_by)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_err)?;

        tx.commit().await.map_err(map_db_err)?;
        Ok(Some(batch.into()))
    }

    pub async fn list_payout_batches(
        &self,
        station_id: u64,
        limit: i64,
    ) -> Result<Vec<TipPayoutBatch>, RustCastError> {
        let rows = sqlx::query_as::<_, TipPayoutBatchRowDb>(
            r#"
            SELECT id, station_id, target_type, recipient_name, recipient_wallet, currency,
                   tip_count, gross_total, platform_fee_total, net_payout_total,
                   payout_tx_ref, notes, settled_by, settled_at
            FROM station_tip_payouts
            WHERE station_id = $1
            ORDER BY settled_at DESC, id DESC
            LIMIT $2
            "#,
        )
        .bind(station_id as i64)
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(rows.into_iter().map(Into::into).collect())
    }
}

fn sanitize_shortcode(input: &str) -> String {
    let cleaned: String = input
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "station".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_station_shortcodes() {
        assert_eq!(sanitize_shortcode("My Radio 01!"), "my_radio_01_");
        assert_eq!(sanitize_shortcode("lo-fi_beats"), "lo-fi_beats");
        assert_eq!(sanitize_shortcode("   "), "station");
    }

    #[tokio::test]
    #[ignore = "requires live PostgreSQL DATABASE_URL (executed in CI postgres-migrations job)"]
    async fn applies_all_migrations_and_roundtrips_core_entities() {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let db = Database::connect_and_migrate(&url).await.unwrap();
        let stations = db
            .ensure_default_station(&StationConfig::default_station())
            .await
            .unwrap();
        assert!(!stations.is_empty());
        let st = &stations[0];

        db.record_song_reaction(st.id, "Test Artist - Test Song", 1, "127.0.0.1")
            .await
            .unwrap();
        let report = db.song_reaction_report(st.id, 10).await.unwrap();
        assert!(!report.is_empty());
        assert_eq!(report[0].likes, 1);
    }
}
