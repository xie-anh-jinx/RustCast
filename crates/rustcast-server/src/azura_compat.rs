//! Phase 14: AzuraCast Drop-in REST API Compatibility Layer for `app-web3radio`.
//!
//! Supports numeric station IDs (`1`) and shortcodes (`rustcast`), base64 JSON file uploads,
//! paginated file listings, request moderation, backend controls, `/listen/:shortcode/:mount`,
//! and `/stream-relay/metadata`.

use crate::media;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use base64::Engine as _;
use rustcast_core::{EngineStatus, Track};
use rustcast_stream::MountState;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

/// Resolves a station mount by shortcode OR numeric station ID (with `"1"` fallback to first station).
pub fn resolve_station(state: &AppState, id_or_shortcode: &str) -> Option<Arc<MountState>> {
    if let Some(m) = state.hub.by_shortcode(id_or_shortcode) {
        return Some(m);
    }
    if let Ok(id) = id_or_shortcode.parse::<u64>() {
        let mounts = state.hub.mounts();
        if let Some(m) = mounts.iter().find(|m| m.station.id == id) {
            return Some(Arc::clone(m));
        }
        if id == 1 {
            return mounts.into_iter().next();
        }
    }
    None
}

fn base_url_from_headers(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1:8000");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{scheme}://{host}")
}

/// AzuraCast-compatible `GET /api/nowplaying/:id` supporting numeric IDs and shortcodes.
pub async fn azura_nowplaying(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let np = mount.now_playing();
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;
    let mount_trimmed = mount.station.mount_path.trim_start_matches('/');
    let listen_url = format!("{base}/listen/{sc}/{mount_trimmed}");
    let art_url = format!("{base}/api/stations/{sc}/art/0");

    let (playing_next, song_history) = if let Some(db) = &state.db {
        let next = db
            .list_pending_requests(mount.station.id)
            .await
            .ok()
            .and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) })
            .map(|r| {
                json!({
                    "cued_at": r.requested_at.timestamp(),
                    "duration": r.duration_secs,
                    "song": {
                        "id": r.track_id.to_string(),
                        "text": format!("{} - {}", r.artist, r.title),
                        "artist": r.artist,
                        "title": r.title,
                        "album": r.album.unwrap_or_default(),
                        "art": format!("{base}/api/stations/{sc}/art/{}", r.track_id)
                    }
                })
            });
        let hist: Vec<Value> = db
            .recent_song_history(mount.station.id, 10)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|h| {
                json!({
                    "sh_id": h.id,
                    "played_at": h.played_at.timestamp(),
                    "duration": 0,
                    "song": {
                        "id": h.id.to_string(),
                        "text": h.stream_title,
                        "artist": h.artist.unwrap_or_default(),
                        "title": h.title.unwrap_or_else(|| h.stream_title.clone()),
                        "album": "",
                        "art": art_url
                    }
                })
            })
            .collect();
        (next, hist)
    } else {
        (None, vec![])
    };

    let title = np.title.clone().unwrap_or_else(|| np.stream_title.clone());
    let artist = np.artist.clone().unwrap_or_default();

    Ok(Json(json!({
        "station": {
            "id": mount.station.id,
            "name": mount.station.name,
            "shortcode": mount.station.shortcode,
            "description": mount.station.description,
            "listen_url": listen_url,
            "is_public": true
        },
        "listeners": {
            "total": np.listener_count,
            "unique": np.listener_count,
            "current": np.listener_count
        },
        "live": {
            "is_live": np.is_live,
            "streamer_name": if np.is_live { artist.clone() } else { String::new() },
            "broadcast_start": null,
            "art": null
        },
        "now_playing": {
            "sh_id": 0,
            "played_at": np.updated_at.timestamp(),
            "duration": 0,
            "elapsed": 0,
            "remaining": 0,
            "song": {
                "id": "live",
                "text": np.stream_title,
                "artist": artist,
                "title": title,
                "album": "",
                "art": art_url
            }
        },
        "playing_next": playing_next,
        "song_history": song_history,
        "is_online": np.is_online
    })))
}

/// `GET /api/station/:id`
pub async fn azura_get_station(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;
    let mount_trimmed = mount.station.mount_path.trim_start_matches('/');
    Ok(Json(json!({
        "id": mount.station.id,
        "name": mount.station.name,
        "shortcode": sc,
        "description": mount.station.description,
        "listen_url": format!("{base}/listen/{sc}/{mount_trimmed}"),
        "is_public": true,
        "hls_enabled": state.liq_cfg.enable_hls,
        "hls_url": format!("{base}/hls/{sc}/live.m3u8")
    })))
}

/// `GET /api/station/:id/listeners`
pub async fn azura_get_listeners(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };
    let sessions = db
        .list_recent_listener_sessions(mount.station.id, 50)
        .await
        .unwrap_or_default();
    let out = sessions
        .into_iter()
        .map(|s| {
            json!({
                "ip": s.client_ip,
                "user_agent": s.user_agent,
                "connected_on": s.connected_at.timestamp(),
                "connected_time": s.duration_secs,
                "mount_name": s.mount_path
            })
        })
        .collect();
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct RowsQuery {
    pub rows: Option<i64>,
}

/// `GET /api/station/:id/history?rows=10`
pub async fn azura_get_history(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    Query(query): Query<RowsQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;
    let art_url = format!("{base}/api/stations/{sc}/art/0");
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };
    let rows = db
        .recent_song_history(mount.station.id, query.rows.unwrap_or(10))
        .await
        .unwrap_or_default();
    let out = rows
        .into_iter()
        .map(|h| {
            json!({
                "sh_id": h.id,
                "played_at": h.played_at.timestamp(),
                "listeners_start": h.listeners,
                "song": {
                    "id": h.id.to_string(),
                    "text": h.stream_title,
                    "artist": h.artist.unwrap_or_default(),
                    "title": h.title.unwrap_or_else(|| h.stream_title.clone()),
                    "art": art_url
                }
            })
        })
        .collect();
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct FilesQuery {
    #[serde(rename = "rowCount")]
    pub row_count: Option<usize>,
    pub page: Option<usize>,
    #[serde(rename = "searchPhrase")]
    pub search_phrase: Option<String>,
}

async fn load_station_tracks(state: &AppState, mount: &MountState) -> Vec<Track> {
    if let Some(db) = &state.db {
        db.list_tracks(mount.station.id).await.unwrap_or_default()
    } else {
        let dir = PathBuf::from(&mount.station.media_dir);
        let scanned = tokio::task::spawn_blocking(move || media::scan_directory(&dir))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        scanned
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
            .collect()
    }
}

/// `GET /api/station/:id/files?rowCount=100&page=1&searchPhrase=...`
pub async fn azura_list_files(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    Query(query): Query<FilesQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;

    let mut tracks = load_station_tracks(&state, &mount).await;
    if let Some(phrase) = query
        .search_phrase
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        tracks.retain(|t| {
            t.title.to_ascii_lowercase().contains(&phrase)
                || t.artist.to_ascii_lowercase().contains(&phrase)
                || t.file_path.to_ascii_lowercase().contains(&phrase)
        });
    }

    let total = tracks.len();
    let row_count = query.row_count.unwrap_or(50).clamp(1, 200);
    let page = query.page.unwrap_or(1).max(1);
    let start = (page - 1) * row_count;
    let slice: Vec<Value> = tracks
        .into_iter()
        .skip(start)
        .take(row_count)
        .map(|t| {
            json!({
                "id": t.id,
                "song_id": t.id.to_string(),
                "path": t.file_path,
                "title": t.title,
                "artist": t.artist,
                "album": t.album.unwrap_or_default(),
                "length": t.duration_secs,
                "art": format!("{base}/api/stations/{sc}/art/{}", t.id)
            })
        })
        .collect();

    Ok(Json(json!({
        "current": page,
        "rowCount": row_count,
        "total": total,
        "rows": slice
    })))
}

#[derive(Deserialize)]
pub struct Base64FileUploadPayload {
    pub path: String,
    pub file: String,
}

/// `POST /api/station/:id/files` — AzuraCast base64 JSON file upload (`{ path, file }`).
pub async fn azura_upload_file_base64(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    Json(payload): Json<Base64FileUploadPayload>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let safe_name = media::sanitize_filename(&payload.path);
    let media_dir = PathBuf::from(&mount.station.media_dir);
    tokio::fs::create_dir_all(&media_dir)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let dest = media_dir.join(&safe_name);
    if !media::is_audio_file(&dest) {
        return Err(StatusCode::BAD_REQUEST);
    }

    let raw_bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.file.trim())
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    tokio::fs::write(&dest, &raw_bytes)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let dest_clone = dest.clone();
    let meta = tokio::task::spawn_blocking(move || media::extract_metadata(&dest_clone))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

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
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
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

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": track.id,
            "song_id": track.id.to_string(),
            "path": track.file_path,
            "title": track.title,
            "artist": track.artist,
            "length": track.duration_secs
        })),
    ))
}

/// `GET /api/station/:id/queue`
pub async fn azura_get_queue(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;
    let Some(db) = &state.db else {
        return Ok(Json(vec![]));
    };
    let pending = db
        .list_pending_requests(mount.station.id)
        .await
        .unwrap_or_default();
    let out = pending
        .into_iter()
        .map(|r| {
            json!({
                "id": r.id,
                "cued_at": r.requested_at.timestamp(),
                "duration": r.duration_secs,
                "is_request": true,
                "song": {
                    "id": r.track_id.to_string(),
                    "text": format!("{} - {}", r.artist, r.title),
                    "artist": r.artist,
                    "title": r.title,
                    "album": r.album.unwrap_or_default(),
                    "art": format!("{base}/api/stations/{sc}/art/{}", r.track_id)
                }
            })
        })
        .collect();
    Ok(Json(out))
}

/// `DELETE /api/station/:id/queue/:item_id` and `DELETE /api/station/:id/requests/:request_id`
pub async fn azura_delete_queue_or_request(
    State(state): State<AppState>,
    Path((id_or_sc, item_id)): Path<(String, u64)>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        let _ = db.delete_song_request(mount.station.id, item_id).await;
    }
    Ok(Json(json!({ "success": true })))
}

/// `GET /api/station/:id/requests` — AzuraCast requestable songs list
pub async fn azura_list_requests(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<Value>>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let base = base_url_from_headers(&headers);
    let sc = &mount.station.shortcode;
    let tracks = load_station_tracks(&state, &mount).await;
    let out = tracks
        .into_iter()
        .map(|t| {
            json!({
                "request_id": t.id.to_string(),
                "request_url": format!("{base}/api/station/{sc}/request/{}", t.id),
                "song": {
                    "id": t.id.to_string(),
                    "text": format!("{} - {}", t.artist, t.title),
                    "artist": t.artist,
                    "title": t.title,
                    "album": t.album.unwrap_or_default(),
                    "art": format!("{base}/api/stations/{sc}/art/{}", t.id)
                }
            })
        })
        .collect();
    Ok(Json(out))
}

/// `POST /api/station/:id/request/:song_id` — Submit song request
pub async fn azura_submit_request(
    State(state): State<AppState>,
    Path((id_or_sc, song_id)): Path<(String, u64)>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let tracks = load_station_tracks(&state, &mount).await;
    let track = tracks
        .into_iter()
        .find(|t| t.id == song_id)
        .ok_or(StatusCode::NOT_FOUND)?;

    let mut status = "queued";
    if let Some(eng) = state.engine(&mount.station.shortcode) {
        if eng.enqueue_request(&track.file_path).await.is_ok() {
            status = "pushed";
        }
    }
    if let Some(db) = &state.db {
        let _ = db
            .create_song_request(mount.station.id, track.id, "web3radio", status)
            .await;
    }

    Ok(Json(json!({
        "success": true,
        "message": format!("Requested {} - {}", track.artist, track.title)
    })))
}

/// `POST /api/station/:id/requests/:request_id/approve`
pub async fn azura_approve_request(
    State(state): State<AppState>,
    Path((id_or_sc, request_id)): Path<(String, u64)>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    if let Some(db) = &state.db {
        if let Ok(Some(req)) = db.get_song_request(mount.station.id, request_id).await {
            if let Some(eng) = state.engine(&mount.station.shortcode) {
                let _ = eng.enqueue_request(&req.file_path).await;
            }
            let _ = db
                .mark_song_request_status(mount.station.id, request_id, "pushed")
                .await;
        }
    }
    Ok(Json(json!({ "success": true })))
}

/// `POST /api/station/:id/backend/skip`
pub async fn azura_backend_skip(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let eng = state
        .engine(&mount.station.shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let ok = eng.skip().await.is_ok();
    Ok(Json(json!({ "success": ok })))
}

/// `POST /api/station/:id/backend/restart`
pub async fn azura_backend_restart(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let eng = state
        .engine(&mount.station.shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let _ = eng.stop().await;
    let ok = eng.start().await.is_ok();
    Ok(Json(json!({ "success": ok })))
}

/// `POST /api/station/:id/backend/autodj` — Toggles AutoDJ on/off
pub async fn azura_backend_toggle_autodj(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let eng = state
        .engine(&mount.station.shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    let running = matches!(eng.status().await, EngineStatus::Running { .. });
    let ok = if running {
        eng.stop().await.is_ok()
    } else {
        eng.start().await.is_ok()
    };
    Ok(Json(json!({ "success": ok, "running": !running })))
}

#[derive(Deserialize)]
pub struct BackendMetadataPayload {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub stream_title: Option<String>,
}

/// `POST /api/station/:id/backend/metadata`
pub async fn azura_backend_metadata(
    State(state): State<AppState>,
    Path(id_or_sc): Path<String>,
    Json(payload): Json<BackendMetadataPayload>,
) -> Result<Json<Value>, StatusCode> {
    let mount = resolve_station(&state, &id_or_sc).ok_or(StatusCode::NOT_FOUND)?;
    let np = mount.update_metadata(payload.artist, payload.title, payload.stream_title, None);
    Ok(Json(json!({
        "success": true,
        "stream_title": np.stream_title
    })))
}

/// `GET /stream-relay/metadata` & `GET /metadata` — polled by `app-web3radio/NowPlaying.jsx`
pub async fn stream_relay_metadata(State(state): State<AppState>) -> Json<Value> {
    for mount in state.hub.mounts() {
        let np = mount.now_playing();
        if np.is_live {
            return Json(json!({
                "live": true,
                "title": np.title.unwrap_or(np.stream_title),
                "artist": np.artist.unwrap_or_else(|| "Live DJ".to_string()),
                "artwork": null,
                "timestamp": np.updated_at.timestamp_millis()
            }));
        }
    }
    Json(json!({ "live": false }))
}
