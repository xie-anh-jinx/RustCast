//! Axum HTTP control plane, PostgreSQL APIs, real-time SSE, and Icecast-compatible ICY streaming server.

pub mod media;
pub mod state;
pub mod ui;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use futures_util::StreamExt;
use rustcast_core::{
    CreateStationInput, EngineStatus, NowPlaying, Playlist, SongHistoryEntry, StationConfig, Track,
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

/// Builds the full RustCast Axum router (API + PostgreSQL CRUD + Media + SSE + Web UI + ICY mounts).
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route("/health", get(health_handler))
        // NowPlaying + Real-time SSE (replaces Centrifugo)
        .route("/api/nowplaying", get(nowplaying_all))
        .route("/api/nowplaying/sse", get(nowplaying_sse))
        .route("/api/nowplaying/:shortcode", get(nowplaying_single))
        // Multi-station CRUD
        .route("/api/stations", get(list_stations).post(create_station))
        .route("/api/stations/:shortcode", delete(delete_station))
        // Liquidsoap controls
        .route(
            "/api/stations/:shortcode/liquidsoap/script",
            get(get_liquidsoap_script),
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
        // Media library (PostgreSQL + lofty metadata scanner + multipart upload)
        .route("/api/stations/:shortcode/media", get(list_media))
        .route(
            "/api/stations/:shortcode/media/upload",
            post(upload_media).layer(DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        .route("/api/stations/:shortcode/media/scan", post(scan_media))
        .route(
            "/api/stations/:shortcode/media/:track_id",
            delete(delete_media),
        )
        // Playlists
        .route(
            "/api/stations/:shortcode/playlists",
            get(list_playlists).post(create_playlist),
        )
        .route(
            "/api/stations/:shortcode/playlists/:playlist_id/tracks",
            get(list_playlist_tracks).post(add_playlist_track),
        )
        // Song history
        .route("/api/stations/:shortcode/history", get(station_history))
        // Metadata webhooks (Liquidsoap + Icecast2 compatibility)
        .route("/api/internal/metadata", post(internal_metadata_webhook))
        .route("/admin/metadata", get(icecast_admin_metadata))
        // Icecast-compatible listener (GET) and Liquidsoap/DJ source ingest (PUT)
        .route("/:mount", get(stream_listener).put(stream_ingest))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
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

async fn nowplaying_all(State(state): State<AppState>) -> Json<Vec<NowPlaying>> {
    Json(state.hub.all_now_playing())
}

async fn nowplaying_single(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<NowPlaying>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(mount.now_playing()))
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

#[derive(Serialize)]
struct ApiError {
    error: String,
}

async fn create_station(
    State(state): State<AppState>,
    Json(input): Json<CreateStationInput>,
) -> Result<(StatusCode, Json<StationConfig>), (StatusCode, Json<ApiError>)> {
    if input.name.trim().is_empty() || input.shortcode.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "name and shortcode are required".into(),
            }),
        ));
    }

    let station = if let Some(db) = &state.db {
        db.create_station(&input).await.map_err(|e| {
            (
                StatusCode::CONFLICT,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?
    } else {
        let count = state.hub.mounts().len() as u64;
        let shortcode = input.shortcode.trim().to_ascii_lowercase();
        if state.hub.by_shortcode(&shortcode).is_some() {
            return Err((
                StatusCode::CONFLICT,
                Json(ApiError {
                    error: format!("station '{shortcode}' already exists"),
                }),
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
        }
    };

    let _ = tokio::fs::create_dir_all(&station.media_dir).await;
    state.register_station(station.clone());
    info!(shortcode = %station.shortcode, mount = %station.mount_path, "created new station");
    Ok((StatusCode::CREATED, Json(station)))
}

async fn delete_station(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if state.hub.by_shortcode(&shortcode).is_none() {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        ));
    }

    if let Some(db) = &state.db {
        db.delete_station(&shortcode).await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;
    }

    state.unregister_station(&shortcode).await;
    info!(shortcode = %shortcode, "deleted station");
    Ok(StatusCode::NO_CONTENT)
}

async fn get_liquidsoap_script(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let engine = state.engine(&shortcode).ok_or(StatusCode::NOT_FOUND)?;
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
    match engine.start().await {
        Ok(status) => Ok((
            StatusCode::OK,
            Json(ActionResponse {
                ok: true,
                message: format!("Liquidsoap started for '{shortcode}'"),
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
    let _ = engine.stop().await;
    Ok(Json(ActionResponse {
        ok: true,
        message: format!("Liquidsoap stopped for '{shortcode}'"),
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

// -----------------------------------------------------------------------------
// Media Library (PostgreSQL + Lofty Scanner + Multipart Upload)
// -----------------------------------------------------------------------------

async fn list_media(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    if let Some(db) = &state.db {
        let tracks = db.list_tracks(mount.station.id).await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;
        Ok(Json(tracks))
    } else {
        // Fallback: scan directory directly when running without PostgreSQL
        let dir = PathBuf::from(&mount.station.media_dir);
        let scanned = tokio::task::spawn_blocking(move || media::scan_directory(&dir))
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: e.to_string(),
                    }),
                )
            })?
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: e.to_string(),
                    }),
                )
            })?;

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
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let dir = PathBuf::from(&mount.station.media_dir);
    let _ = tokio::fs::create_dir_all(&dir).await;

    let scanned = tokio::task::spawn_blocking(move || media::scan_directory(&dir))
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;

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
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ApiError {
                            error: e.to_string(),
                        }),
                    )
                })?;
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
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let media_dir = PathBuf::from(&mount.station.media_dir);
    tokio::fs::create_dir_all(&media_dir).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })?;

    let mut uploaded = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })? {
        let Some(raw_name) = field.file_name().map(str::to_string) else {
            continue;
        };
        let safe_name = media::sanitize_filename(&raw_name);
        let dest = media_dir.join(&safe_name);
        if !media::is_audio_file(&dest) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: format!("unsupported audio file extension: {safe_name}"),
                }),
            ));
        }

        let data = field.bytes().await.map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;
        tokio::fs::write(&dest, &data).await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;

        let dest_clone = dest.clone();
        let meta = tokio::task::spawn_blocking(move || media::extract_metadata(&dest_clone))
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: e.to_string(),
                    }),
                )
            })?;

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
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: e.to_string(),
                    }),
                )
            })?
        } else {
            Track {
                id: 0,
                station_id: mount.station.id,
                title: meta.title,
                artist: meta.artist,
                album: meta.album,
                file_path: meta.file_path,
                duration_secs: meta.duration_secs,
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
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let db = state.db.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "PostgreSQL DATABASE_URL is required for media deletion".into(),
            }),
        )
    })?;

    let deleted = db
        .delete_track(mount.station.id, track_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;

    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("track {track_id} not found"),
            }),
        ))
    }
}

// -----------------------------------------------------------------------------
// Playlists & Song History (PostgreSQL)
// -----------------------------------------------------------------------------

async fn list_playlists(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Json<Vec<Playlist>>, (StatusCode, Json<ApiError>)> {
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let playlists = db.list_playlists(mount.station.id).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })?;
    Ok(Json(playlists))
}

#[derive(Deserialize)]
struct CreatePlaylistPayload {
    name: String,
    weight: Option<i32>,
    schedule_cron: Option<String>,
}

async fn create_playlist(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    Json(payload): Json<CreatePlaylistPayload>,
) -> Result<(StatusCode, Json<Playlist>), (StatusCode, Json<ApiError>)> {
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let db = state.db.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "PostgreSQL DATABASE_URL is required to create playlists".into(),
            }),
        )
    })?;

    let playlist = db
        .create_playlist(
            mount.station.id,
            payload.name.trim(),
            payload.weight.unwrap_or(3),
            payload.schedule_cron.as_deref(),
        )
        .await
        .map_err(|e| {
            (
                StatusCode::CONFLICT,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;

    Ok((StatusCode::CREATED, Json(playlist)))
}

async fn list_playlist_tracks(
    State(state): State<AppState>,
    Path((_shortcode, playlist_id)): Path<(String, u64)>,
) -> Result<Json<Vec<Track>>, (StatusCode, Json<ApiError>)> {
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let tracks = db.list_playlist_tracks(playlist_id).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })?;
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
    let db = state.db.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "PostgreSQL DATABASE_URL is required to modify playlists".into(),
            }),
        )
    })?;

    db.add_track_to_playlist(playlist_id, payload.track_id, payload.position.unwrap_or(0))
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;
    Ok(StatusCode::CREATED)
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
    let mount = state.hub.by_shortcode(&shortcode).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: format!("station '{shortcode}' not found"),
            }),
        )
    })?;

    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };

    let history = db
        .recent_song_history(mount.station.id, query.limit.unwrap_or(20))
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })?;
    Ok(Json(history))
}

// -----------------------------------------------------------------------------
// Metadata Webhooks & Icecast-Compatible Ingest / Listener
// -----------------------------------------------------------------------------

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

    info!(station = %payload.station, stream_title = %np.stream_title, "metadata updated via webhook");
    Ok(Json(np))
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustcast_autodj::LiquidsoapConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn end_to_end_station_crud_and_liquidsoap_script() {
        let station = StationConfig::default_station();
        let state = AppState::new(None, vec![station.clone()], LiquidsoapConfig::default());
        let app = build_router(state.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        // 1. Update metadata
        let mount = state.hub.by_shortcode("rustcast").unwrap();
        let np = mount.update_metadata(
            Some("Daft Punk".into()),
            Some("Around the World".into()),
            None,
            Some(false),
        );
        assert_eq!(np.stream_title, "Daft Punk - Around the World");

        // 2. Verify Liquidsoap script endpoint
        let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp.write_all(
            b"GET /api/stations/rustcast/liquidsoap/script HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();

        let mut resp = String::new();
        tcp.read_to_string(&mut resp).await.unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("output.icecast("));

        // 3. Create a second station via POST /api/stations
        let body = r#"{"name":"LoFi Beats","shortcode":"lofi","bitrate_kbps":192}"#;
        let req = format!(
            "POST /api/stations HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let mut tcp2 = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp2.write_all(req.as_bytes()).await.unwrap();
        let mut resp2 = String::new();
        tcp2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("201 Created"));
        assert!(state.hub.by_shortcode("lofi").is_some());
    }
}
