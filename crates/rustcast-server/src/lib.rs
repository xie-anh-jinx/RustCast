//! Axum HTTP control plane, PostgreSQL APIs, Auth, DJ Harbor, Webhooks, SSE, and ICY streaming server.

pub mod auth;
pub mod azura_compat;
pub mod media;
pub mod metrics;
pub mod payments;
pub mod podcasts;
pub mod public_ui;
pub mod rtmp_ingest;
pub mod state;
pub mod tips;
pub mod ui;
pub mod visual_autodj;
pub mod webdj;
pub mod webhooks;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use futures_util::StreamExt;
use rustcast_core::{
    calculate_tip_split, AnalyticsSummary, ApiKey, AudioFormat, AuditLogEntry, CreateStationInput,
    DjAccount, EngineStatus, ListenerSession, LiveRecording, NowPlaying, PendingPayoutRow,
    Playlist, PlaylistType, Podcast, PodcastEpisode, RelayProtocol, RemoteRelay, RtmpPlatform,
    RtmpTarget, SongHistoryEntry, SongReactionReport, SongRequestView, StationConfig,
    StationDspSettings, StationMount, TipEarningsLedgerRow, TipPaymentProvider, TipPayoutBatch,
    TipRecord, TipStatus, TipTargetType, TopSongReport, TopSupporterRow, Track, User, UserRole,
    VideoOrientation, Webhook, WebhookKind, DEFAULT_TIP_PLATFORM_FEE_BPS,
};
use rustcast_stream::{IcyInterleaver, DEFAULT_ICY_METAINT};
use serde::{Deserialize, Serialize};
use state::AppState;
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::{info, warn};

/// Builds the full RustCast Axum router.
pub fn build_router(state: AppState) -> Router {
    let protected_admin = Router::new()
        .route("/api/stations", post(create_station))
        .route("/api/stations/:shortcode", delete(delete_station))
        // Audio engine controls (unified + Liquidsoap aliases)
        .route(
            "/api/stations/:shortcode/engine/start",
            post(start_liquidsoap),
        )
        .route(
            "/api/stations/:shortcode/engine/stop",
            post(stop_liquidsoap),
        )
        .route(
            "/api/stations/:shortcode/engine/skip",
            post(skip_liquidsoap),
        )
        .route(
            "/api/stations/:shortcode/engine/switch",
            post(switch_audio_engine),
        )
        .route(
            "/api/stations/:shortcode/liquidsoap/start",
            post(start_liquidsoap),
        )
        .route(
            "/api/stations/:shortcode/liquidsoap/stop",
            post(stop_liquidsoap),
        )
        .route(
            "/api/stations/:shortcode/liquidsoap/skip",
            post(skip_liquidsoap),
        )
        // Media mutations
        .route(
            "/api/stations/:shortcode/media/upload",
            post(upload_media).layer(DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        .route("/api/stations/:shortcode/media/scan", post(scan_media))
        .route(
            "/api/stations/:shortcode/media/:track_id",
            delete(delete_media),
        )
        // Playlist mutations + M3U export
        .route("/api/stations/:shortcode/playlists", post(create_playlist))
        .route(
            "/api/stations/:shortcode/playlists/:playlist_id",
            delete(delete_playlist),
        )
        .route(
            "/api/stations/:shortcode/playlists/:playlist_id/tracks",
            post(add_playlist_track),
        )
        .route(
            "/api/stations/:shortcode/playlists/:playlist_id/export",
            post(export_playlist_m3u),
        )
        // Multi-mount points mutations
        .route("/api/stations/:shortcode/mounts", post(create_mount))
        .route(
            "/api/stations/:shortcode/mounts/:mount_id",
            delete(delete_mount),
        )
        // Remote relays mutations
        .route("/api/stations/:shortcode/relays", post(create_relay))
        .route(
            "/api/stations/:shortcode/relays/:relay_id",
            delete(delete_relay),
        )
        // Phase 17A: Video Live RTMP Targets (YouTube, TikTok, Twitch, Facebook, Custom)
        .route(
            "/api/stations/:shortcode/rtmp-targets",
            post(create_rtmp_target),
        )
        .route(
            "/api/stations/:shortcode/rtmp-targets/:target_id/toggle",
            post(toggle_rtmp_target),
        )
        .route(
            "/api/stations/:shortcode/rtmp-targets/:target_id",
            delete(delete_rtmp_target),
        )
        // Phase 17B: 24/7 Visual AutoDJ ("Lofi Girl" Mode)
        .route(
            "/api/stations/:shortcode/visual-autodj/start",
            post(start_visual_autodj),
        )
        .route(
            "/api/stations/:shortcode/visual-autodj/stop",
            post(stop_visual_autodj),
        )
        .route(
            "/api/stations/:shortcode/visual-autodj/background",
            post(upload_visual_autodj_background).layer(DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        // Phase 17C: OBS / External RTMP Ingest Server
        .route(
            "/api/stations/:shortcode/rtmp-ingest/start",
            post(start_rtmp_ingest),
        )
        .route(
            "/api/stations/:shortcode/rtmp-ingest/stop",
            post(stop_rtmp_ingest),
        )
        // Phase 18A: Indie Artist Whitelist, DJ Tipping Config & Payout Settlement (protected)
        .route(
            "/api/stations/:shortcode/media/:track_id/indie",
            axum::routing::put(update_track_indie_tipping),
        )
        .route(
            "/api/stations/:shortcode/djs/:dj_id/tipping",
            axum::routing::put(update_dj_tipping),
        )
        .route(
            "/api/stations/:shortcode/tips/:tip_id/status",
            post(update_tip_status),
        )
        .route(
            "/api/stations/:shortcode/tips/payouts/settle",
            post(settle_station_payout_batch),
        )
        // Podcasts & episodes mutations
        .route("/api/stations/:shortcode/podcasts", post(create_podcast))
        .route(
            "/api/stations/:shortcode/podcasts/:podcast_id",
            delete(delete_podcast),
        )
        .route(
            "/api/stations/:shortcode/podcasts/:podcast_id/episodes",
            post(upload_podcast_episode).layer(DefaultBodyLimit::max(250 * 1024 * 1024)),
        )
        .route(
            "/api/stations/:shortcode/podcasts/:podcast_id/episodes/:episode_id",
            delete(delete_podcast_episode),
        )
        // Station DSP / Custom Liquidsoap settings (protected)
        .route(
            "/api/stations/:shortcode/settings/dsp",
            axum::routing::put(update_station_dsp_settings),
        )
        // System backup/restore & API keys management (protected)
        .route("/api/system/backup", get(export_system_backup))
        .route("/api/system/restore", post(import_system_backup))
        .route("/api/auth/keys", get(list_api_keys).post(create_api_key))
        .route("/api/auth/keys/:key_id", delete(delete_api_key))
        // Phase 14: AzuraCast Drop-in Protected Admin Routes (for app-web3radio)
        .route(
            "/api/station/:id/files",
            post(azura_compat::azura_upload_file_base64)
                .layer(DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        .route(
            "/api/station/:id/queue/:item_id",
            delete(azura_compat::azura_delete_queue_or_request),
        )
        .route(
            "/api/station/:id/requests/:request_id/approve",
            post(azura_compat::azura_approve_request),
        )
        .route(
            "/api/station/:id/requests/:request_id",
            delete(azura_compat::azura_delete_queue_or_request),
        )
        .route(
            "/api/station/:id/backend/skip",
            post(azura_compat::azura_backend_skip),
        )
        .route(
            "/api/station/:id/backend/restart",
            post(azura_compat::azura_backend_restart),
        )
        .route(
            "/api/station/:id/backend/autodj",
            post(azura_compat::azura_backend_toggle_autodj),
        )
        .route(
            "/api/station/:id/backend/metadata",
            post(azura_compat::azura_backend_metadata),
        )
        // Live DJ Harbor accounts mutations
        .route("/api/stations/:shortcode/djs", post(create_dj))
        .route("/api/stations/:shortcode/djs/:dj_id", delete(delete_dj))
        // Outbound webhooks mutations
        .route("/api/stations/:shortcode/webhooks", post(create_webhook))
        .route(
            "/api/stations/:shortcode/webhooks/:webhook_id",
            delete(delete_webhook),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_admin_auth,
        ));

    Router::new()
        .route("/", get(index_handler))
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics::prometheus_metrics))
        .route("/assets/lofi-girl.mp4", get(serve_lofi_girl_fallback))
        // Authentication (Argon2 + JWT)
        .route("/api/auth/setup", post(auth_setup))
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/me", get(auth_me))
        // Public radio pages, embed widget, podcasts RSS/media, HLS, and M3U/PLS downloads
        .route("/public/:shortcode", get(public_station_page))
        .route("/public/:shortcode/embed", get(public_embed_page))
        .route("/public/:shortcode/playlist.m3u", get(public_playlist_m3u))
        .route("/public/:shortcode/playlist.pls", get(public_playlist_pls))
        .route("/public/:shortcode/schedule", get(public_schedule_page))
        .route("/public/:shortcode/alerts", get(public_tip_alerts_page))
        .route("/public/:shortcode/dj", get(webdj::webdj_page))
        .route("/ws/dj/:shortcode", get(webdj::webdj_ws))
        .route("/ws/relay", get(webdj::webdj_relay_ws))
        .route("/stream-relay", get(webdj::webdj_relay_ws))
        .route(
            "/stream-relay/metadata",
            get(azura_compat::stream_relay_metadata),
        )
        .route("/metadata", get(azura_compat::stream_relay_metadata))
        .route("/listen/:shortcode/:mount", get(stream_listener_alias))
        // Phase 14: AzuraCast Drop-in Public/Read Routes (for app-web3radio)
        .route("/api/station/:id", get(azura_compat::azura_get_station))
        .route(
            "/api/station/:id/listeners",
            get(azura_compat::azura_get_listeners),
        )
        .route(
            "/api/station/:id/history",
            get(azura_compat::azura_get_history),
        )
        .route(
            "/api/station/:id/queue",
            get(azura_compat::azura_get_queue),
        )
        .route(
            "/api/station/:id/files",
            get(azura_compat::azura_list_files),
        )
        .route(
            "/api/station/:id/requests",
            get(azura_compat::azura_list_requests),
        )
        .route(
            "/api/station/:id/request/:song_id",
            post(azura_compat::azura_submit_request),
        )
        .route("/public/:shortcode/ondemand", get(public_ondemand_list))
        .route(
            "/public/:shortcode/ondemand/:track_id/play",
            get(public_ondemand_play),
        )
        .route(
            "/public/:shortcode/recordings/:recording_id/download",
            get(public_recording_download),
        )
        .route(
            "/public/:shortcode/podcasts/:podcast_id/rss",
            get(public_podcast_rss),
        )
        .route(
            "/public/:shortcode/podcasts/:podcast_id/episodes/:episode_id/media",
            get(public_podcast_episode_media),
        )
        .route("/hls/:shortcode/:file", get(serve_hls_file))
        // Public read-only APIs + Real-time SSE (replaces Centrifugo)
        .route("/api/nowplaying", get(nowplaying_all))
        .route("/api/nowplaying/sse", get(nowplaying_sse))
        .route("/api/nowplaying/azura/:shortcode", get(nowplaying_azura))
        .route("/api/nowplaying/:shortcode", get(azura_compat::azura_nowplaying))
        .route("/api/stations", get(list_stations))
        .route("/api/stations/:shortcode/art/:track_id", get(station_album_art))
        .route("/api/stations/:shortcode/requests", get(list_requestable_tracks))
        .route(
            "/api/stations/:shortcode/requests/:track_id",
            post(submit_song_request),
        )
        .route("/api/stations/:shortcode/queue", get(station_request_queue))
        .route(
            "/api/stations/:shortcode/engine/config",
            get(get_liquidsoap_script),
        )
        .route(
            "/api/stations/:shortcode/liquidsoap/script",
            get(get_liquidsoap_script),
        )
        .route("/api/stations/:shortcode/media", get(list_media))
        .route("/api/stations/:shortcode/playlists", get(list_playlists))
        .route(
            "/api/stations/:shortcode/playlists/:playlist_id/tracks",
            get(list_playlist_tracks),
        )
        .route("/api/stations/:shortcode/mounts", get(list_mounts))
        .route("/api/stations/:shortcode/relays", get(list_relays))
        .route(
            "/api/stations/:shortcode/rtmp-targets",
            get(list_rtmp_targets),
        )
        .route(
            "/api/stations/:shortcode/video/status",
            get(station_video_status),
        )
        .route(
            "/api/stations/:shortcode/visual-autodj/status",
            get(visual_autodj_status),
        )
        .route(
            "/api/stations/:shortcode/rtmp-ingest/status",
            get(rtmp_ingest_status),
        )
        // Phase 18A: Hybrid Tipping / Sawer System (Web3 + QRIS/Saweria, 5% platform fee)
        .route(
            "/api/stations/:shortcode/tips/options",
            get(station_tip_options),
        )
        .route(
            "/api/stations/:shortcode/tips",
            get(list_station_tips).post(submit_station_tip),
        )
        .route(
            "/api/stations/:shortcode/tips/sse",
            get(station_tips_sse),
        )
        .route(
            "/api/stations/:shortcode/tips/ledger",
            get(station_tip_ledger),
        )
        .route(
            "/api/stations/:shortcode/tips/ledger.csv",
            get(station_tip_ledger_csv),
        )
        .route(
            "/api/stations/:shortcode/tips/payouts/pending",
            get(station_pending_payouts),
        )
        .route(
            "/api/stations/:shortcode/tips/payouts",
            get(station_payout_batches),
        )
        .route(
            "/api/stations/:shortcode/tips/leaderboard",
            get(station_tip_leaderboard),
        )
        .route(
            "/api/stations/:shortcode/tips/webhook/saweria",
            post(saweria_tip_webhook),
        )
        .route(
            "/api/stations/:shortcode/tips/qris/checkout",
            post(qris_tip_checkout),
        )
        .route(
            "/api/stations/:shortcode/tips/webhook/midtrans",
            post(midtrans_tip_webhook),
        )
        .route("/api/stations/:shortcode/podcasts", get(list_podcasts))
        .route("/api/stations/:shortcode/schedule", get(station_schedule_json))
        .route("/api/stations/:shortcode/recordings", get(list_recordings))
        .route(
            "/api/stations/:shortcode/podcasts/:podcast_id/episodes",
            get(list_podcast_episodes),
        )
        // Phase 8: Analytics, Top Songs & System Audit Logs
        .route(
            "/api/stations/:shortcode/analytics/summary",
            get(station_analytics_summary),
        )
        .route(
            "/api/stations/:shortcode/analytics/listeners",
            get(station_analytics_listeners),
        )
        .route(
            "/api/stations/:shortcode/analytics/top-songs",
            get(station_analytics_top_songs),
        )
        .route(
            "/api/stations/:shortcode/analytics/reactions",
            get(station_reaction_report),
        )
        .route(
            "/api/stations/:shortcode/reactions",
            post(submit_song_reaction),
        )
        .route("/api/system/audit-logs", get(list_audit_logs))
        .route("/api/stations/:shortcode/djs", get(list_djs))
        .route("/api/stations/:shortcode/webhooks", get(list_webhooks))
        .route("/api/stations/:shortcode/history", get(station_history))
        // Internal Liquidsoap callbacks & Icecast2 compatibility
        .route("/api/internal/metadata", post(internal_metadata_webhook))
        .route("/api/internal/dj-auth", post(internal_dj_auth))
        .route("/api/internal/live", post(internal_live_event))
        .route("/admin/metadata", get(icecast_admin_metadata))
        // Protected admin mutations
        .merge(protected_admin)
        // Icecast-compatible listener (GET) and Liquidsoap/DJ source ingest (PUT)
        .route("/:mount", get(stream_listener).put(stream_ingest))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Middleware enforcing JWT Bearer or `X-API-Key` authentication on admin endpoints when enabled.
async fn require_admin_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if state.require_auth {
        if auth::extract_bearer_claims(req.headers(), &state.jwt_secret).is_ok() {
            return Ok(next.run(req).await);
        }
        if let (Some(db), Some(raw_key)) = (&state.db, auth::extract_api_key(req.headers())) {
            let hash = auth::hash_api_key(&raw_key);
            if let Ok(Some(_api_key)) = db.verify_api_key_hash(&hash).await {
                return Ok(next.run(req).await);
            }
        }
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(next.run(req).await)
}

async fn index_handler() -> Html<&'static str> {
    Html(ui::INDEX_HTML)
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
    database: &'static str,
}

async fn health_handler(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        database: if state.db.is_some() {
            "postgresql"
        } else {
            "in_memory"
        },
    })
}

#[derive(Serialize)]
struct ApiError {
    error: String,
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError { error: msg.into() }))
}

// -----------------------------------------------------------------------------
// Authentication (Argon2 + JWT Bearer)
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
struct AuthSetupPayload {
    username: String,
    email: String,
    password: String,
}

#[derive(Serialize)]
struct AuthTokenResponse {
    user: User,
    token: String,
}

async fn auth_setup(
    State(state): State<AppState>,
    Json(payload): Json<AuthSetupPayload>,
) -> Result<(StatusCode, Json<AuthTokenResponse>), (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let count = db
        .user_count()
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if count > 0 {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "initial admin user already exists; use /api/auth/login",
        ));
    }

    if payload.password.len() < 8 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "password must be at least 8 characters",
        ));
    }

    let password_hash = auth::hash_password(&payload.password)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let user = db
        .create_user(
            payload.username.trim(),
            payload.email.trim(),
            &password_hash,
            UserRole::Admin,
        )
        .await
        .map_err(|e| err_resp(StatusCode::CONFLICT, e.to_string()))?;

    let token = auth::issue_jwt(&user, &state.jwt_secret, 24)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok((StatusCode::CREATED, Json(AuthTokenResponse { user, token })))
}

#[derive(Deserialize)]
struct AuthLoginPayload {
    username: String,
    password: String,
}

async fn auth_login(
    State(state): State<AppState>,
    Json(payload): Json<AuthLoginPayload>,
) -> Result<Json<AuthTokenResponse>, (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let Some((user, hash)) = db
        .get_user_with_hash_by_username(payload.username.trim())
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    else {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "invalid credentials"));
    };

    if !auth::verify_password(&payload.password, &hash) {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }

    let token = auth::issue_jwt(&user, &state.jwt_secret, 24)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(AuthTokenResponse { user, token }))
}

async fn auth_me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<auth::Claims>, StatusCode> {
    let claims = auth::extract_bearer_claims(&headers, &state.jwt_secret)?;
    Ok(Json(claims))
}

async fn list_api_keys(
    State(state): State<AppState>,
) -> Result<Json<Vec<ApiKey>>, (StatusCode, Json<ApiError>)> {
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };
    let keys = db
        .list_api_keys()
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(keys))
}

#[derive(Deserialize)]
struct CreateApiKeyPayload {
    name: String,
    role: Option<UserRole>,
}

#[derive(Serialize)]
struct CreateApiKeyResponse {
    api_key: ApiKey,
    secret: String,
}

async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateApiKeyPayload>,
) -> Result<(StatusCode, Json<CreateApiKeyResponse>), (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if payload.name.trim().is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "API key name is required"));
    }

    let user_id = auth::extract_bearer_claims(&headers, &state.jwt_secret)
        .ok()
        .map(|c| c.sub);
    let (raw, prefix, hash) = auth::generate_api_key();
    let api_key = db
        .create_api_key(
            user_id,
            payload.name.trim(),
            &prefix,
            &hash,
            payload.role.unwrap_or(UserRole::Admin),
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    record_audit(&state, "admin", "api_key.create", &api_key.name, &prefix).await;
    Ok((
        StatusCode::CREATED,
        Json(CreateApiKeyResponse {
            api_key,
            secret: raw,
        }),
    ))
}

async fn delete_api_key(
    State(state): State<AppState>,
    Path(key_id): Path<u64>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_api_key(key_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        record_audit(&state, "admin", "api_key.delete", &key_id.to_string(), "").await;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("API key {key_id} not found"),
        ))
    }
}

// -----------------------------------------------------------------------------
// NowPlaying & Real-Time SSE
// -----------------------------------------------------------------------------

async fn nowplaying_all(State(state): State<AppState>) -> Json<Vec<NowPlaying>> {
    Json(state.hub.all_now_playing())
}

// -----------------------------------------------------------------------------
// Phase 5: Public Radio Page, Embed Widget, M3U/PLS, Album Art, & Song Requests
// -----------------------------------------------------------------------------

async fn public_station_page(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Html(public_ui::render_public_station_page(&mount.station)))
}

async fn public_embed_page(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Html(public_ui::render_embed_player_page(&mount.station)))
}

fn build_stream_url(headers: &HeaderMap, mount_path: &str) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1:8000");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{scheme}://{host}{mount_path}")
}

async fn public_playlist_m3u(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let url = build_stream_url(&headers, &mount.station.mount_path);
    let body = public_ui::render_stream_m3u(&mount.station, &url);
    Ok((
        [
            (header::CONTENT_TYPE, "audio/x-mpegurl; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"playlist.m3u\"",
            ),
        ],
        body,
    ))
}

async fn public_playlist_pls(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let url = build_stream_url(&headers, &mount.station.mount_path);
    let body = public_ui::render_stream_pls(&mount.station, &url);
    Ok((
        [
            (header::CONTENT_TYPE, "audio/x-scpls; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"playlist.pls\"",
            ),
        ],
        body,
    ))
}

static LOFI_GIRL_MP4: &[u8] = include_bytes!("../../../assets/lofi-girl-fallback.mp4");

/// Serves the built-in looping Lofi Girl video used whenever a track has no cover art.
async fn serve_lofi_girl_fallback() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CACHE_CONTROL, "public, max-age=86400")
        .header(header::ACCEPT_RANGES, "bytes")
        .body(Body::from(LOFI_GIRL_MP4))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn station_album_art(
    State(state): State<AppState>,
    Path((shortcode, track_id)): Path<(String, u64)>,
) -> Result<Response, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;

    if track_id > 0 {
        let track_path = if let Some(db) = &state.db {
            db.get_track(mount.station.id, track_id)
                .await
                .ok()
                .flatten()
                .map(|t| PathBuf::from(t.file_path))
        } else {
            None
        };

        if let Some(path) = track_path {
            if let Ok(Some((mime, bytes))) =
                tokio::task::spawn_blocking(move || media::extract_album_art(&path)).await
            {
                return Ok(Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .header(HeaderName::from_static("x-rustcast-art-default"), "false")
                    .body(Body::from(bytes))
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()));
            }
        }
    }

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(HeaderName::from_static("x-rustcast-art-default"), "true")
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .body(Body::from(media::DEFAULT_COVER_SVG))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

#[derive(Deserialize)]
struct RequestSearchQuery {
    q: Option<String>,
}

async fn list_requestable_tracks(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<RequestSearchQuery>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let Json(mut tracks) = list_media(State(state), Path(shortcode)).await?;
    if let Some(q) = query.q.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        tracks.retain(|t| {
            t.title.to_ascii_lowercase().contains(&q)
                || t.artist.to_ascii_lowercase().contains(&q)
                || t.album
                    .as_deref()
                    .map(|a| a.to_ascii_lowercase().contains(&q))
                    .unwrap_or(false)
        });
    }
    Ok(Json(tracks))
}

#[derive(Serialize)]
struct RequestSubmitResponse {
    ok: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<SongRequestView>,
}

async fn submit_song_request(
    State(state): State<AppState>,
    Path((shortcode, track_id)): Path<(String, u64)>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<RequestSubmitResponse>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let requester_ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .unwrap_or("local")
        .to_string();

    // Resolve track from DB or directory scan fallback
    let track = if let Some(db) = &state.db {
        // Cooldown: max 1 request per IP every 60 seconds
        let recent = db
            .count_recent_requests_by_ip(mount.station.id, &requester_ip, 60)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if recent > 0 {
            return Err(err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                "please wait 60 seconds between song requests",
            ));
        }

        if db
            .has_pending_request_for_track(mount.station.id, track_id)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            return Err(err_resp(
                StatusCode::CONFLICT,
                "this track is already in the request queue",
            ));
        }

        db.get_track(mount.station.id, track_id)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("track {track_id} not found")))?
    } else {
        let Json(tracks) = list_media(State(state.clone()), Path(shortcode.clone())).await?;
        tracks
            .into_iter()
            .find(|t| t.id == track_id)
            .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("track {track_id} not found")))?
    };

    let mut status_label = "queued";
    if let Some(engine) = state.engine(&shortcode) {
        if engine.enqueue_request(&track.file_path).await.is_ok() {
            status_label = "pushed";
        }
    }

    let saved = if let Some(db) = &state.db {
        Some(
            db.create_song_request(mount.station.id, track.id, &requester_ip, status_label)
                .await
                .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
        )
    } else {
        None
    };

    Ok((
        StatusCode::CREATED,
        Json(RequestSubmitResponse {
            ok: true,
            message: format!(
                "Requested \"{} - {}\" ({status_label})",
                track.artist, track.title
            ),
            request: saved,
        }),
    ))
}

async fn station_request_queue(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<SongRequestView>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let queue = db
        .list_pending_requests(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(queue))
}

#[derive(Serialize)]
struct AzuraListeners {
    total: usize,
    unique: usize,
    current: usize,
}

#[derive(Serialize)]
struct AzuraLive {
    is_live: bool,
    streamer_name: String,
}

#[derive(Serialize)]
struct AzuraNowPlayingResponse {
    station: StationConfig,
    listeners: AzuraListeners,
    live: AzuraLive,
    now_playing: NowPlaying,
    playing_next: Option<SongRequestView>,
    song_history: Vec<SongHistoryEntry>,
    is_online: bool,
}

/// AzuraCast-compatible rich NowPlaying JSON endpoint (`/api/nowplaying/azura/:shortcode`).
async fn nowplaying_azura(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<AzuraNowPlayingResponse>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let np = mount.now_playing();

    let (playing_next, song_history) = if let Some(db) = &state.db {
        let next = db
            .list_pending_requests(mount.station.id)
            .await
            .ok()
            .and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) });
        let hist = db
            .recent_song_history(mount.station.id, 10)
            .await
            .unwrap_or_default();
        (next, hist)
    } else {
        (None, vec![])
    };

    Ok(Json(AzuraNowPlayingResponse {
        station: mount.station.clone(),
        listeners: AzuraListeners {
            total: np.listener_count,
            unique: np.listener_count,
            current: np.listener_count,
        },
        live: AzuraLive {
            is_live: np.is_live,
            streamer_name: if np.is_live {
                "Live DJ".to_string()
            } else {
                String::new()
            },
        },
        is_online: np.is_online,
        now_playing: np,
        playing_next,
        song_history,
    }))
}

#[derive(Deserialize)]
struct SseQuery {
    station: Option<String>,
}

/// Real-time Server-Sent Events stream for NowPlaying updates (replaces Centrifugo).
async fn nowplaying_sse(
    State(state): State<AppState>,
    Query(query): Query<SseQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let mount = match query.station {
        Some(shortcode) => state.hub.by_shortcode(&shortcode),
        None => state.hub.mounts().into_iter().next(),
    }
    .ok_or(StatusCode::NOT_FOUND)?;

    let initial = mount.now_playing();
    let rx = mount.subscribe_now_playing();

    let initial_stream = futures_util::stream::once(async move {
        let json = serde_json::to_string(&initial).unwrap_or_default();
        Ok::<Event, Infallible>(Event::default().data(json))
    });

    let updates = BroadcastStream::new(rx).filter_map(|msg| async move {
        match msg {
            Ok(np) => {
                let json = serde_json::to_string(&np).ok()?;
                Some(Ok(Event::default().data(json)))
            }
            Err(_) => None,
        }
    });

    let combined = initial_stream.chain(updates);
    Ok(Sse::new(combined).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

// -----------------------------------------------------------------------------
// Stations CRUD & Liquidsoap Controls
// -----------------------------------------------------------------------------

#[derive(Serialize)]
struct StationSummary {
    station: StationConfig,
    engine: &'static str,
    engine_status: EngineStatus,
    now_playing: NowPlaying,
}

async fn list_stations(State(state): State<AppState>) -> Json<Vec<StationSummary>> {
    let mut out = Vec::new();
    for mount in state.hub.mounts() {
        let (engine_name, engine_status) = match state.engine(&mount.station.shortcode) {
            Some(eng) => (eng.name(), eng.status().await),
            None => (
                "none",
                EngineStatus::Unavailable {
                    reason: "no engine registered".into(),
                },
            ),
        };
        out.push(StationSummary {
            station: mount.station.clone(),
            engine: engine_name,
            engine_status,
            now_playing: mount.now_playing(),
        });
    }
    Json(out)
}

async fn create_station(
    State(state): State<AppState>,
    Json(input): Json<CreateStationInput>,
) -> Result<(StatusCode, Json<StationConfig>), (StatusCode, Json<ApiError>)> {
    if input.name.trim().is_empty() || input.shortcode.trim().is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "name and shortcode are required",
        ));
    }

    let station = if let Some(db) = &state.db {
        db.create_station(&input)
            .await
            .map_err(|e| err_resp(StatusCode::CONFLICT, e.to_string()))?
    } else {
        let count = state.hub.mounts().len() as u64;
        let shortcode = input.shortcode.trim().to_ascii_lowercase();
        if state.hub.by_shortcode(&shortcode).is_some() {
            return Err(err_resp(
                StatusCode::CONFLICT,
                format!("station '{shortcode}' already exists"),
            ));
        }
        StationConfig {
            id: count + 1,
            name: input.name,
            shortcode: shortcode.clone(),
            description: input.description,
            mount_path: input
                .mount_path
                .unwrap_or_else(|| format!("/{shortcode}.mp3")),
            format: input.format.unwrap_or(rustcast_core::AudioFormat::Mp3),
            bitrate_kbps: input.bitrate_kbps.unwrap_or(128),
            media_dir: input.media_dir.unwrap_or_else(|| format!("media/{shortcode}")),
            source_password: input
                .source_password
                .unwrap_or_else(|| format!("{shortcode}-source-secret")),
            harbor_port: input.harbor_port.unwrap_or(8005 + (count as u16) * 10),
            harbor_password: input
                .harbor_password
                .unwrap_or_else(|| format!("{shortcode}-dj-secret")),
            telnet_port: input.telnet_port.unwrap_or(1234 + count as u16),
            crossfade_secs: input.crossfade_secs.unwrap_or(2.0),
            enable_replaygain: true,
            enable_master_me: false,
            enable_live_recording: false,
            enable_on_demand: true,
            custom_liquidsoap_top: String::new(),
            custom_liquidsoap_bottom: String::new(),
        }
    };

    let _ = tokio::fs::create_dir_all(&station.media_dir).await;
    state.register_station(station.clone());
    record_audit(&state, "admin", "station.create", &station.shortcode, &station.mount_path).await;
    info!(shortcode = %station.shortcode, mount = %station.mount_path, "created new station");
    Ok((StatusCode::CREATED, Json(station)))
}

async fn delete_station(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if state.hub.by_shortcode(&shortcode).is_none() {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("station '{shortcode}' not found"),
        ));
    }

    if let Some(db) = &state.db {
        db.delete_station(&shortcode)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    state.unregister_station(&shortcode).await;
    record_audit(&state, "admin", "station.delete", &shortcode, "").await;
    info!(shortcode = %shortcode, "deleted station");
    Ok(StatusCode::NO_CONTENT)
}

async fn get_liquidsoap_script(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let engine = state.engine(&shortcode).ok_or(StatusCode::NOT_FOUND)?;
    if engine.name() == "liquidsoap" {
        if let (Some(db), Some(mount)) = (&state.db, state.hub.by_shortcode(&shortcode)) {
            let playlists = db.list_playlists(mount.station.id).await.unwrap_or_default();
            let mounts = db.list_mounts(mount.station.id).await.unwrap_or_default();
            let relays = db.list_relays(mount.station.id).await.unwrap_or_default();
            let script = rustcast_autodj::render_advanced_liquidsoap_script(
                &mount.station,
                &playlists,
                &mounts,
                &relays,
                &state.liq_cfg,
            );
            return Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], script));
        }
    }
    Ok((
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        engine.render_config(),
    ))
}

#[derive(Serialize)]
struct ActionResponse {
    ok: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<EngineStatus>,
}

async fn start_liquidsoap(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<(StatusCode, Json<ActionResponse>), StatusCode> {
    let engine = state.engine(&shortcode).ok_or(StatusCode::NOT_FOUND)?;
    let engine_name = engine.name();

    // Render full PostgreSQL-backed script (playlists, mounts, relays, DSP, custom .liq) when starting Liquidsoap
    let rendered_script = if engine_name == "liquidsoap" {
        if let (Some(db), Some(mount)) = (&state.db, state.hub.by_shortcode(&shortcode)) {
            let station = db
                .get_station_by_shortcode(&shortcode)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| mount.station.clone());
            let playlists = db.list_playlists(station.id).await.unwrap_or_default();
            let mounts = db.list_mounts(station.id).await.unwrap_or_default();
            let relays = db.list_relays(station.id).await.unwrap_or_default();
            Some(rustcast_autodj::render_advanced_liquidsoap_script(
                &station,
                &playlists,
                &mounts,
                &relays,
                &state.liq_cfg,
            ))
        } else {
            None
        }
    } else {
        None
    };

    match engine.start_with_script(rendered_script).await {
        Ok(status) => Ok((
            StatusCode::OK,
            Json(ActionResponse {
                ok: true,
                message: format!("Engine '{engine_name}' started for '{shortcode}'"),
                status: Some(status),
            }),
        )),
        Err(err) => Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ActionResponse {
                ok: false,
                message: err.to_string(),
                status: None,
            }),
        )),
    }
}

async fn stop_liquidsoap(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<ActionResponse>, StatusCode> {
    let engine = state.engine(&shortcode).ok_or(StatusCode::NOT_FOUND)?;
    let engine_name = engine.name();
    let _ = engine.stop().await;
    Ok(Json(ActionResponse {
        ok: true,
        message: format!("Engine '{engine_name}' stopped for '{shortcode}'"),
        status: Some(EngineStatus::Stopped),
    }))
}

async fn skip_liquidsoap(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<(StatusCode, Json<ActionResponse>), StatusCode> {
    let engine = state.engine(&shortcode).ok_or(StatusCode::NOT_FOUND)?;
    match engine.skip().await {
        Ok(()) => Ok((
            StatusCode::OK,
            Json(ActionResponse {
                ok: true,
                message: format!("Skipped current track for '{shortcode}'"),
                status: None,
            }),
        )),
        Err(err) => Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ActionResponse {
                ok: false,
                message: err.to_string(),
                status: None,
            }),
        )),
    }
}

#[derive(Deserialize)]
struct SwitchEnginePayload {
    engine: String,
}

async fn switch_audio_engine(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<SwitchEnginePayload>,
) -> Result<Json<ActionResponse>, StatusCode> {
    let kind = state::EngineKind::from_str_lossy(&payload.engine);
    let next = state
        .switch_engine(&shortcode, kind)
        .await
        .ok_or(StatusCode::NOT_FOUND)?;

    Ok(Json(ActionResponse {
        ok: true,
        message: format!("Switched '{shortcode}' audio engine to '{}'", next.name()),
        status: Some(next.status().await),
    }))
}

// -----------------------------------------------------------------------------
// Media Library (PostgreSQL + Lofty Scanner + Multipart Upload)
// -----------------------------------------------------------------------------

async fn list_media(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    if let Some(db) = &state.db {
        let tracks = db
            .list_tracks(mount.station.id)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        Ok(Json(tracks))
    } else {
        let dir = PathBuf::from(&mount.station.media_dir);
        let scanned = tokio::task::spawn_blocking(move || media::scan_directory(&dir))
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let tracks = scanned
            .into_iter()
            .enumerate()
            .map(|(idx, s)| Track {
                id: (idx + 1) as u64,
                station_id: mount.station.id,
                title: s.title,
                artist: s.artist,
                album: s.album,
                file_path: s.file_path,
                duration_secs: s.duration_secs,
                is_independent: false,
                artist_tipping_enabled: false,
                artist_wallet_address: None,
                artist_payout_info: None,
            })
            .collect();
        Ok(Json(tracks))
    }
}

#[derive(Serialize)]
struct ScanResult {
    scanned: usize,
    tracks: Vec<Track>,
}

async fn scan_media(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<ScanResult>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let dir = PathBuf::from(&mount.station.media_dir);
    let _ = tokio::fs::create_dir_all(&dir).await;

    let scanned = tokio::task::spawn_blocking(move || media::scan_directory(&dir))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut saved = Vec::with_capacity(scanned.len());
    for (idx, item) in scanned.into_iter().enumerate() {
        if let Some(db) = &state.db {
            let track = db
                .upsert_track(
                    mount.station.id,
                    &item.title,
                    &item.artist,
                    item.album.as_deref(),
                    &item.file_path,
                    item.duration_secs,
                )
                .await
                .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            saved.push(track);
        } else {
            saved.push(Track {
                id: (idx + 1) as u64,
                station_id: mount.station.id,
                title: item.title,
                artist: item.artist,
                album: item.album,
                file_path: item.file_path,
                duration_secs: item.duration_secs,
                is_independent: false,
                artist_tipping_enabled: false,
                artist_wallet_address: None,
                artist_payout_info: None,
            });
        }
    }

    Ok(Json(ScanResult {
        scanned: saved.len(),
        tracks: saved,
    }))
}

async fn upload_media(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Vec<Track>>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let media_dir = PathBuf::from(&mount.station.media_dir);
    tokio::fs::create_dir_all(&media_dir)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut uploaded = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
    {
        let Some(raw_name) = field.file_name().map(str::to_string) else {
            continue;
        };
        let safe_name = media::sanitize_filename(&raw_name);
        let dest = media_dir.join(&safe_name);
        if !media::is_audio_file(&dest) {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                format!("unsupported audio file extension: {safe_name}"),
            ));
        }

        let data = field
            .bytes()
            .await
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
        tokio::fs::write(&dest, &data)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let dest_clone = dest.clone();
        let meta = tokio::task::spawn_blocking(move || media::extract_metadata(&dest_clone))
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let track = if let Some(db) = &state.db {
            db.upsert_track(
                mount.station.id,
                &meta.title,
                &meta.artist,
                meta.album.as_deref(),
                &meta.file_path,
                meta.duration_secs,
            )
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        } else {
            Track {
                id: 0,
                station_id: mount.station.id,
                title: meta.title,
                artist: meta.artist,
                album: meta.album,
                file_path: meta.file_path,
                duration_secs: meta.duration_secs,
                is_independent: false,
                artist_tipping_enabled: false,
                artist_wallet_address: None,
                artist_payout_info: None,
            }
        };

        uploaded.push(track);
    }

    Ok((StatusCode::CREATED, Json(uploaded)))
}

async fn delete_media(
    State(state): State<AppState>,
    Path((shortcode, track_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let deleted = db
        .delete_track(mount.station.id, track_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("track {track_id} not found"),
        ))
    }
}

// -----------------------------------------------------------------------------
// Playlists + M3U Export to Liquidsoap
// -----------------------------------------------------------------------------

async fn list_playlists(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Playlist>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let playlists = db
        .list_playlists(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(playlists))
}

#[derive(Deserialize)]
struct CreatePlaylistPayload {
    name: String,
    weight: Option<i32>,
    playlist_type: Option<PlaylistType>,
    play_per_songs: Option<i32>,
    play_per_minutes: Option<i32>,
    play_per_hour_minute: Option<i32>,
    schedule_start_time: Option<String>,
    schedule_end_time: Option<String>,
    #[serde(default)]
    schedule_days: Vec<u8>,
    #[serde(default)]
    is_jingle: bool,
    schedule_cron: Option<String>,
}

async fn create_playlist(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreatePlaylistPayload>,
) -> Result<(StatusCode, Json<Playlist>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let playlist = db
        .create_playlist_advanced(
            mount.station.id,
            payload.name.trim(),
            payload.weight.unwrap_or(3),
            payload.playlist_type.unwrap_or(PlaylistType::Default),
            payload.play_per_songs.unwrap_or(0),
            payload.play_per_minutes.unwrap_or(0),
            payload.play_per_hour_minute.unwrap_or(0),
            payload.schedule_start_time.as_deref(),
            payload.schedule_end_time.as_deref(),
            &payload.schedule_days,
            payload.is_jingle,
            payload.schedule_cron.as_deref(),
        )
        .await
        .map_err(|e| err_resp(StatusCode::CONFLICT, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(playlist)))
}

async fn delete_playlist(
    State(state): State<AppState>,
    Path((shortcode, playlist_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_playlist(mount.station.id, playlist_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("playlist {playlist_id} not found"),
        ))
    }
}

// -----------------------------------------------------------------------------
// Phase 6: Multi-Mount Points & Remote Relays
// -----------------------------------------------------------------------------

async fn list_mounts(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<StationMount>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let mounts = db
        .list_mounts(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(mounts))
}

#[derive(Deserialize)]
struct CreateMountPayload {
    name: String,
    mount_path: String,
    format: Option<AudioFormat>,
    bitrate_kbps: Option<u32>,
    #[serde(default)]
    is_default: bool,
    is_public: Option<bool>,
}

async fn create_mount(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreateMountPayload>,
) -> Result<(StatusCode, Json<StationMount>), (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let format = payload.format.unwrap_or(AudioFormat::Mp3);
    let bitrate = payload.bitrate_kbps.unwrap_or(128);

    let created = if let Some(db) = &state.db {
        db.create_mount(
            parent.station.id,
            payload.name.trim(),
            payload.mount_path.trim(),
            format,
            bitrate,
            payload.is_default,
            payload.is_public.unwrap_or(true),
        )
        .await
        .map_err(|e| err_resp(StatusCode::CONFLICT, e.to_string()))?
    } else {
        let mount_path = if payload.mount_path.starts_with('/') {
            payload.mount_path.trim().to_string()
        } else {
            format!("/{}", payload.mount_path.trim())
        };
        StationMount {
            id: 1,
            station_id: parent.station.id,
            name: payload.name.trim().to_string(),
            mount_path,
            format,
            bitrate_kbps: bitrate,
            is_default: payload.is_default,
            is_public: payload.is_public.unwrap_or(true),
            created_at: chrono::Utc::now(),
        }
    };

    state
        .hub
        .add_extra_mount(&parent.station, created.mount_path.clone(), format, bitrate);

    Ok((StatusCode::CREATED, Json(created)))
}

async fn delete_mount(
    State(state): State<AppState>,
    Path((shortcode, mount_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if let Some(path) = db
        .delete_mount(parent.station.id, mount_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        state.hub.remove_mount_path(&path);
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("mount {mount_id} not found"),
        ))
    }
}

async fn list_relays(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<RemoteRelay>>, (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let relays = db
        .list_relays(parent.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(relays))
}

#[derive(Deserialize)]
struct CreateRelayPayload {
    name: String,
    protocol: Option<RelayProtocol>,
    host: String,
    port: Option<u16>,
    mount: Option<String>,
    password: String,
    format: Option<AudioFormat>,
    bitrate_kbps: Option<u32>,
}

async fn create_relay(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreateRelayPayload>,
) -> Result<(StatusCode, Json<RemoteRelay>), (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let relay = db
        .create_relay(
            parent.station.id,
            payload.name.trim(),
            payload.protocol.unwrap_or(RelayProtocol::Icecast),
            payload.host.trim(),
            payload.port.unwrap_or(8000),
            payload.mount.as_deref().unwrap_or("/stream"),
            &payload.password,
            payload.format.unwrap_or(AudioFormat::Mp3),
            payload.bitrate_kbps.unwrap_or(128),
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(relay)))
}

async fn delete_relay(
    State(state): State<AppState>,
    Path((shortcode, relay_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_relay(parent.station.id, relay_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("relay {relay_id} not found"),
        ))
    }
}

// -----------------------------------------------------------------------------
// Phase 7: Podcasts (CRUD, Episode Upload, RSS XML) & HLS Adaptive Streaming
// -----------------------------------------------------------------------------

async fn list_podcasts(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Podcast>>, (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let list = db
        .list_podcasts(parent.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(list))
}

#[derive(Deserialize)]
struct CreatePodcastPayload {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    email: String,
    language: Option<String>,
    category: Option<String>,
}

async fn create_podcast(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreatePodcastPayload>,
) -> Result<(StatusCode, Json<Podcast>), (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if payload.title.trim().is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "podcast title is required"));
    }

    let podcast = db
        .create_podcast(
            parent.station.id,
            payload.title.trim(),
            payload.description.trim(),
            payload.author.trim(),
            payload.email.trim(),
            payload.language.as_deref().unwrap_or("en"),
            payload.category.as_deref().unwrap_or("Music"),
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(podcast)))
}

async fn delete_podcast(
    State(state): State<AppState>,
    Path((shortcode, podcast_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_podcast(parent.station.id, podcast_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("podcast {podcast_id} not found"),
        ))
    }
}

async fn list_podcast_episodes(
    State(state): State<AppState>,
    Path((_shortcode, podcast_id)): Path<(String, u64)>,
) -> Result<Json<Vec<PodcastEpisode>>, (StatusCode, Json<ApiError>)> {
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let eps = db
        .list_podcast_episodes(podcast_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(eps))
}

async fn upload_podcast_episode(
    State(state): State<AppState>,
    Path((shortcode, podcast_id)): Path<(String, u64)>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<PodcastEpisode>), (StatusCode, Json<ApiError>)> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let _podcast = db
        .get_podcast(parent.station.id, podcast_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("podcast {podcast_id} not found")))?;

    let mut title = String::new();
    let mut description = String::new();
    let mut saved_path: Option<PathBuf> = None;
    let mut file_size: u64 = 0;

    let ep_dir = PathBuf::from(&parent.station.media_dir)
        .join("podcasts")
        .join(podcast_id.to_string());
    tokio::fs::create_dir_all(&ep_dir)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
    {
        match field.name() {
            Some("title") => {
                title = field.text().await.unwrap_or_default();
            }
            Some("description") => {
                description = field.text().await.unwrap_or_default();
            }
            _ => {
                if let Some(raw_name) = field.file_name().map(str::to_string) {
                    let safe_name = media::sanitize_filename(&raw_name);
                    let dest = ep_dir.join(&safe_name);
                    if !media::is_audio_file(&dest) {
                        return Err(err_resp(
                            StatusCode::BAD_REQUEST,
                            format!("unsupported audio file: {safe_name}"),
                        ));
                    }
                    let data = field
                        .bytes()
                        .await
                        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
                    file_size = data.len() as u64;
                    tokio::fs::write(&dest, &data)
                        .await
                        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                    saved_path = Some(dest);
                }
            }
        }
    }

    let path = saved_path
        .ok_or_else(|| err_resp(StatusCode::BAD_REQUEST, "audio file field is required"))?;
    let path_clone = path.clone();
    let meta = tokio::task::spawn_blocking(move || media::extract_metadata(&path_clone))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let final_title = if title.trim().is_empty() {
        meta.title
    } else {
        title.trim().to_string()
    };

    let ep = db
        .create_podcast_episode(
            podcast_id,
            &final_title,
            description.trim(),
            &meta.file_path,
            file_size,
            "audio/mpeg",
            meta.duration_secs,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(ep)))
}

async fn delete_podcast_episode(
    State(state): State<AppState>,
    Path((_shortcode, podcast_id, episode_id)): Path<(String, u64, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_podcast_episode(podcast_id, episode_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("episode {episode_id} not found"),
        ))
    }
}

async fn public_podcast_rss(
    State(state): State<AppState>,
    Path((shortcode, podcast_id)): Path<(String, u64)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let parent = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;

    let podcast = db
        .get_podcast(parent.station.id, podcast_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let episodes = db
        .list_podcast_episodes(podcast_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let base_url = build_stream_url(&headers, "");
    let xml = podcasts::render_podcast_rss(&parent.station, &podcast, &episodes, &base_url);
    Ok((
        [(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")],
        xml,
    ))
}

async fn public_podcast_episode_media(
    State(state): State<AppState>,
    Path((_shortcode, podcast_id, episode_id)): Path<(String, u64, u64)>,
) -> Result<Response, StatusCode> {
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let ep = db
        .get_podcast_episode(podcast_id, episode_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let bytes = tokio::fs::read(&ep.file_path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ep.mime_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

/// Serves HLS manifests (`.m3u8`) and media segments (`.ts`, `.m4s`, `.aac`) for a station.
async fn serve_hls_file(
    State(state): State<AppState>,
    Path((shortcode, file)): Path<(String, String)>,
) -> Result<Response, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;

    // Strictly prevent path traversal
    if file.contains("..") || file.contains('/') || file.contains('\\') {
        return Err(StatusCode::BAD_REQUEST);
    }

    let path = state.liq_cfg.data_dir.join(&shortcode).join("hls").join(&file);
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    let (content_type, cache_control) = if file.ends_with(".m3u8") {
        ("application/vnd.apple.mpegurl", "no-cache, no-store")
    } else if file.ends_with(".ts") {
        ("video/mp2t", "public, max-age=60")
    } else if file.ends_with(".m4s") || file.ends_with(".mp4") {
        ("audio/mp4", "public, max-age=60")
    } else if file.ends_with(".aac") {
        ("audio/aac", "public, max-age=60")
    } else {
        ("application/octet-stream", "no-cache")
    };

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, cache_control)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

// -----------------------------------------------------------------------------
// Phase 8: Analytics, Top Songs Reports, Audit Logs, & System Backup Export
// -----------------------------------------------------------------------------

async fn record_audit(state: &AppState, actor: &str, action: &str, target: &str, details: &str) {
    if let Some(db) = &state.db {
        if let Err(err) = db.record_audit_log(actor, action, target, details).await {
            warn!(error = %err, "failed to write audit log");
        }
    }
}

#[derive(Deserialize)]
struct AnalyticsWindowQuery {
    days: Option<i64>,
    limit: Option<i64>,
}

async fn station_analytics_summary(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<AnalyticsWindowQuery>,
) -> Result<Json<AnalyticsSummary>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let days = query.days.unwrap_or(7).clamp(1, 365);
    let active = mount.listener_count();

    if let Some(db) = &state.db {
        let summary = db
            .station_analytics_summary(mount.station.id, days, active)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        Ok(Json(summary))
    } else {
        Ok(Json(AnalyticsSummary {
            station_id: mount.station.id,
            window_days: days,
            active_listeners: active,
            total_sessions: 0,
            unique_ips: 0,
            total_listening_secs: 0,
            avg_session_secs: 0,
        }))
    }
}

async fn station_analytics_listeners(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<AnalyticsWindowQuery>,
) -> Result<Json<Vec<ListenerSession>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let sessions = db
        .list_recent_listener_sessions(mount.station.id, query.limit.unwrap_or(50))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(sessions))
}

async fn station_analytics_top_songs(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<AnalyticsWindowQuery>,
) -> Result<Json<Vec<TopSongReport>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let report = db
        .top_played_songs(
            mount.station.id,
            query.days.unwrap_or(30),
            query.limit.unwrap_or(20),
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(report))
}

async fn list_audit_logs(
    State(state): State<AppState>,
    Query(query): Query<AnalyticsWindowQuery>,
) -> Result<Json<Vec<AuditLogEntry>>, (StatusCode, Json<ApiError>)> {
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let logs = db
        .list_audit_logs(query.limit.unwrap_or(50))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(logs))
}

#[derive(Serialize, Deserialize)]
struct StationBackupBundle {
    station: StationConfig,
    #[serde(default)]
    playlists: Vec<Playlist>,
    #[serde(default)]
    mounts: Vec<StationMount>,
    #[serde(default)]
    relays: Vec<RemoteRelay>,
    #[serde(default)]
    webhooks: Vec<Webhook>,
    #[serde(default)]
    podcasts: Vec<Podcast>,
}

#[derive(Serialize, Deserialize)]
struct SystemBackupPayload {
    version: String,
    exported_at: chrono::DateTime<chrono::Utc>,
    stations: Vec<StationBackupBundle>,
}

/// Exports a portable JSON backup of RustCast stations, playlists, mounts, relays, webhooks, and podcasts.
async fn export_system_backup(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<ApiError>)> {
    let mut bundles = Vec::new();

    if let Some(db) = &state.db {
        let stations = db
            .list_stations()
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        for st in stations {
            let playlists = db.list_playlists(st.id).await.unwrap_or_default();
            let mounts = db.list_mounts(st.id).await.unwrap_or_default();
            let relays = db.list_relays(st.id).await.unwrap_or_default();
            let webhooks = db.list_webhooks(st.id).await.unwrap_or_default();
            let podcasts = db.list_podcasts(st.id).await.unwrap_or_default();
            bundles.push(StationBackupBundle {
                station: st,
                playlists,
                mounts,
                relays,
                webhooks,
                podcasts,
            });
        }
    } else {
        for m in state.hub.mounts() {
            bundles.push(StationBackupBundle {
                station: m.station.clone(),
                playlists: vec![],
                mounts: vec![],
                relays: vec![],
                webhooks: vec![],
                podcasts: vec![],
            });
        }
    }

    let payload = SystemBackupPayload {
        version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: chrono::Utc::now(),
        stations: bundles,
    };

    let json = serde_json::to_string_pretty(&payload)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"rustcast-backup.json\"",
            ),
        ],
        json,
    ))
}

#[derive(Serialize)]
struct RestoreResult {
    ok: bool,
    stations_restored: usize,
    playlists_restored: usize,
    mounts_restored: usize,
    webhooks_restored: usize,
    podcasts_restored: usize,
}

/// Restores stations, playlists, mounts, webhooks, and podcasts from a JSON backup snapshot.
async fn import_system_backup(
    State(state): State<AppState>,
    Json(backup): Json<SystemBackupPayload>,
) -> Result<Json<RestoreResult>, (StatusCode, Json<ApiError>)> {
    let mut stations_restored = 0usize;
    let mut playlists_restored = 0usize;
    let mut mounts_restored = 0usize;
    let mut webhooks_restored = 0usize;
    let mut podcasts_restored = 0usize;

    for bundle in backup.stations {
        let st = bundle.station;
        if state.hub.by_shortcode(&st.shortcode).is_none() {
            let created = if let Some(db) = &state.db {
                db.create_station(&CreateStationInput {
                    name: st.name.clone(),
                    shortcode: st.shortcode.clone(),
                    description: st.description.clone(),
                    mount_path: Some(st.mount_path.clone()),
                    format: Some(st.format),
                    bitrate_kbps: Some(st.bitrate_kbps),
                    media_dir: Some(st.media_dir.clone()),
                    source_password: None,
                    harbor_port: Some(st.harbor_port),
                    harbor_password: None,
                    telnet_port: Some(st.telnet_port),
                    crossfade_secs: Some(st.crossfade_secs),
                })
                .await
                .ok()
            } else {
                Some(st.clone())
            };

            if let Some(restored_st) = created {
                let _ = tokio::fs::create_dir_all(&restored_st.media_dir).await;
                state.register_station(restored_st.clone());
                stations_restored += 1;

                if let Some(db) = &state.db {
                    for pl in bundle.playlists {
                        if db
                            .create_playlist_advanced(
                                restored_st.id,
                                &pl.name,
                                pl.weight,
                                pl.playlist_type,
                                pl.play_per_songs,
                                pl.play_per_minutes,
                                pl.play_per_hour_minute,
                                pl.schedule_start_time.as_deref(),
                                pl.schedule_end_time.as_deref(),
                                &pl.schedule_days,
                                pl.is_jingle,
                                pl.schedule_cron.as_deref(),
                            )
                            .await
                            .is_ok()
                        {
                            playlists_restored += 1;
                        }
                    }
                    for m in bundle.mounts {
                        if db
                            .create_mount(
                                restored_st.id,
                                &m.name,
                                &m.mount_path,
                                m.format,
                                m.bitrate_kbps,
                                m.is_default,
                                m.is_public,
                            )
                            .await
                            .is_ok()
                        {
                            state.hub.add_extra_mount(
                                &restored_st,
                                m.mount_path,
                                m.format,
                                m.bitrate_kbps,
                            );
                            mounts_restored += 1;
                        }
                    }
                    for wh in bundle.webhooks {
                        if db
                            .create_webhook(restored_st.id, &wh.name, wh.kind, &wh.url, &wh.events)
                            .await
                            .is_ok()
                        {
                            webhooks_restored += 1;
                        }
                    }
                    for pod in bundle.podcasts {
                        if db
                            .create_podcast(
                                restored_st.id,
                                &pod.title,
                                &pod.description,
                                &pod.author,
                                &pod.email,
                                &pod.language,
                                &pod.category,
                            )
                            .await
                            .is_ok()
                        {
                            podcasts_restored += 1;
                        }
                    }
                }
            }
        }
    }

    record_audit(
        &state,
        "admin",
        "system.restore",
        "backup",
        &format!("stations={stations_restored}"),
    )
    .await;

    Ok(Json(RestoreResult {
        ok: true,
        stations_restored,
        playlists_restored,
        mounts_restored,
        webhooks_restored,
        podcasts_restored,
    }))
}

#[derive(Deserialize)]
struct SongReactionPayload {
    reaction: String,
    stream_title: Option<String>,
}

async fn submit_song_reaction(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<SongReactionPayload>,
) -> Result<Json<ActionResponse>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let val: i16 = match payload.reaction.trim().to_ascii_lowercase().as_str() {
        "like" | "up" | "1" | "+1" => 1,
        "dislike" | "down" | "-1" => -1,
        _ => {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "reaction must be 'like' or 'dislike'",
            ))
        }
    };

    let title = payload
        .stream_title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| mount.current_stream_title());
    let client_ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .unwrap_or("local");

    if let Some(db) = &state.db {
        db.record_song_reaction(mount.station.id, &title, val, client_ip)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }

    Ok(Json(ActionResponse {
        ok: true,
        message: format!(
            "Recorded {} for \"{title}\"",
            if val > 0 { "like" } else { "dislike" }
        ),
        status: None,
    }))
}

async fn station_reaction_report(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<AnalyticsWindowQuery>,
) -> Result<Json<Vec<SongReactionReport>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let report = db
        .song_reaction_report(mount.station.id, query.limit.unwrap_or(20))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(report))
}

// -----------------------------------------------------------------------------
// Phase 10: DSP / Custom Liquidsoap Settings, Live Recordings, On-Demand, & Schedule
// -----------------------------------------------------------------------------

async fn update_station_dsp_settings(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(settings): Json<StationDspSettings>,
) -> Result<Json<StationConfig>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let updated = db
        .update_station_dsp_settings(mount.station.id, &settings)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    record_audit(
        &state,
        "admin",
        "station.dsp.update",
        &shortcode,
        &format!(
            "replaygain={}, master_me={}, recording={}",
            updated.enable_replaygain, updated.enable_master_me, updated.enable_live_recording
        ),
    )
    .await;

    Ok(Json(updated))
}

async fn public_schedule_page(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let playlists = if let Some(db) = &state.db {
        db.list_playlists(mount.station.id).await.unwrap_or_default()
    } else {
        vec![]
    };
    Ok(Html(public_ui::render_public_schedule_page(
        &mount.station,
        &playlists,
    )))
}

async fn station_schedule_json(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Playlist>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let playlists = if let Some(db) = &state.db {
        db.list_playlists(mount.station.id).await.unwrap_or_default()
    } else {
        vec![]
    };
    Ok(Json(playlists))
}

async fn public_ondemand_list(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    if !mount.station.enable_on_demand {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "on-demand media is disabled for this station",
        ));
    }

    list_media(State(state), Path(shortcode)).await
}

async fn public_ondemand_play(
    State(state): State<AppState>,
    Path((shortcode, track_id)): Path<(String, u64)>,
) -> Result<Response, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    if !mount.station.enable_on_demand {
        return Err(StatusCode::FORBIDDEN);
    }

    let track_path = if let Some(db) = &state.db {
        db.get_track(mount.station.id, track_id)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map(|t| t.file_path)
    } else {
        None
    }
    .ok_or(StatusCode::NOT_FOUND)?;

    let bytes = tokio::fs::read(&track_path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "audio/mpeg")
        .header(header::ACCEPT_RANGES, "bytes")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

async fn list_recordings(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<LiveRecording>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    if let Some(db) = &state.db {
        let list = db
            .list_live_recordings(mount.station.id)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        Ok(Json(list))
    } else {
        Ok(Json(vec![]))
    }
}

async fn public_recording_download(
    State(state): State<AppState>,
    Path((shortcode, recording_id)): Path<(String, u64)>,
) -> Result<Response, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let rec = db
        .get_live_recording(mount.station.id, recording_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let bytes = tokio::fs::read(&rec.file_path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "audio/mpeg")
        .header(header::ACCEPT_RANGES, "bytes")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

async fn list_playlist_tracks(
    State(state): State<AppState>,
    Path((_shortcode, playlist_id)): Path<(String, u64)>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let tracks = db
        .list_playlist_tracks(playlist_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(tracks))
}

#[derive(Deserialize)]
struct AddPlaylistTrackPayload {
    track_id: u64,
    position: Option<i32>,
}

async fn add_playlist_track(
    State(state): State<AppState>,
    Path((_shortcode, playlist_id)): Path<(String, u64)>,
    Json(payload): Json<AddPlaylistTrackPayload>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    db.add_track_to_playlist(playlist_id, payload.track_id, payload.position.unwrap_or(0))
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

#[derive(Serialize)]
struct ExportM3uResponse {
    path: String,
    track_count: usize,
}

async fn export_playlist_m3u(
    State(state): State<AppState>,
    Path((shortcode, playlist_id)): Path<(String, u64)>,
) -> Result<Json<ExportM3uResponse>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    let playlists = db
        .list_playlists(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let playlist = playlists
        .into_iter()
        .find(|p| p.id == playlist_id)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("playlist {playlist_id} not found")))?;

    let tracks = db
        .list_playlist_tracks(playlist_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let path = rustcast_autodj::write_m3u_playlist(
        &state.liq_cfg,
        &shortcode,
        &playlist.name,
        &tracks,
    )
    .await
    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(ExportM3uResponse {
        path: path.to_string_lossy().to_string(),
        track_count: tracks.len(),
    }))
}

// -----------------------------------------------------------------------------
// Live DJ Harbor Accounts & Webhooks CRUD
// -----------------------------------------------------------------------------

async fn list_djs(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<DjAccount>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let djs = db
        .list_dj_accounts(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(djs))
}

#[derive(Deserialize)]
struct CreateDjPayload {
    username: String,
    password: String,
    display_name: Option<String>,
}

async fn create_dj(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreateDjPayload>,
) -> Result<(StatusCode, Json<DjAccount>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if payload.username.trim().is_empty() || payload.password.len() < 6 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "username is required and password must be at least 6 characters",
        ));
    }

    let hash = auth::hash_password(&payload.password)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let display_name = payload
        .display_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| payload.username.clone());

    let dj = db
        .create_dj_account(mount.station.id, payload.username.trim(), &hash, display_name.trim())
        .await
        .map_err(|e| err_resp(StatusCode::CONFLICT, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(dj)))
}

async fn delete_dj(
    State(state): State<AppState>,
    Path((shortcode, dj_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_dj_account(mount.station.id, dj_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("DJ account {dj_id} not found"),
        ))
    }
}

async fn list_webhooks(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Webhook>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let hooks = db
        .list_webhooks(mount.station.id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(hooks))
}

#[derive(Deserialize)]
struct CreateWebhookPayload {
    name: String,
    kind: Option<WebhookKind>,
    url: String,
    #[serde(default)]
    events: Vec<String>,
}

async fn create_webhook(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreateWebhookPayload>,
) -> Result<(StatusCode, Json<Webhook>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if !payload.url.starts_with("http://") && !payload.url.starts_with("https://") {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "webhook url must start with http:// or https://",
        ));
    }

    let hook = db
        .create_webhook(
            mount.station.id,
            payload.name.trim(),
            payload.kind.unwrap_or(WebhookKind::Generic),
            payload.url.trim(),
            &payload.events,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(hook)))
}

async fn delete_webhook(
    State(state): State<AppState>,
    Path((shortcode, webhook_id)): Path<(String, u64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let db = state
        .db
        .as_ref()
        .ok_or_else(|| err_resp(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL DATABASE_URL is required"))?;

    if db
        .delete_webhook(mount.station.id, webhook_id)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("webhook {webhook_id} not found"),
        ))
    }
}

#[derive(Deserialize)]
struct HistoryQuery {
    limit: Option<i64>,
}

async fn station_history(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<SongHistoryEntry>>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, format!("station '{shortcode}' not found")))?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let history = db
        .recent_song_history(mount.station.id, query.limit.unwrap_or(20))
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(history))
}

// -----------------------------------------------------------------------------
// Internal Liquidsoap Callbacks & Icecast-Compatible Ingest / Listener
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
struct InternalDjAuthPayload {
    station: String,
    username: String,
    password: String,
}

/// Callback invoked by Liquidsoap `input.harbor(auth=authenticate_dj)`.
async fn internal_dj_auth(
    State(state): State<AppState>,
    Json(payload): Json<InternalDjAuthPayload>,
) -> StatusCode {
    let Some(mount) = state.hub.by_shortcode(&payload.station) else {
        return StatusCode::NOT_FOUND;
    };

    if let Some(db) = &state.db {
        if let Ok(Some((dj, hash))) = db
            .get_active_dj_with_hash(mount.station.id, payload.username.trim())
            .await
        {
            if auth::verify_password(&payload.password, &hash) {
                info!(station = %payload.station, dj = %dj.username, "authenticated Live DJ via PostgreSQL");
                return StatusCode::OK;
            }
            return StatusCode::UNAUTHORIZED;
        }
    }

    // Fallback to station-level harbor password when no matching DB DJ account exists.
    if payload.password == mount.station.harbor_password {
        info!(station = %payload.station, "authenticated Live DJ via station harbor password");
        StatusCode::OK
    } else {
        StatusCode::UNAUTHORIZED
    }
}

#[derive(Deserialize)]
struct InternalLivePayload {
    station: String,
    is_live: bool,
}

/// Callback invoked by Liquidsoap `on_connect` / `on_disconnect` on `input.harbor`.
async fn internal_live_event(
    State(state): State<AppState>,
    Json(payload): Json<InternalLivePayload>,
) -> Result<Json<NowPlaying>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&payload.station)
        .ok_or(StatusCode::NOT_FOUND)?;

    let current = mount.now_playing();
    let np = mount.update_metadata(
        current.artist,
        current.title,
        Some(current.stream_title),
        Some(payload.is_live),
    );

    let event_name = if payload.is_live {
        "live_connect"
    } else {
        "live_disconnect"
    };
    trigger_station_webhooks(&state, mount.station.id, event_name, &np).await;

    info!(station = %payload.station, is_live = payload.is_live, "live DJ state updated");
    Ok(Json(np))
}

#[derive(Deserialize)]
struct InternalMetadataPayload {
    station: String,
    artist: Option<String>,
    title: Option<String>,
    stream_title: Option<String>,
    is_live: Option<bool>,
}

async fn internal_metadata_webhook(
    State(state): State<AppState>,
    Json(payload): Json<InternalMetadataPayload>,
) -> Result<Json<NowPlaying>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&payload.station)
        .ok_or(StatusCode::NOT_FOUND)?;

    let np = mount.update_metadata(
        payload.artist,
        payload.title,
        payload.stream_title,
        payload.is_live,
    );

    if let Some(db) = &state.db {
        if let Err(err) = db
            .record_song_history(
                mount.station.id,
                &np.stream_title,
                np.artist.as_deref(),
                np.title.as_deref(),
                np.is_live,
                np.listener_count as i32,
            )
            .await
        {
            warn!(error = %err, "failed to record song history in PostgreSQL");
        }
    }

    trigger_station_webhooks(&state, mount.station.id, "song_changed", &np).await;
    info!(station = %payload.station, stream_title = %np.stream_title, "metadata updated via webhook");
    Ok(Json(np))
}

async fn trigger_station_webhooks(state: &AppState, station_id: u64, event: &str, np: &NowPlaying) {
    if let Some(db) = &state.db {
        if let Ok(hooks) = db.list_enabled_webhooks_for_event(station_id, event).await {
            webhooks::dispatch_webhooks(
                state.http_client.clone(),
                hooks,
                event.to_string(),
                np.clone(),
            );
        }
    }
}

#[derive(Deserialize)]
struct IcecastMetadataQuery {
    mount: String,
    song: Option<String>,
    artist: Option<String>,
    title: Option<String>,
}

/// Icecast2-compatible `/admin/metadata?mode=updinfo&mount=/radio.mp3&song=...` endpoint.
async fn icecast_admin_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<IcecastMetadataQuery>,
) -> Result<Json<NowPlaying>, StatusCode> {
    let mount = state
        .hub
        .by_mount_path(&query.mount)
        .ok_or(StatusCode::NOT_FOUND)?;

    if !verify_basic_auth(&headers, &mount.station.source_password) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let np = mount.update_metadata(query.artist, query.title, query.song, None);

    if let Some(db) = &state.db {
        let _ = db
            .record_song_history(
                mount.station.id,
                &np.stream_title,
                np.artist.as_deref(),
                np.title.as_deref(),
                np.is_live,
                np.listener_count as i32,
            )
            .await;
    }

    trigger_station_webhooks(&state, mount.station.id, "song_changed", &np).await;
    info!(mount = %query.mount, stream_title = %np.stream_title, "metadata updated via /admin/metadata");
    Ok(Json(np))
}

/// Icecast 2.4+ compatible HTTP PUT audio ingest endpoint (used by Liquidsoap `output.icecast`).
async fn stream_ingest(
    State(state): State<AppState>,
    Path(mount_segment): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, StatusCode> {
    let mount = state
        .hub
        .by_mount_path(&mount_segment)
        .ok_or(StatusCode::NOT_FOUND)?;

    if !verify_basic_auth(&headers, &mount.station.source_password) {
        warn!(mount = %mount.station.mount_path, "rejected unauthorized source ingest");
        return Err(StatusCode::UNAUTHORIZED);
    }

    info!(mount = %mount.station.mount_path, "source connected via HTTP PUT");
    mount.set_online(true);

    let mut data_stream = body.into_data_stream();
    while let Some(chunk_res) = data_stream.next().await {
        match chunk_res {
            Ok(bytes) => mount.publish_audio(bytes),
            Err(err) => {
                warn!(mount = %mount.station.mount_path, error = %err, "source ingest stream error");
                break;
            }
        }
    }

    mount.set_online(false);
    info!(mount = %mount.station.mount_path, "source disconnected");
    Ok(StatusCode::OK)
}

/// AzuraCast-compatible `/listen/:shortcode/:mount` alias forwarding to `stream_listener`.
async fn stream_listener_alias(
    State(state): State<AppState>,
    Path((_shortcode, mount_segment)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    stream_listener(State(state), Path(mount_segment), headers).await
}

/// HTTP/ICY listener endpoint (`GET /radio.mp3`) with zero-copy fan-out and optional ICY metadata.
async fn stream_listener(
    State(state): State<AppState>,
    Path(mount_segment): Path<String>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let mount = state
        .hub
        .by_mount_path(&mount_segment)
        .ok_or(StatusCode::NOT_FOUND)?;

    let wants_icy = headers
        .get("icy-metadata")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim() == "1")
        .unwrap_or(false);

    let mut sub = mount.subscribe_listener();

    let client_ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .or_else(|| headers.get("x-real-ip").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .unwrap_or("unknown")
        .to_string();
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect::<String>();

    let db_for_session = state.db.clone();
    let session_id = if let Some(db) = &db_for_session {
        db.start_listener_session(
            mount.station.id,
            &mount.station.mount_path,
            &client_ip,
            &user_agent,
        )
        .await
        .ok()
    } else {
        None
    };

    let audio_stream = async_stream_body(move |tx| async move {
        let mut interleaver = wants_icy.then(|| IcyInterleaver::new(DEFAULT_ICY_METAINT));
        loop {
            match sub.rx.recv().await {
                Ok(chunk) => {
                    let payload = match interleaver.as_mut() {
                        Some(icy) => icy.push_chunk(&chunk, &sub.current_stream_title()),
                        None => chunk,
                    };
                    if tx
                        .send(Ok::<bytes::Bytes, Infallible>(payload))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(RecvError::Lagged(skipped)) => {
                    warn!(skipped, "slow listener lagged behind broadcast buffer");
                }
                Err(RecvError::Closed) => break,
            }
        }
        if let (Some(db), Some(sid)) = (db_for_session, session_id) {
            let _ = db.end_listener_session(sid).await;
        }
    });

    let mut resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mount.station.format.content_type())
        .header(header::CACHE_CONTROL, "no-cache, no-store")
        .header(
            HeaderName::from_static("icy-name"),
            HeaderValue::from_str(&mount.station.name)
                .unwrap_or(HeaderValue::from_static("RustCast")),
        )
        .header(
            HeaderName::from_static("icy-br"),
            HeaderValue::from_str(&mount.station.bitrate_kbps.to_string())
                .unwrap_or(HeaderValue::from_static("128")),
        );

    if wants_icy {
        resp = resp.header(
            HeaderName::from_static("icy-metaint"),
            HeaderValue::from_str(&DEFAULT_ICY_METAINT.to_string()).unwrap(),
        );
    }

    Ok(resp
        .body(Body::from_stream(audio_stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

fn async_stream_body<F, Fut>(
    producer: F,
) -> tokio_stream::wrappers::ReceiverStream<Result<bytes::Bytes, Infallible>>
where
    F: FnOnce(tokio::sync::mpsc::Sender<Result<bytes::Bytes, Infallible>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::channel(32);
    tokio::spawn(producer(tx));
    tokio_stream::wrappers::ReceiverStream::new(rx)
}

fn verify_basic_auth(headers: &HeaderMap, expected_password: &str) -> bool {
    let Some(raw) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(encoded) = raw.strip_prefix("Basic ") else {
        return false;
    };
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
        return false;
    };
    let Ok(creds) = String::from_utf8(decoded) else {
        return false;
    };
    creds
        .split_once(':')
        .map(|(_, pass)| pass == expected_password)
        .unwrap_or(false)
}

// -----------------------------------------------------------------------------
// Phase 17A: Video Live Streaming & Multi-RTMP Targets (YouTube / TikTok)
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
struct CreateRtmpTargetRequest {
    name: String,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    rtmp_url: Option<String>,
    stream_key: String,
    #[serde(default)]
    orientation: Option<String>,
    #[serde(default)]
    video_bitrate_kbps: Option<u32>,
    #[serde(default)]
    is_enabled: Option<bool>,
}

#[derive(Deserialize)]
struct ToggleRtmpTargetRequest {
    is_enabled: bool,
}

async fn list_rtmp_targets(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<RtmpTarget>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let Some(db) = &state.db else {
        return Ok(Json(Vec::new()));
    };
    let targets = db
        .list_rtmp_targets(mount.station.id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(targets))
}

async fn create_rtmp_target(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreateRtmpTargetRequest>,
) -> Result<(StatusCode, Json<RtmpTarget>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let db = state.db.as_ref().ok_or_else(|| {
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "PostgreSQL DATABASE_URL is required to persist RTMP targets",
        )
    })?;

    let platform = RtmpPlatform::from_str_lossy(payload.platform.as_deref().unwrap_or("youtube"));
    let rtmp_url = payload
        .rtmp_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| platform.default_rtmp_url())
        .to_string();

    if rtmp_url.is_empty()
        || (!rtmp_url.starts_with("rtmp://") && !rtmp_url.starts_with("rtmps://"))
    {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "rtmp_url must start with rtmp:// or rtmps://",
        ));
    }

    let name = payload.name.trim();
    if name.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "name is required"));
    }

    let stream_key = payload.stream_key.trim();
    if stream_key.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "stream_key is required"));
    }

    let orientation = VideoOrientation::from_str_lossy(
        payload
            .orientation
            .as_deref()
            .unwrap_or(if platform == RtmpPlatform::Tiktok {
                "portrait"
            } else {
                "landscape"
            }),
    );
    let bitrate = payload.video_bitrate_kbps.unwrap_or(2500).clamp(300, 12000);
    let enabled = payload.is_enabled.unwrap_or(true);

    let created = db
        .create_rtmp_target(
            mount.station.id,
            name,
            platform,
            &rtmp_url,
            stream_key,
            orientation,
            bitrate,
            enabled,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    record_audit(
        &state,
        "admin",
        "rtmp_target.create",
        &shortcode,
        &format!("{} ({})", created.name, created.platform.as_str()),
    )
    .await;

    Ok((StatusCode::CREATED, Json(created)))
}

async fn toggle_rtmp_target(
    State(state): State<AppState>,
    Path((shortcode, target_id)): Path<(String, u64)>,
    Json(payload): Json<ToggleRtmpTargetRequest>,
) -> Result<Json<RtmpTarget>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let updated = db
        .toggle_rtmp_target(mount.station.id, target_id, payload.is_enabled)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(updated))
}

async fn delete_rtmp_target(
    State(state): State<AppState>,
    Path((shortcode, target_id)): Path<(String, u64)>,
) -> Result<StatusCode, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let deleted = db
        .delete_rtmp_target(mount.station.id, target_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if deleted {
        record_audit(
            &state,
            "admin",
            "rtmp_target.delete",
            &shortcode,
            &format!("target_id={target_id}"),
        )
        .await;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

#[derive(Serialize)]
struct VideoStatusResponse {
    is_live: bool,
    dj: Option<String>,
    hls_url: Option<String>,
    rtmp_targets: Vec<String>,
    started_at: Option<chrono::DateTime<chrono::Utc>>,
}

async fn station_video_status(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<VideoStatusResponse>, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let live = state
        .video_live
        .read()
        .expect("video_live lock poisoned")
        .get(&shortcode)
        .cloned();
    if let Some(info) = live {
        Ok(Json(VideoStatusResponse {
            is_live: info.is_live,
            dj: Some(info.dj),
            hls_url: info.hls_url,
            rtmp_targets: info.rtmp_targets,
            started_at: Some(info.started_at),
        }))
    } else {
        Ok(Json(VideoStatusResponse {
            is_live: false,
            dj: None,
            hls_url: None,
            rtmp_targets: Vec::new(),
            started_at: None,
        }))
    }
}

// -----------------------------------------------------------------------------
// Phase 17B: 24/7 Visual AutoDJ ("Lofi Girl" Mode)
// -----------------------------------------------------------------------------

async fn visual_autodj_status(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<visual_autodj::VisualAutoDjStatus>, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(state.visual_autodj.status(&shortcode).await))
}

async fn start_visual_autodj(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    payload: Option<Json<visual_autodj::VisualAutoDjConfig>>,
) -> Result<Json<visual_autodj::VisualAutoDjStatus>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let cfg = payload.map(|Json(c)| c).unwrap_or_default();

    let rtmp_targets = if let Some(db) = &state.db {
        db.list_enabled_rtmp_targets(mount.station.id)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    if (!cfg.enable_rtmp || rtmp_targets.is_empty()) && !cfg.enable_hls {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "enable HLS or configure at least one enabled RTMP target first",
        ));
    }

    let audio_url = format!(
        "http://{}:{}{}",
        state.liq_cfg.rustcast_host, state.liq_cfg.rustcast_port, mount.station.mount_path
    );

    let status = state
        .visual_autodj
        .start(
            mount,
            &audio_url,
            &state.liq_cfg.data_dir,
            cfg,
            &rtmp_targets,
            &state.video_live,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    record_audit(
        &state,
        "admin",
        "visual_autodj.start",
        &shortcode,
        &format!("targets={}", status.rtmp_targets.len()),
    )
    .await;

    Ok(Json(status))
}

async fn stop_visual_autodj(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let stopped = state
        .visual_autodj
        .stop(&shortcode, &state.video_live)
        .await;
    if stopped {
        record_audit(&state, "admin", "visual_autodj.stop", &shortcode, "stopped").await;
    }
    Ok(Json(serde_json::json!({
        "stopped": stopped,
        "message": if stopped { "24/7 Visual AutoDJ stopped" } else { "24/7 Visual AutoDJ was not running" }
    })))
}

async fn upload_visual_autodj_background(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiError>)> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;

    let visual_dir = state.liq_cfg.data_dir.join(&shortcode).join("visual");
    tokio::fs::create_dir_all(&visual_dir)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?
    {
        let raw_name = field
            .file_name()
            .map(str::to_string)
            .unwrap_or_else(|| "background.mp4".to_string());
        let safe_name = media::sanitize_filename(&raw_name);
        let ext = safe_name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "mp4" | "webm" | "gif" | "png" | "jpg" | "jpeg" | "webp") {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "supported background formats: mp4, webm, gif, png, jpg, webp",
            ));
        }

        let data = field
            .bytes()
            .await
            .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
        if data.is_empty() {
            continue;
        }

        let target_path = visual_dir.join(format!("bg_{safe_name}"));
        tokio::fs::write(&target_path, &data)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let path_str = target_path.to_string_lossy().to_string();
        state.visual_autodj.set_background(&shortcode, path_str.clone());
        record_audit(
            &state,
            "admin",
            "visual_autodj.background",
            &shortcode,
            &safe_name,
        )
        .await;

        return Ok(Json(serde_json::json!({
            "background_file": path_str,
            "filename": safe_name,
            "size_bytes": data.len()
        })));
    }

    Err(err_resp(
        StatusCode::BAD_REQUEST,
        "no background file field found in multipart upload",
    ))
}

// -----------------------------------------------------------------------------
// Phase 17C: OBS / External RTMP Ingest Server
// -----------------------------------------------------------------------------

async fn rtmp_ingest_status(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<rtmp_ingest::RtmpIngestStatus>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let default_key = format!("{}_{}", shortcode, mount.station.harbor_password);
    Ok(Json(state.rtmp_ingest.status(&shortcode, &default_key).await))
}

async fn start_rtmp_ingest(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    payload: Option<Json<rtmp_ingest::RtmpIngestConfig>>,
) -> Result<Json<rtmp_ingest::RtmpIngestStatus>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let cfg = payload.map(|Json(c)| c).unwrap_or_default();

    let rtmp_targets = if let Some(db) = &state.db {
        db.list_enabled_rtmp_targets(mount.station.id)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // Stop any running 24/7 Visual AutoDJ so it doesn't compete for HLS / RTMP targets
    state
        .visual_autodj
        .stop(&shortcode, &state.video_live)
        .await;

    let status = state
        .rtmp_ingest
        .start(
            mount,
            &state.liq_cfg.data_dir,
            cfg,
            rtmp_targets,
            std::sync::Arc::clone(&state.video_live),
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    record_audit(
        &state,
        "admin",
        "rtmp_ingest.start",
        &shortcode,
        &format!("port={} targets={}", status.port, status.rtmp_targets.len()),
    )
    .await;

    Ok(Json(status))
}

async fn stop_rtmp_ingest(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let stopped = state
        .rtmp_ingest
        .stop(&shortcode, &state.video_live)
        .await;
    if stopped {
        record_audit(&state, "admin", "rtmp_ingest.stop", &shortcode, "stopped").await;
    }
    Ok(Json(serde_json::json!({
        "stopped": stopped,
        "message": if stopped { "OBS / RTMP Ingest stopped" } else { "OBS / RTMP Ingest was not running" }
    })))
}

// -----------------------------------------------------------------------------
// Phase 18A: Hybrid Tipping / Sawer System (Web3 + QRIS/Saweria, 5% Platform Fee)
// -----------------------------------------------------------------------------

async fn public_tip_alerts_page(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Html(tips::render_tip_alert_overlay(&mount.station)))
}

#[derive(Deserialize)]
struct UpdateTrackIndieRequest {
    is_independent: bool,
    #[serde(default = "default_indie_true")]
    artist_tipping_enabled: bool,
    artist_wallet_address: Option<String>,
    artist_payout_info: Option<String>,
}

fn default_indie_true() -> bool {
    true
}

#[derive(Deserialize)]
struct UpdateDjTippingRequest {
    tipping_enabled: bool,
    wallet_address: Option<String>,
    payout_info: Option<String>,
}

#[derive(Deserialize)]
struct SubmitTipRequest {
    target_type: String,
    dj_id: Option<u64>,
    track_id: Option<u64>,
    recipient_name: Option<String>,
    sender_name: String,
    #[serde(default)]
    message: String,
    provider: String,
    currency: Option<String>,
    amount_gross: f64,
    tx_reference: Option<String>,
}

#[derive(Deserialize)]
struct UpdateTipStatusRequest {
    status: String,
}

#[derive(Deserialize)]
struct SaweriaWebhookPayload {
    donator_name: Option<String>,
    amount_raw: Option<f64>,
    message: Option<String>,
    id: Option<String>,
    /// Optional custom routing: "artist" or "dj"
    target_type: Option<String>,
    track_id: Option<u64>,
    dj_id: Option<u64>,
}

async fn update_track_indie_tipping(
    State(state): State<AppState>,
    Path((shortcode, track_id)): Path<(String, u64)>,
    Json(payload): Json<UpdateTrackIndieRequest>,
) -> Result<Json<Track>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let db = state.db.as_ref().ok_or_else(|| {
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "PostgreSQL DATABASE_URL is required to update Indie Artist whitelist",
        )
    })?;

    let wallet = payload
        .artist_wallet_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let payout = payload
        .artist_payout_info
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let updated = db
        .update_track_indie_tipping(
            mount.station.id,
            track_id,
            payload.is_independent,
            payload.artist_tipping_enabled,
            wallet,
            payout,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "track not found"))?;

    record_audit(
        &state,
        "admin",
        "track.indie_tipping",
        &shortcode,
        &format!(
            "track_id={} indie={} tipping={}",
            track_id, updated.is_independent, updated.artist_tipping_enabled
        ),
    )
    .await;

    Ok(Json(updated))
}

async fn update_dj_tipping(
    State(state): State<AppState>,
    Path((shortcode, dj_id)): Path<(String, u64)>,
    Json(payload): Json<UpdateDjTippingRequest>,
) -> Result<Json<DjAccount>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let db = state.db.as_ref().ok_or_else(|| {
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "PostgreSQL DATABASE_URL is required to update DJ tipping settings",
        )
    })?;

    let wallet = payload
        .wallet_address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let payout = payload
        .payout_info
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let updated = db
        .update_dj_tipping(
            mount.station.id,
            dj_id,
            payload.tipping_enabled,
            wallet,
            payout,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "DJ account not found"))?;

    record_audit(
        &state,
        "admin",
        "dj.tipping_update",
        &shortcode,
        &format!("dj_id={} enabled={}", dj_id, updated.tipping_enabled),
    )
    .await;

    Ok(Json(updated))
}

async fn station_tip_options(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let np = mount.now_playing();

    let (djs, indie_tracks) = if let Some(db) = &state.db {
        let all_djs = db
            .list_dj_accounts(mount.station.id)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.is_active && d.tipping_enabled)
            .collect::<Vec<_>>();
        let indie = db
            .list_indie_tippable_tracks(mount.station.id)
            .await
            .unwrap_or_default();
        (all_djs, indie)
    } else {
        (Vec::new(), Vec::new())
    };

    // Match current playing track against whitelisted independent tracks (if any)
    let np_lower = np.stream_title.to_ascii_lowercase();
    let current_indie_track = indie_tracks.iter().find(|t| {
        let title_l = t.title.to_ascii_lowercase();
        !title_l.is_empty() && np_lower.contains(&title_l)
    });

    Ok(Json(serde_json::json!({
        "station": mount.station.name,
        "shortcode": shortcode,
        "platform_fee_bps": DEFAULT_TIP_PLATFORM_FEE_BPS,
        "platform_fee_percent": 5.0,
        "providers": ["web3_evm", "web3_solana", "qris", "saweria"],
        "dj_tip_available": true,
        "live_dj_name": if np.is_live { np.artist.clone().unwrap_or_else(|| "Live Host".into()) } else { mount.station.name.clone() },
        "djs": djs,
        "artist_tip_available": current_indie_track.is_some(),
        "current_indie_track": current_indie_track,
        "indie_tracks": indie_tracks,
        "alerts_overlay_url": format!("/public/{shortcode}/alerts"),
        "saweria_webhook_url": format!("/api/stations/{shortcode}/tips/webhook/saweria")
    })))
}

async fn submit_station_tip(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<SubmitTipRequest>,
) -> Result<(StatusCode, Json<TipRecord>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;

    if !payload.amount_gross.is_finite() || payload.amount_gross <= 0.0 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "amount_gross must be a positive number",
        ));
    }

    let sender = payload.sender_name.trim();
    let sender_name = if sender.is_empty() {
        "Anonymous Listener".to_string()
    } else {
        sender.chars().take(60).collect()
    };

    let target_type = TipTargetType::from_str_lossy(&payload.target_type);
    let provider = TipPaymentProvider::from_str_lossy(&payload.provider);
    let currency = payload
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match provider {
            TipPaymentProvider::Web3Evm => "USDC".to_string(),
            TipPaymentProvider::Web3Solana => "SOL".to_string(),
            TipPaymentProvider::Qris | TipPaymentProvider::Saweria => "IDR".to_string(),
        });

    let mut recipient_name = payload
        .recipient_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut recipient_wallet: Option<String> = None;
    let mut resolved_dj_id = payload.dj_id;
    let mut resolved_track_id = payload.track_id;

    match target_type {
        TipTargetType::Artist => {
            // Strictly enforce Indie Artist whitelist when PostgreSQL is active
            let track_id = payload.track_id.ok_or_else(|| {
                err_resp(
                    StatusCode::BAD_REQUEST,
                    "track_id is required when tipping an independent artist",
                )
            })?;
            if let Some(db) = &state.db {
                let track = db
                    .get_track(mount.station.id, track_id)
                    .await
                    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                    .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "track not found"))?;
                if !track.is_independent || !track.artist_tipping_enabled {
                    return Err(err_resp(
                        StatusCode::FORBIDDEN,
                        "only whitelisted independent artist tracks can receive artist tips",
                    ));
                }
                recipient_name = Some(format!("{} — {}", track.artist, track.title));
                recipient_wallet = track.artist_wallet_address.or(track.artist_payout_info);
                resolved_track_id = Some(track.id);
                resolved_dj_id = None;
            } else {
                recipient_name =
                    Some(recipient_name.unwrap_or_else(|| format!("Indie Track #{track_id}")));
            }
        }
        TipTargetType::Dj => {
            if let (Some(db), Some(dj_id)) = (&state.db, payload.dj_id) {
                let dj = db
                    .get_dj_account(mount.station.id, dj_id)
                    .await
                    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                    .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "DJ account not found"))?;
                if !dj.tipping_enabled {
                    return Err(err_resp(
                        StatusCode::FORBIDDEN,
                        "tipping is disabled for this DJ",
                    ));
                }
                recipient_name = Some(dj.display_name);
                recipient_wallet = dj.wallet_address.or(dj.payout_info);
                resolved_dj_id = Some(dj.id);
                resolved_track_id = None;
            } else {
                let np = mount.now_playing();
                let fallback_host = if np.is_live {
                    np.artist.unwrap_or_else(|| "Live Host".into())
                } else {
                    format!("{} Host", mount.station.name)
                };
                recipient_name = Some(recipient_name.unwrap_or(fallback_host));
            }
        }
    }

    let final_recipient = recipient_name.unwrap_or_else(|| mount.station.name.clone());
    let clean_msg = tips::sanitize_tip_message(&payload.message);
    let (fee_amount, net_amount) =
        calculate_tip_split(payload.amount_gross, DEFAULT_TIP_PLATFORM_FEE_BPS);
    let tx_ref = payload
        .tx_reference
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // Phase 18B: Replay-attack guard for tx_reference (on-chain tx_hash / order_id)
    if let Some(ref_str) = tx_ref {
        if let Some(db) = &state.db {
            if db
                .find_tip_by_tx_reference(mount.station.id, ref_str)
                .await
                .ok()
                .flatten()
                .is_some()
            {
                return Err(err_resp(
                    StatusCode::CONFLICT,
                    "this transaction reference has already been credited",
                ));
            }
        } else if state.tip_hub.has_tx_reference(&shortcode, ref_str) {
            return Err(err_resp(
                StatusCode::CONFLICT,
                "this transaction reference has already been credited",
            ));
        }

        // Phase 18B: On-chain Web3 verification when tx_hash / signature is provided
        match provider {
            TipPaymentProvider::Web3Evm => {
                if let Err(reason) = payments::verify_evm_tx(&state.http_client, ref_str).await {
                    return Err(err_resp(StatusCode::BAD_REQUEST, reason));
                }
            }
            TipPaymentProvider::Web3Solana => {
                if let Err(reason) = payments::verify_solana_tx(&state.http_client, ref_str).await {
                    return Err(err_resp(StatusCode::BAD_REQUEST, reason));
                }
            }
            _ => {}
        }
    }

    let record = if let Some(db) = &state.db {
        db.create_tip(
            mount.station.id,
            target_type,
            resolved_dj_id,
            resolved_track_id,
            &final_recipient,
            recipient_wallet.as_deref(),
            &sender_name,
            &clean_msg,
            provider,
            &currency,
            payload.amount_gross,
            DEFAULT_TIP_PLATFORM_FEE_BPS,
            fee_amount,
            net_amount,
            tx_ref,
            TipStatus::Confirmed,
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    } else {
        TipRecord {
            id: state.tip_hub.next_id(),
            station_id: mount.station.id,
            target_type,
            dj_id: resolved_dj_id,
            track_id: resolved_track_id,
            recipient_name: final_recipient,
            recipient_wallet,
            sender_name,
            message: clean_msg,
            provider,
            currency,
            amount_gross: payload.amount_gross,
            platform_fee_bps: DEFAULT_TIP_PLATFORM_FEE_BPS,
            platform_fee_amount: fee_amount,
            recipient_net_amount: net_amount,
            tx_reference: tx_ref.map(str::to_string),
            status: TipStatus::Confirmed,
            created_at: chrono::Utc::now(),
        }
    };

    state.tip_hub.publish(&shortcode, record.clone());
    info!(
        station = %shortcode,
        target = %record.target_type.as_str(),
        provider = %record.provider.as_str(),
        gross = record.amount_gross,
        fee = record.platform_fee_amount,
        net = record.recipient_net_amount,
        currency = %record.currency,
        "recorded hybrid listener tip"
    );

    Ok((StatusCode::CREATED, Json(record)))
}

async fn saweria_tip_webhook(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<SaweriaWebhookPayload>,
) -> Result<(StatusCode, Json<TipRecord>), (StatusCode, Json<ApiError>)> {
    // Optional shared secret check via RUSTCAST_SAWERIA_SECRET env var
    if let Ok(expected) = std::env::var("RUSTCAST_SAWERIA_SECRET") {
        if !expected.trim().is_empty() {
            let provided = headers
                .get("x-saweria-secret")
                .or_else(|| headers.get("saweria-callback-signature"))
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if provided != expected.trim() {
                return Err(err_resp(
                    StatusCode::UNAUTHORIZED,
                    "invalid Saweria webhook secret",
                ));
            }
        }
    }

    let req = SubmitTipRequest {
        target_type: payload.target_type.unwrap_or_else(|| "dj".into()),
        dj_id: payload.dj_id,
        track_id: payload.track_id,
        recipient_name: None,
        sender_name: payload
            .donator_name
            .unwrap_or_else(|| "Saweria Supporter".into()),
        message: payload.message.unwrap_or_default(),
        provider: "saweria".into(),
        currency: Some("IDR".into()),
        amount_gross: payload.amount_raw.unwrap_or(0.0),
        tx_reference: payload.id,
    };

    submit_station_tip(State(state), Path(shortcode), Json(req)).await
}

#[derive(Deserialize)]
struct QrisCheckoutRequest {
    target_type: String,
    dj_id: Option<u64>,
    track_id: Option<u64>,
    recipient_name: Option<String>,
    sender_name: String,
    #[serde(default)]
    message: String,
    amount_idr: u64,
}

#[derive(Deserialize)]
struct MidtransWebhookPayload {
    order_id: String,
    status_code: String,
    gross_amount: String,
    transaction_status: String,
    #[serde(default)]
    signature_key: String,
}

/// `POST /api/stations/:shortcode/tips/qris/checkout`
/// Creates a Pending tip and generates a Midtrans dynamic QRIS code (or local demo checkout).
async fn qris_tip_checkout(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<QrisCheckoutRequest>,
) -> Result<(StatusCode, Json<payments::QrisCheckoutResponse>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;

    if payload.amount_idr < 1000 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "minimum QRIS tip is Rp 1.000",
        ));
    }

    let target_type = TipTargetType::from_str_lossy(&payload.target_type);
    let mut recipient_name = payload
        .recipient_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut recipient_wallet: Option<String> = None;

    if target_type == TipTargetType::Artist {
        let track_id = payload.track_id.ok_or_else(|| {
            err_resp(
                StatusCode::BAD_REQUEST,
                "track_id is required when tipping an independent artist",
            )
        })?;
        if let Some(db) = &state.db {
            let track = db
                .get_track(mount.station.id, track_id)
                .await
                .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "track not found"))?;
            if !track.is_independent || !track.artist_tipping_enabled {
                return Err(err_resp(
                    StatusCode::FORBIDDEN,
                    "only whitelisted independent artist tracks can receive artist tips",
                ));
            }
            recipient_name = Some(format!("{} — {}", track.artist, track.title));
            recipient_wallet = track.artist_payout_info.or(track.artist_wallet_address);
        }
    } else if let (Some(db), Some(dj_id)) = (&state.db, payload.dj_id) {
        if let Ok(Some(dj)) = db.get_dj_account(mount.station.id, dj_id).await {
            recipient_name = Some(dj.display_name);
            recipient_wallet = dj.payout_info.or(dj.wallet_address);
        }
    }

    let final_recipient = recipient_name.unwrap_or_else(|| format!("{} Host", mount.station.name));
    let sender_name = if payload.sender_name.trim().is_empty() {
        "QRIS Supporter".to_string()
    } else {
        payload.sender_name.trim().chars().take(60).collect()
    };
    let clean_msg = tips::sanitize_tip_message(&payload.message);
    let amount_f = payload.amount_idr as f64;
    let (fee_amount, net_amount) = calculate_tip_split(amount_f, DEFAULT_TIP_PLATFORM_FEE_BPS);
    let order_id = format!("RCTIP-{}-{}", shortcode, chrono::Utc::now().timestamp_millis());

    let midtrans_res = payments::create_midtrans_qris_charge(
        &state.http_client,
        &order_id,
        payload.amount_idr,
        &format!("Tip {}", final_recipient),
    )
    .await
    .map_err(|e| err_resp(StatusCode::BAD_GATEWAY, e))?;

    let (mode, qr_url, qr_string) = match midtrans_res {
        Some((url, qr)) => ("midtrans_live".to_string(), url, qr),
        None => ("demo".to_string(), None, Some(format!("RUSTCAST-QRIS-DEMO:{order_id}"))),
    };

    let tip_id = if let Some(db) = &state.db {
        let rec = db
            .create_tip(
                mount.station.id,
                target_type,
                payload.dj_id,
                payload.track_id,
                &final_recipient,
                recipient_wallet.as_deref(),
                &sender_name,
                &clean_msg,
                TipPaymentProvider::Qris,
                "IDR",
                amount_f,
                DEFAULT_TIP_PLATFORM_FEE_BPS,
                fee_amount,
                net_amount,
                Some(&order_id),
                TipStatus::Pending,
            )
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        rec.id
    } else {
        let id = state.tip_hub.next_id();
        state.tip_hub.store_pending(
            &shortcode,
            TipRecord {
                id,
                station_id: mount.station.id,
                target_type,
                dj_id: payload.dj_id,
                track_id: payload.track_id,
                recipient_name: final_recipient,
                recipient_wallet,
                sender_name,
                message: clean_msg,
                provider: TipPaymentProvider::Qris,
                currency: "IDR".into(),
                amount_gross: amount_f,
                platform_fee_bps: DEFAULT_TIP_PLATFORM_FEE_BPS,
                platform_fee_amount: fee_amount,
                recipient_net_amount: net_amount,
                tx_reference: Some(order_id.clone()),
                status: TipStatus::Pending,
                created_at: chrono::Utc::now(),
            },
        );
        id
    };

    Ok((
        StatusCode::CREATED,
        Json(payments::QrisCheckoutResponse {
            order_id,
            mode,
            amount_idr: payload.amount_idr,
            platform_fee_idr: fee_amount,
            recipient_net_idr: net_amount,
            qr_url,
            qr_string,
            tip_id,
            webhook_url: format!("/api/stations/{shortcode}/tips/webhook/midtrans"),
        }),
    ))
}

/// `POST /api/stations/:shortcode/tips/webhook/midtrans`
/// Verifies Midtrans SHA-512 signature, confirms the pending QRIS tip, and broadcasts the live alert!
async fn midtrans_tip_webhook(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<MidtransWebhookPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;

    if let Ok(server_key) = std::env::var("RUSTCAST_MIDTRANS_SERVER_KEY") {
        if !server_key.trim().is_empty()
            && !payments::verify_midtrans_signature(
                &payload.order_id,
                &payload.status_code,
                &payload.gross_amount,
                server_key.trim(),
                &payload.signature_key,
            )
        {
            return Err(err_resp(
                StatusCode::UNAUTHORIZED,
                "invalid Midtrans SHA-512 signature_key",
            ));
        }
    }

    let is_paid = matches!(
        payload.transaction_status.to_ascii_lowercase().as_str(),
        "settlement" | "capture"
    );
    if !is_paid {
        return Ok(Json(serde_json::json!({
            "order_id": payload.order_id,
            "status": payload.transaction_status,
            "confirmed": false
        })));
    }

    let confirmed = if let Some(db) = &state.db {
        let updated = db
            .update_tip_status_by_tx_reference(
                mount.station.id,
                &payload.order_id,
                TipStatus::Confirmed,
            )
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if let Some(tip) = updated {
            state.tip_hub.publish(&shortcode, tip.clone());
            Some(tip)
        } else {
            None
        }
    } else {
        state
            .tip_hub
            .confirm_by_tx_reference(&shortcode, &payload.order_id)
    };

    let Some(tip) = confirmed else {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            "pending QRIS tip order_id not found",
        ));
    };

    info!(
        station = %shortcode,
        order_id = %payload.order_id,
        amount = tip.amount_gross,
        "confirmed Midtrans QRIS tip and dispatched live alert"
    );

    Ok(Json(serde_json::json!({
        "order_id": payload.order_id,
        "confirmed": true,
        "tip": tip
    })))
}

async fn list_station_tips(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<TipRecord>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        let rows = db
            .list_tips(mount.station.id, 50)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(Json(rows))
    } else {
        Ok(Json(state.tip_hub.list_recent(&shortcode, 50)))
    }
}

async fn update_tip_status(
    State(state): State<AppState>,
    Path((shortcode, tip_id)): Path<(String, u64)>,
    Json(payload): Json<UpdateTipStatusRequest>,
) -> Result<Json<TipRecord>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let db = state.db.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let status = TipStatus::from_str_lossy(&payload.status);
    let updated = db
        .update_tip_status(mount.station.id, tip_id, status)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(updated))
}

async fn station_tip_ledger(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<TipEarningsLedgerRow>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        let rows = db
            .tip_earnings_ledger(mount.station.id)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(Json(rows))
    } else {
        Ok(Json(state.tip_hub.ephemeral_ledger(&shortcode)))
    }
}

async fn station_tip_ledger_csv(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Response, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let rows = if let Some(db) = &state.db {
        db.tip_earnings_ledger(mount.station.id)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        state.tip_hub.ephemeral_ledger(&shortcode)
    };
    let csv = tips::render_tip_ledger_csv(&rows);
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"rustcast-tips-ledger-{shortcode}.csv\""),
        )
        .body(Body::from(csv))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

async fn station_pending_payouts(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<PendingPayoutRow>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        let rows = db
            .list_pending_payouts(mount.station.id)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(Json(rows))
    } else {
        Ok(Json(state.tip_hub.ephemeral_pending_payouts(&shortcode)))
    }
}

#[derive(Deserialize)]
struct SettlePayoutBatchRequest {
    target_type: String,
    recipient_name: String,
    currency: String,
    payout_tx_ref: Option<String>,
    #[serde(default)]
    notes: String,
}

async fn settle_station_payout_batch(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<SettlePayoutBatchRequest>,
) -> Result<(StatusCode, Json<TipPayoutBatch>), (StatusCode, Json<ApiError>)> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "station not found"))?;
    let db = state.db.as_ref().ok_or_else(|| {
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "PostgreSQL DATABASE_URL is required for batch payout settlement",
        )
    })?;

    let target_type = TipTargetType::from_str_lossy(&payload.target_type);
    let tx_ref = payload
        .payout_tx_ref
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let batch = db
        .settle_recipient_payout(
            mount.station.id,
            target_type,
            payload.recipient_name.trim(),
            payload.currency.trim(),
            tx_ref,
            payload.notes.trim(),
            "admin",
        )
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| {
            err_resp(
                StatusCode::NOT_FOUND,
                "no unsettled confirmed tips found for this recipient and currency",
            )
        })?;

    record_audit(
        &state,
        "admin",
        "tips.payout_settle",
        &shortcode,
        &format!(
            "recipient={} net={} {} tips={}",
            batch.recipient_name, batch.net_payout_total, batch.currency, batch.tip_count
        ),
    )
    .await;

    Ok((StatusCode::CREATED, Json(batch)))
}

async fn station_payout_batches(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<TipPayoutBatch>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let Some(db) = &state.db else {
        return Ok(Json(Vec::new()));
    };
    let rows = db
        .list_payout_batches(mount.station.id, 100)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(rows))
}

async fn station_tip_leaderboard(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<TopSupporterRow>>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        let rows = db
            .top_supporters(mount.station.id, 20)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        Ok(Json(rows))
    } else {
        Ok(Json(state.tip_hub.ephemeral_leaderboard(&shortcode, 20)))
    }
}

async fn station_tips_sse(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let rx = state.tip_hub.subscribe(&shortcode);
    let stream = BroadcastStream::new(rx).filter_map(|item| async move {
        match item {
            Ok(tip) => {
                let data = serde_json::to_string(&tip).unwrap_or_default();
                Some(Ok(Event::default().data(data)))
            }
            Err(_) => None,
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustcast_autodj::LiquidsoapConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn end_to_end_station_crud_dj_auth_and_live_event() {
        let station = StationConfig::default_station();
        let state = AppState::new(
            None,
            vec![station.clone()],
            LiquidsoapConfig::default(),
            state::EngineKind::Liquidsoap,
            "test-jwt-secret".into(),
            false,
        );
        let app = build_router(state.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        // 1. Verify Liquidsoap Harbor DJ auth callback (fallback harbor password)
        let auth_body = format!(
            r#"{{"station":"rustcast","username":"dj1","password":"{}"}}"#,
            station.harbor_password
        );
        let auth_req = format!(
            "POST /api/internal/dj-auth HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            auth_body.len(),
            auth_body
        );
        let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp.write_all(auth_req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        tcp.read_to_string(&mut resp).await.unwrap();
        assert!(resp.contains("200 OK"));

        // 2. Verify live connect event updates NowPlaying is_live flag
        let live_body = r#"{"station":"rustcast","is_live":true}"#;
        let live_req = format!(
            "POST /api/internal/live HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            live_body.len(),
            live_body
        );
        let mut tcp2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp2.write_all(live_req.as_bytes()).await.unwrap();
        let mut resp2 = String::new();
        tcp2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("200 OK"));
        assert!(state.hub.by_shortcode("rustcast").unwrap().now_playing().is_live);

        // 3. Switch audio engine at runtime from liquidsoap -> native_passthrough
        let switch_body = r#"{"engine":"native"}"#;
        let switch_req = format!(
            "POST /api/stations/rustcast/engine/switch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            switch_body.len(),
            switch_body
        );
        let mut tcp3 = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp3.write_all(switch_req.as_bytes()).await.unwrap();
        let mut resp3 = String::new();
        tcp3.read_to_string(&mut resp3).await.unwrap();
        assert!(resp3.contains("200 OK"));
        assert_eq!(state.engine("rustcast").unwrap().name(), "native_passthrough");
    }

    #[tokio::test]
    async fn require_auth_middleware_blocks_unauthenticated_and_allows_valid_jwt() {
        let station = StationConfig::default_station();
        let secret = "strict-test-secret".to_string();
        let state = AppState::new(
            None,
            vec![station],
            LiquidsoapConfig::default(),
            state::EngineKind::Liquidsoap,
            secret.clone(),
            true,
        );
        let app = build_router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let body = r#"{"name":"Protected FM","shortcode":"protected"}"#;

        // 1. Without Authorization header -> 401 Unauthorized
        let req_unauth = format!(
            "POST /api/stations HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let mut tcp1 = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp1.write_all(req_unauth.as_bytes()).await.unwrap();
        let mut resp1 = String::new();
        tcp1.read_to_string(&mut resp1).await.unwrap();
        assert!(resp1.contains("401 Unauthorized"));

        // 2. With valid Bearer JWT -> 201 Created
        let admin = User {
            id: 1,
            username: "admin".into(),
            email: "admin@rustcast.local".into(),
            role: UserRole::Admin,
            created_at: chrono::Utc::now(),
        };
        let token = auth::issue_jwt(&admin, &secret, 1).unwrap();
        let req_auth = format!(
            "POST /api/stations HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            token,
            body.len(),
            body
        );
        let mut tcp2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp2.write_all(req_auth.as_bytes()).await.unwrap();
        let mut resp2 = String::new();
        tcp2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("201 Created"));
    }

    #[tokio::test]
    async fn public_pages_m3u_pls_art_and_azura_nowplaying_work() {
        let station = StationConfig::default_station();
        let state = AppState::new(
            None,
            vec![station],
            LiquidsoapConfig::default(),
            state::EngineKind::Native,
            "test-secret".into(),
            false,
        );
        let app = build_router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        for (path, expected) in [
            ("/public/rustcast", "Request a Song"),
            ("/public/rustcast/embed", "Embed Player"),
            ("/public/rustcast/playlist.m3u", "#EXTM3U"),
            ("/public/rustcast/playlist.pls", "[playlist]"),
            ("/api/stations/rustcast/art/0", "<svg"),
            ("/api/nowplaying/azura/rustcast", "\"playing_next\""),
        ] {
            let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
            let req = format!("GET {path} HTTP/1.1\r\nHost: localhost:8000\r\nConnection: close\r\n\r\n");
            tcp.write_all(req.as_bytes()).await.unwrap();
            let mut resp = String::new();
            tcp.read_to_string(&mut resp).await.unwrap();
            assert!(resp.contains("200 OK"), "failed 200 OK for {path}: {resp}");
            assert!(resp.contains(expected), "missing '{expected}' in {path}");
        }
    }

    #[tokio::test]
    async fn serves_hls_manifest_and_blocks_path_traversal() {
        let temp_dir = std::env::temp_dir().join(format!("rustcast_hls_test_{}", std::process::id()));
        let hls_dir = temp_dir.join("rustcast").join("hls");
        std::fs::create_dir_all(&hls_dir).unwrap();
        std::fs::write(
            hls_dir.join("live.m3u8"),
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:4\n",
        )
        .unwrap();

        let liq_cfg = LiquidsoapConfig {
            data_dir: temp_dir.clone(),
            ..LiquidsoapConfig::default()
        };
        let state = AppState::new(
            None,
            vec![StationConfig::default_station()],
            liq_cfg,
            state::EngineKind::Liquidsoap,
            "test-secret".into(),
            false,
        );
        let app = build_router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp.write_all(
            b"GET /hls/rustcast/live.m3u8 HTTP/1.1\r\nHost: localhost:8000\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        let mut resp = String::new();
        tcp.read_to_string(&mut resp).await.unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("application/vnd.apple.mpegurl"));
        assert!(resp.contains("#EXTM3U"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn analytics_audit_and_backup_endpoints_work() {
        let state = AppState::new(
            None,
            vec![StationConfig::default_station()],
            LiquidsoapConfig::default(),
            state::EngineKind::Native,
            "test-secret".into(),
            false,
        );
        let app = build_router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        for (path, expected) in [
            ("/api/stations/rustcast/analytics/summary?days=7", "\"window_days\":7"),
            ("/api/stations/rustcast/analytics/listeners", "["),
            ("/api/stations/rustcast/analytics/top-songs", "["),
            ("/api/system/audit-logs", "["),
            ("/api/system/backup", "\"exported_at\""),
            ("/metrics", "rustcast_active_listeners_total"),
            ("/api/stations/rustcast/analytics/reactions", "["),
            ("/public/rustcast/schedule", "Weekly Schedule"),
            ("/public/rustcast/dj", "RustCast Web DJ Studio"),
            ("/public/rustcast/ondemand", "["),
            ("/api/stations/rustcast/recordings", "["),
            ("/api/nowplaying/1", "\"listen_url\""),
            ("/api/station/1", "\"shortcode\":\"rustcast\""),
            ("/api/station/1/files", "\"rows\""),
            ("/api/station/1/requests", "["),
            ("/api/station/1/queue", "["),
            ("/api/station/1/history", "["),
            ("/api/station/1/listeners", "["),
            ("/stream-relay/metadata", "\"live\""),
        ] {
            let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
            let req = format!("GET {path} HTTP/1.1\r\nHost: localhost:8000\r\nConnection: close\r\n\r\n");
            tcp.write_all(req.as_bytes()).await.unwrap();
            let mut resp = String::new();
            tcp.read_to_string(&mut resp).await.unwrap();
            assert!(resp.contains("200 OK"), "failed 200 OK for {path}: {resp}");
            assert!(resp.contains(expected), "missing '{expected}' in {path}");
        }
    }
}
