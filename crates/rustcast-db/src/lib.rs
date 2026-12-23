//! PostgreSQL persistence layer for RustCast using `sqlx`.

use chrono::{DateTime, Utc};
use rustcast_core::{
    AudioFormat, CreateStationInput, DjAccount, Playlist, RustCastError, SongHistoryEntry,
    SongRequestView, StationConfig, Track, User, UserRole, Webhook, WebhookKind,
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
    schedule_cron: Option<String>,
    created_at: DateTime<Utc>,
}

impl From<PlaylistRow> for Playlist {
    fn from(r: PlaylistRow) -> Self {
        Self {
            id: r.id as u64,
            station_id: r.station_id as u64,
            name: r.name,
            is_enabled: r.is_enabled,
            weight: r.weight,
            schedule_cron: r.schedule_cron,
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
            created_at: r.created_at,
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
                   media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs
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
                   media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs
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
                      media_dir, source_password, harbor_port, harbor_password, telnet_port, crossfade_secs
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
            RETURNING id, station_id, title, artist, album, file_path, duration_secs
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
            SELECT id, station_id, title, artist, album, file_path, duration_secs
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
            SELECT id, station_id, title, artist, album, file_path, duration_secs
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
    // Playlists
    // -------------------------------------------------------------------------

    pub async fn create_playlist(
        &self,
        station_id: u64,
        name: &str,
        weight: i32,
        schedule_cron: Option<&str>,
    ) -> Result<Playlist, RustCastError> {
        let row = sqlx::query_as::<_, PlaylistRow>(
            r#"
            INSERT INTO playlists (station_id, name, weight, schedule_cron)
            VALUES ($1, $2, $3, $4)
            RETURNING id, station_id, name, is_enabled, weight, schedule_cron, created_at
            "#,
        )
        .bind(station_id as i64)
        .bind(name)
        .bind(weight)
        .bind(schedule_cron)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_err)?;

        Ok(row.into())
    }

    pub async fn list_playlists(&self, station_id: u64) -> Result<Vec<Playlist>, RustCastError> {
        let rows = sqlx::query_as::<_, PlaylistRow>(
            r#"
            SELECT id, station_id, name, is_enabled, weight, schedule_cron, created_at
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
            SELECT t.id, t.station_id, t.title, t.artist, t.album, t.file_path, t.duration_secs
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
            RETURNING id, station_id, username, password_hash, display_name, is_active, created_at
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
            SELECT id, station_id, username, password_hash, display_name, is_active, created_at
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
            SELECT id, station_id, username, password_hash, display_name, is_active, created_at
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
}
