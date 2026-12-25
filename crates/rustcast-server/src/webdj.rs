//! Phase 11, 16 & 17A: Web DJ & Browser Video Studio — Device/System Audio + Camera/Screen Capture
//! via WebSocket with real-time FFmpeg transcoding to Radio Audio + Multi-RTMP (YouTube/TikTok) + Video HLS.

use crate::auth;
use crate::state::{AppState, VideoLiveStatus};
use crate::webhooks;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use bytes::Bytes;
use chrono::Utc;
use rustcast_core::{AudioFormat, RtmpPlatform, RtmpTarget, StationConfig, VideoOrientation};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tracing::{info, warn};

/// Ad-hoc RTMP destination supplied directly by the DJ in the WebSocket auth frame.
#[derive(Debug, Clone, Deserialize)]
pub struct AdHocRtmpTarget {
    pub name: Option<String>,
    pub rtmp_url: String,
    pub stream_key: Option<String>,
    pub orientation: Option<String>,
    pub video_bitrate_kbps: Option<u32>,
}

/// JSON control messages sent from browser Web DJ / Video Studio or `app-web3radio/LiveBroadcast.jsx`.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebDjClientMsg {
    Auth {
        username: String,
        password: String,
        #[serde(rename = "mimeType")]
        mime_type: Option<String>,
        /// Enable Video + Audio simulcast mode (Phase 17A).
        #[serde(default)]
        video: bool,
        /// Push video to station's enabled RTMP targets (YouTube, TikTok, Twitch, etc.).
        #[serde(default = "default_true")]
        enable_rtmp: bool,
        /// Generate live video HLS at `/hls/:shortcode/video.m3u8`.
        #[serde(default = "default_true")]
        enable_hls: bool,
        /// Optional ad-hoc RTMP targets (useful for quick tests or in-memory mode).
        #[serde(default)]
        extra_rtmp_targets: Vec<AdHocRtmpTarget>,
    },
    /// `app-web3radio/LiveBroadcast.jsx` handshake message.
    Init {
        title: Option<String>,
        artist: Option<String>,
        #[serde(rename = "mimeType")]
        mime_type: Option<String>,
        password: Option<String>,
    },
    Metadata {
        artist: Option<String>,
        title: Option<String>,
        stream_title: Option<String>,
    },
    /// `app-web3radio/LiveBroadcast.jsx` live metadata update.
    UpdateMetadata {
        artist: Option<String>,
        title: Option<String>,
    },
    Stop,
    Ping,
}

fn default_true() -> bool {
    true
}

/// JSON control messages sent from RustCast back to the browser Web DJ / Video Studio client.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebDjServerMsg {
    AuthOk {
        station: String,
        dj: String,
        transcoding: bool,
        video: bool,
        rtmp_targets: Vec<String>,
        video_hls_url: Option<String>,
    },
    Connected {
        mount: String,
    },
    Disconnected,
    AuthError {
        error: String,
    },
    MetadataOk {
        stream_title: String,
    },
    Pong,
}

/// Builds FFmpeg CLI arguments to transcode browser WebM/Opus audio capture into the station's target format.
pub fn build_ffmpeg_transcode_args(
    input_mime: &str,
    format: AudioFormat,
    bitrate_kbps: u32,
) -> Vec<String> {
    let input_fmt = if input_mime.contains("mpeg") || input_mime.contains("mp3") {
        "mp3"
    } else if input_mime.contains("ogg") {
        "ogg"
    } else {
        "webm"
    };

    let br = format!("{}k", bitrate_kbps.clamp(32, 320));
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-fflags".to_string(),
        "+nobuffer+flush_packets".to_string(),
        "-probesize".to_string(),
        "32768".to_string(),
        "-analyzeduration".to_string(),
        "500000".to_string(),
        "-f".to_string(),
        input_fmt.to_string(),
        "-i".to_string(),
        "pipe:0".to_string(),
    ];

    match format {
        AudioFormat::Mp3 => {
            args.extend([
                "-acodec".into(),
                "libmp3lame".into(),
                "-ab".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-flush_packets".into(),
                "1".into(),
                "-f".into(),
                "mp3".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Aac => {
            args.extend([
                "-acodec".into(),
                "aac".into(),
                "-ab".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "adts".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Ogg => {
            args.extend([
                "-acodec".into(),
                "libvorbis".into(),
                "-ab".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "ogg".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Opus => {
            args.extend([
                "-acodec".into(),
                "libopus".into(),
                "-ab".into(),
                br,
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "ogg".into(),
                "pipe:1".into(),
            ]);
        }
    }
    args
}

/// Builds FFmpeg CLI arguments for Phase 17A Video + Audio Simulcast:
/// - Output 1 (`pipe:1`): audio-only transcoded to station's `AudioFormat` for the radio mount
/// - Output 2..N (`-f flv`): H.264 + AAC pushed live to YouTube / TikTok / Twitch / Custom RTMP
/// - Optional HLS output (`video.m3u8`): live video playback for web browsers & `app-web3radio`
pub fn build_ffmpeg_video_simulcast_args(
    input_mime: &str,
    audio_format: AudioFormat,
    audio_bitrate_kbps: u32,
    rtmp_targets: &[RtmpTarget],
    hls_dir: Option<&std::path::Path>,
) -> Vec<String> {
    let input_fmt = if input_mime.contains("mp4") {
        "mp4"
    } else {
        "webm"
    };
    let br = format!("{}k", audio_bitrate_kbps.clamp(32, 320));

    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-fflags".to_string(),
        "+nobuffer+flush_packets+genpts".to_string(),
        "-f".to_string(),
        input_fmt.to_string(),
        "-i".to_string(),
        "pipe:0".to_string(),
        // Output 1: Radio audio mount (pipe:1)
        "-map".to_string(),
        "0:a:0".to_string(),
        "-vn".to_string(),
    ];

    match audio_format {
        AudioFormat::Mp3 => {
            args.extend([
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-flush_packets".into(),
                "1".into(),
                "-f".into(),
                "mp3".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Aac => {
            args.extend([
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "adts".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Ogg => {
            args.extend([
                "-c:a".into(),
                "libvorbis".into(),
                "-b:a".into(),
                br,
                "-ar".into(),
                "44100".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "ogg".into(),
                "pipe:1".into(),
            ]);
        }
        AudioFormat::Opus => {
            args.extend([
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                br,
                "-ar".into(),
                "48000".into(),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "ogg".into(),
                "pipe:1".into(),
            ]);
        }
    }

    // Output 2..N: External RTMP targets (YouTube, TikTok, Twitch, Facebook, Custom)
    for target in rtmp_targets {
        let push_url = target.full_push_url();
        if push_url.is_empty() {
            continue;
        }
        let vbr = target.video_bitrate_kbps.clamp(300, 12000);
        let buf = vbr * 2;
        let vf = match target.orientation {
            VideoOrientation::Landscape => {
                "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,format=yuv420p"
            }
            VideoOrientation::Portrait => {
                "scale=720:1280:force_original_aspect_ratio=increase,crop=720:1280,format=yuv420p"
            }
            VideoOrientation::Source => "format=yuv420p",
        };
        args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "0:a:0".into(),
            "-vf".into(),
            vf.into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-b:v".into(),
            format!("{vbr}k"),
            "-maxrate".into(),
            format!("{vbr}k"),
            "-bufsize".into(),
            format!("{buf}k"),
            "-g".into(),
            "60".into(),
            "-keyint_min".into(),
            "60".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-ar".into(),
            "44100".into(),
            "-ac".into(),
            "2".into(),
            "-f".into(),
            "flv".into(),
            push_url,
        ]);
    }

    // Optional Video HLS output for web browsers & app-web3radio
    if let Some(dir) = hls_dir {
        let seg_pattern = dir.join("video_%03d.ts").to_string_lossy().to_string();
        let playlist_path = dir.join("video.m3u8").to_string_lossy().to_string();
        args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "0:a:0".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-b:v".into(),
            "2500k".into(),
            "-g".into(),
            "60".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-ar".into(),
            "44100".into(),
            "-ac".into(),
            "2".into(),
            "-f".into(),
            "hls".into(),
            "-hls_time".into(),
            "2".into(),
            "-hls_list_size".into(),
            "5".into(),
            "-hls_flags".into(),
            "delete_segments+independent_segments".into(),
            "-hls_segment_filename".into(),
            seg_pattern,
            playlist_path,
        ]);
    }

    args
}

struct TranscoderHandle {
    child: Child,
    stdin: ChildStdin,
    reader_task: tokio::task::JoinHandle<u64>,
}

/// Serves the browser-based Web DJ & Device Audio Capture Studio console (`/public/:shortcode/dj`).
pub async fn webdj_page(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
) -> Result<Html<String>, StatusCode> {
    let mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Html(render_webdj_studio_page(&mount.station)))
}

/// WebSocket endpoint for browser live broadcasting (`/ws/dj/:shortcode`).
pub async fn webdj_ws(
    State(state): State<AppState>,
    Path(shortcode): Path<String>,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    let _mount = state
        .hub
        .by_shortcode(&shortcode)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(ws.on_upgrade(move |socket| handle_webdj_socket(state, shortcode, socket)))
}

/// Drop-in WebSocket relay alias (`/ws/relay` & `/stream-relay`) for `app-web3radio/LiveBroadcast.jsx`.
pub async fn webdj_relay_ws(
    State(state): State<AppState>,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    let mount = state
        .hub
        .mounts()
        .into_iter()
        .next()
        .ok_or(StatusCode::NOT_FOUND)?;
    let shortcode = mount.station.shortcode.clone();
    Ok(ws.on_upgrade(move |socket| handle_webdj_socket(state, shortcode, socket)))
}

async fn authenticate_webdj(
    state: &AppState,
    station: &StationConfig,
    username: &str,
    password: &str,
) -> bool {
    if let Some(db) = &state.db {
        if let Ok(Some((_dj, hash))) = db
            .get_active_dj_with_hash(station.id, username.trim())
            .await
        {
            return auth::verify_password(password, &hash);
        }
    }
    password == station.harbor_password || password == station.source_password
}

async fn spawn_ffmpeg_pipeline(
    args: Vec<String>,
    mount: std::sync::Arc<rustcast_stream::MountState>,
    rec_path: Option<String>,
    video_mode: bool,
    rtmp_count: usize,
) -> Option<TranscoderHandle> {
    let mut child = match Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(err) => {
            warn!(
                error = %err,
                "ffmpeg not available for Web DJ transcoding; falling back to raw audio passthrough"
            );
            return None;
        }
    };

    let stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;

    let mount_for_reader = std::sync::Arc::clone(&mount);
    let reader_task = tokio::spawn(async move {
        let mut rec_file = if let Some(path) = rec_path {
            tokio::fs::File::create(&path).await.ok()
        } else {
            None
        };
        let mut total_bytes: u64 = 0;
        let mut buf = vec![0u8; 4096];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    let slice = &buf[..n];
                    if let Some(f) = rec_file.as_mut() {
                        if f.write_all(slice).await.is_ok() {
                            total_bytes += n as u64;
                        }
                    }
                    mount_for_reader.publish_audio(Bytes::copy_from_slice(slice));
                }
                Err(_) => break,
            }
        }
        if let Some(mut f) = rec_file {
            let _ = f.flush().await;
        }
        total_bytes
    });

    info!(
        station = %mount.station.shortcode,
        format = %mount.station.format.as_str(),
        bitrate = mount.station.bitrate_kbps,
        video_mode,
        rtmp_count,
        "started real-time FFmpeg broadcast pipeline"
    );

    Some(TranscoderHandle {
        child,
        stdin,
        reader_task,
    })
}

async fn handle_webdj_socket(state: AppState, shortcode: String, mut socket: WebSocket) {
    let Some(mount) = state.hub.by_shortcode(&shortcode) else {
        return;
    };

    // 1. Wait for initial auth (RustCast Web DJ / Video Studio) OR init (app-web3radio LiveBroadcast.jsx) frame
    let (
        dj_name,
        initial_title,
        input_mime,
        is_legacy_init,
        video_mode,
        enable_rtmp,
        enable_hls,
        extra_rtmp,
    ) = match socket.recv().await {
        Some(Ok(Message::Text(text))) => match serde_json::from_str::<WebDjClientMsg>(&text) {
            Ok(WebDjClientMsg::Auth {
                username,
                password,
                mime_type,
                video,
                enable_rtmp,
                enable_hls,
                extra_rtmp_targets,
            }) => {
                if authenticate_webdj(&state, &mount.station, &username, &password).await {
                    let dj = if username.trim().is_empty() {
                        "Web DJ".to_string()
                    } else {
                        username.trim().to_string()
                    };
                    let default_mime = if video {
                        "video/webm;codecs=vp8,opus"
                    } else {
                        "audio/webm;codecs=opus"
                    };
                    let default_title = if video {
                        "Live Video & Radio Simulcast"
                    } else {
                        "Live Device Audio Relay"
                    };
                    (
                        dj,
                        default_title.to_string(),
                        mime_type.unwrap_or_else(|| default_mime.into()),
                        false,
                        video,
                        enable_rtmp,
                        enable_hls,
                        extra_rtmp_targets,
                    )
                } else {
                    let err_msg = serde_json::to_string(&WebDjServerMsg::AuthError {
                        error: "invalid DJ credentials".into(),
                    })
                    .unwrap_or_default();
                    let _ = socket.send(Message::Text(err_msg)).await;
                    return;
                }
            }
            Ok(WebDjClientMsg::Init {
                title,
                artist,
                mime_type,
                password,
            }) => {
                if state.require_auth {
                    let pass = password.unwrap_or_default();
                    if !authenticate_webdj(&state, &mount.station, "dj", &pass).await {
                        let err_msg = serde_json::to_string(&WebDjServerMsg::AuthError {
                            error: "invalid DJ credentials".into(),
                        })
                        .unwrap_or_default();
                        let _ = socket.send(Message::Text(err_msg)).await;
                        return;
                    }
                }
                let dj = artist
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Web3Radio DJ".to_string());
                let track_title = title
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Live DJ Set".to_string());
                (
                    dj,
                    track_title,
                    mime_type.unwrap_or_else(|| "audio/webm;codecs=opus".into()),
                    true,
                    false,
                    false,
                    false,
                    Vec::new(),
                )
            }
            _ => {
                let err_msg = serde_json::to_string(&WebDjServerMsg::AuthError {
                    error: "first message must be auth or init".into(),
                })
                .unwrap_or_default();
                let _ = socket.send(Message::Text(err_msg)).await;
                return;
            }
        },
        _ => return,
    };

    // Optional auto-recording path
    let started_at = Utc::now();
    let rec_path: Option<String> = if mount.station.enable_live_recording {
        let rec_dir = state.liq_cfg.data_dir.join(&shortcode).join("recordings");
        if tokio::fs::create_dir_all(&rec_dir).await.is_ok() {
            let ext = mount.station.format.as_str();
            let fname = format!("webdj_{}.{ext}", started_at.format("%Y-%m-%d_%H-%M-%S"));
            Some(rec_dir.join(fname).to_string_lossy().to_string())
        } else {
            None
        }
    } else {
        None
    };

    // Gather active RTMP targets & HLS output directory if broadcasting in Video Simulcast mode
    let mut active_rtmp_targets: Vec<RtmpTarget> = Vec::new();
    let mut hls_dir: Option<PathBuf> = None;
    let mut video_hls_url: Option<String> = None;

    if video_mode {
        if enable_rtmp {
            if let Some(db) = &state.db {
                if let Ok(db_targets) = db.list_enabled_rtmp_targets(mount.station.id).await {
                    active_rtmp_targets.extend(db_targets);
                }
            }
            for (idx, adhoc) in extra_rtmp.into_iter().enumerate() {
                let url = adhoc.rtmp_url.trim().to_string();
                if url.starts_with("rtmp://") || url.starts_with("rtmps://") {
                    let key = adhoc.stream_key.unwrap_or_default();
                    active_rtmp_targets.push(RtmpTarget {
                        id: 0,
                        station_id: mount.station.id,
                        name: adhoc
                            .name
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("Custom RTMP #{}", idx + 1)),
                        platform: RtmpPlatform::Custom,
                        rtmp_url: url,
                        stream_key_masked: RtmpTarget::mask_key(&key),
                        stream_key: key,
                        orientation: VideoOrientation::from_str_lossy(
                            adhoc.orientation.as_deref().unwrap_or("landscape"),
                        ),
                        video_bitrate_kbps: adhoc.video_bitrate_kbps.unwrap_or(2500),
                        is_enabled: true,
                        created_at: started_at,
                    });
                }
            }
        }
        if enable_hls {
            let dir = state.liq_cfg.data_dir.join(&shortcode).join("hls");
            if tokio::fs::create_dir_all(&dir).await.is_ok() {
                hls_dir = Some(dir);
                video_hls_url = Some(format!("/hls/{shortcode}/video.m3u8"));
            }
        }
    }

    let rtmp_target_names: Vec<String> = active_rtmp_targets
        .iter()
        .map(|t| format!("{} ({})", t.name, t.platform.as_str()))
        .collect();

    let ffmpeg_args = if video_mode {
        build_ffmpeg_video_simulcast_args(
            &input_mime,
            mount.station.format,
            mount.station.bitrate_kbps,
            &active_rtmp_targets,
            hls_dir.as_deref(),
        )
    } else {
        build_ffmpeg_transcode_args(
            &input_mime,
            mount.station.format,
            mount.station.bitrate_kbps,
        )
    };

    let mut transcoder = spawn_ffmpeg_pipeline(
        ffmpeg_args,
        std::sync::Arc::clone(&mount),
        rec_path.clone(),
        video_mode,
        active_rtmp_targets.len(),
    )
    .await;
    let transcoding = transcoder.is_some();

    if video_mode && transcoding {
        state
            .video_live
            .write()
            .expect("video_live lock poisoned")
            .insert(
                shortcode.clone(),
                VideoLiveStatus {
                    is_live: true,
                    dj: dj_name.clone(),
                    hls_url: video_hls_url.clone(),
                    rtmp_targets: rtmp_target_names.clone(),
                    started_at,
                },
            );
    }

    if is_legacy_init {
        let conn_msg = serde_json::to_string(&WebDjServerMsg::Connected {
            mount: mount.station.mount_path.clone(),
        })
        .unwrap_or_default();
        let _ = socket.send(Message::Text(conn_msg)).await;
    } else {
        let ok_msg = serde_json::to_string(&WebDjServerMsg::AuthOk {
            station: mount.station.name.clone(),
            dj: dj_name.clone(),
            transcoding,
            video: video_mode && transcoding,
            rtmp_targets: if transcoding {
                rtmp_target_names.clone()
            } else {
                Vec::new()
            },
            video_hls_url: if transcoding {
                video_hls_url.clone()
            } else {
                None
            },
        })
        .unwrap_or_default();
        let _ = socket.send(Message::Text(ok_msg)).await;
    }

    info!(station = %shortcode, dj = %dj_name, transcoding, "Web DJ connected and live");
    mount.set_online(true);
    let np_start = mount.update_metadata(
        Some(dj_name.clone()),
        Some(initial_title),
        None,
        Some(true),
    );
    dispatch_event_webhooks(&state, mount.station.id, "live_connect", &np_start).await;

    // Fallback raw recording file if FFmpeg is not available
    let mut raw_rec_file: Option<(tokio::fs::File, u64)> = if !transcoding {
        if let Some(ref path) = rec_path {
            tokio::fs::File::create(path).await.ok().map(|f| (f, 0))
        } else {
            None
        }
    } else {
        None
    };

    // 2. Stream loop: binary audio chunks -> FFmpeg stdin (or raw MountState); text -> metadata/ping
    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Binary(data) => {
                if !data.is_empty() {
                    if let Some(tr) = transcoder.as_mut() {
                        if tr.stdin.write_all(&data).await.is_err() {
                            warn!(station = %shortcode, "FFmpeg stdin closed unexpectedly");
                            break;
                        }
                    } else {
                        if let Some((f, total)) = raw_rec_file.as_mut() {
                            if f.write_all(&data).await.is_ok() {
                                *total += data.len() as u64;
                            }
                        }
                        mount.publish_audio(Bytes::from(data));
                    }
                }
            }
            Message::Text(text) => match serde_json::from_str::<WebDjClientMsg>(&text) {
                Ok(WebDjClientMsg::Metadata {
                    artist,
                    title,
                    stream_title,
                }) => {
                    let np = mount.update_metadata(artist, title, stream_title, Some(true));
                    if let Some(db) = &state.db {
                        let _ = db
                            .record_song_history(
                                mount.station.id,
                                &np.stream_title,
                                np.artist.as_deref(),
                                np.title.as_deref(),
                                true,
                                np.listener_count as i32,
                            )
                            .await;
                    }
                    dispatch_event_webhooks(&state, mount.station.id, "song_changed", &np).await;
                    let ack = serde_json::to_string(&WebDjServerMsg::MetadataOk {
                        stream_title: np.stream_title,
                    })
                    .unwrap_or_default();
                    let _ = socket.send(Message::Text(ack)).await;
                }
                Ok(WebDjClientMsg::UpdateMetadata { artist, title }) => {
                    let np = mount.update_metadata(artist, title, None, Some(true));
                    if let Some(db) = &state.db {
                        let _ = db
                            .record_song_history(
                                mount.station.id,
                                &np.stream_title,
                                np.artist.as_deref(),
                                np.title.as_deref(),
                                true,
                                np.listener_count as i32,
                            )
                            .await;
                    }
                    dispatch_event_webhooks(&state, mount.station.id, "song_changed", &np).await;
                }
                Ok(WebDjClientMsg::Stop) => {
                    let disc = serde_json::to_string(&WebDjServerMsg::Disconnected)
                        .unwrap_or_default();
                    let _ = socket.send(Message::Text(disc)).await;
                    break;
                }
                Ok(WebDjClientMsg::Ping) => {
                    let pong = serde_json::to_string(&WebDjServerMsg::Pong).unwrap_or_default();
                    let _ = socket.send(Message::Text(pong)).await;
                }
                _ => {}
            },
            Message::Close(_) => break,
            _ => {}
        }
    }

    // 3. Cleanup transcoder & finalize recording on disconnect
    let recorded_bytes = if let Some(mut tr) = transcoder {
        drop(tr.stdin);
        let _ = tr.child.kill().await;
        let _ = tr.child.wait().await;
        tr.reader_task.await.unwrap_or(0)
    } else if let Some((mut f, total)) = raw_rec_file {
        let _ = f.flush().await;
        total
    } else {
        0
    };

    let np_end = mount.update_metadata(None, None, None, Some(false));
    mount.set_online(false);
    if video_mode {
        state
            .video_live
            .write()
            .expect("video_live lock poisoned")
            .remove(&shortcode);
    }
    dispatch_event_webhooks(&state, mount.station.id, "live_disconnect", &np_end).await;

    if let Some(path) = rec_path {
        if recorded_bytes > 0 {
            let duration_secs = (Utc::now() - started_at).num_seconds().max(0) as u64;
            if let Some(db) = &state.db {
                let title = format!("Web DJ Live ({dj_name})");
                let _ = db
                    .create_live_recording(
                        mount.station.id,
                        &dj_name,
                        &title,
                        &path,
                        recorded_bytes,
                        duration_secs,
                    )
                    .await;
            }
        }
    }

    info!(station = %shortcode, dj = %dj_name, "Web DJ disconnected");
}

async fn dispatch_event_webhooks(
    state: &AppState,
    station_id: u64,
    event: &str,
    np: &rustcast_core::NowPlaying,
) {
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

/// Renders the browser-based Web DJ & Video Live Broadcast Studio (`/public/:shortcode/dj`).
pub fn render_webdj_studio_page(station: &StationConfig) -> String {
    let name = station
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let shortcode = &station.shortcode;

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — RustCast Live Video &amp; Audio Studio</title>
  <style>
    :root {{
      --bg1: #18181b; --bg2: #09090b; --border: rgba(63,63,70,0.5);
      --text: #fafafa; --muted: #a1a1aa; --fuchsia: #c026d3; --violet: #7c3aed;
      --green: #10b981; --red: #ef4444; --amber: #f59e0b;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: linear-gradient(145deg, var(--bg1), var(--bg2));
      color: var(--text); padding: 1.5rem 1rem 3rem; min-height: 100vh;
    }}
    .wrap {{ max-width: 1120px; margin: 0 auto; }}
    .card {{
      background: linear-gradient(145deg, var(--bg1), var(--bg2));
      box-shadow: 6px 6px 12px #000, -5px -5px 10px #27272a;
      border: 1px solid var(--border); border-radius: 16px; padding: 1.25rem; margin-bottom: 1rem;
    }}
    .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 1rem; }}
    .row {{ display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: center; }}
    .between {{ justify-content: space-between; }}
    h1 {{ margin: 0; font-size: 1.45rem; color: #e879f9; }}
    h2 {{ margin: 0 0 0.7rem; font-size: 1rem; }}
    .badge {{ padding: 0.25rem 0.75rem; border-radius: 999px; font-size: 0.78rem; font-weight: 700; background: #27272a; }}
    .badge.live {{ background: rgba(239, 68, 68, 0.22); color: #fca5a5; border: 1px solid rgba(239,68,68,0.4); }}
    .badge.active {{ background: rgba(16, 185, 129, 0.2); color: #34d399; }}
    .badge.yt {{ background: rgba(239, 68, 68, 0.18); color: #f87171; }}
    .badge.tt {{ background: rgba(232, 121, 249, 0.18); color: #e879f9; }}
    input[type="text"], input[type="password"], select {{
      background: #09090b; color: var(--text); border: 1px solid #3f3f46;
      padding: 0.48rem 0.75rem; border-radius: 10px; font-size: 0.88rem;
    }}
    button {{
      background: #27272a; color: var(--text); border: 1px solid #3f3f46;
      padding: 0.5rem 0.95rem; border-radius: 10px; cursor: pointer; font-weight: 600; font-size: 0.86rem;
    }}
    button.primary {{ background: linear-gradient(45deg, var(--fuchsia), var(--violet)); border: none; color: #fff; }}
    button.danger {{ background: var(--red); border-color: var(--red); color: #fff; }}
    .meter-wrap {{ width: 100%; height: 12px; background: #020617; border-radius: 999px; overflow: hidden; margin-top: 0.75rem; }}
    .meter-bar {{ height: 100%; width: 0%; background: linear-gradient(90deg, var(--green), var(--fuchsia), var(--red)); transition: width 60ms linear; }}
    .muted {{ color: var(--muted); font-size: 0.84rem; }}
    label {{ font-size: 0.82rem; color: var(--muted); display: block; margin-top: 0.6rem; }}
    input[type="range"] {{ width: 100%; accent-color: var(--fuchsia); }}
    .stage-wrap {{
      background: #020617; border: 1px solid #27272a; border-radius: 14px;
      overflow: hidden; display: flex; justify-content: center; align-items: center;
      margin-bottom: 0.8rem; position: relative;
    }}
    canvas#video-stage {{ max-width: 100%; max-height: 390px; display: block; }}
    .pill-list {{ display: flex; gap: 0.45rem; flex-wrap: wrap; margin-top: 0.45rem; }}
    a {{ color: #e879f9; }}
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <div class="row between">
        <div>
          <h1>RustCast Web DJ Studio &amp; Live Video — {name}</h1>
          <div class="muted">Broadcast Radio Audio + Live Video Simulcast to YouTube, TikTok, Twitch &amp; Web HLS simultaneously</div>
        </div>
        <span id="air-badge" class="badge">OFF AIR</span>
      </div>

      <div class="row" style="margin-top:0.9rem">
        <select id="broadcast-mode" onchange="onModeChange()">
          <option value="video" selected>Video + Audio Simulcast (YouTube / TikTok / Radio)</option>
          <option value="audio">Audio-Only Radio Relay</option>
        </select>
        <input type="text" id="dj-user" placeholder="DJ Username" value="dj" />
        <input type="password" id="dj-pass" placeholder="DJ / Harbor Password" />
        <button class="primary" id="btn-live" onclick="toggleBroadcast()">Go Live</button>
        <span id="status-msg" class="muted">Ready</span>
      </div>

      <div class="meter-wrap"><div id="vu-bar" class="meter-bar"></div></div>
      <div id="hls-info" class="muted" style="margin-top:0.5rem;display:none"></div>
    </div>

    <!-- VIDEO COMPOSITOR & MULTI-RTMP PANEL -->
    <div id="video-studio-panel" class="grid">
      <div class="card" style="grid-column: span 1;">
        <div class="row between">
          <h2>Video Stage (Webcam + Screen + Overlay)</h2>
          <span id="cam-badge" class="badge">No Camera</span>
        </div>
        <div class="stage-wrap">
          <canvas id="video-stage" width="1280" height="720"></canvas>
        </div>
        <div class="row">
          <button class="primary" id="btn-cam" onclick="toggleCamera()">Enable Webcam</button>
          <button id="btn-screen" onclick="toggleScreenVideo()">Share Screen + Audio</button>
          <select id="cam-device" onchange="switchCameraDevice()">
            <option value="">Default Camera</option>
          </select>
        </div>
        <div class="row" style="margin-top:0.65rem">
          <select id="stage-layout" onchange="updateStageSize()">
            <option value="pip">16:9 Screen + Camera PiP (YouTube)</option>
            <option value="cam">16:9 Camera Full (YouTube)</option>
            <option value="screen">16:9 Screen Full</option>
            <option value="portrait">9:16 Portrait Camera (TikTok)</option>
          </select>
          <label style="margin:0;display:flex;align-items:center;gap:0.35rem">
            <input type="checkbox" id="chk-overlay" checked /> Show Live &amp; Now Playing Overlay
          </label>
        </div>
      </div>

      <div class="card">
        <div class="row between">
          <h2>Multi-RTMP Destinations (YouTube / TikTok)</h2>
          <button onclick="loadRtmpTargets()" style="padding:0.3rem 0.65rem;font-size:0.78rem">Refresh</button>
        </div>
        <div class="muted">Enabled station RTMP targets will receive this video live stream automatically:</div>
        <div id="rtmp-target-pills" class="pill-list">
          <span class="badge">Loading targets...</span>
        </div>

        <label style="margin-top:0.85rem">Quick Ad-Hoc RTMP Push (optional — YouTube / TikTok / Custom)</label>
        <div class="row" style="margin-top:0.35rem">
          <select id="adhoc-preset" onchange="applyAdhocPreset()">
            <option value="">Preset Platform...</option>
            <option value="youtube">YouTube Live (RTMPS)</option>
            <option value="tiktok">TikTok Live (RTMP)</option>
            <option value="twitch">Twitch (RTMP)</option>
          </select>
          <select id="adhoc-orient">
            <option value="landscape">16:9 Landscape</option>
            <option value="portrait">9:16 Portrait (TikTok)</option>
            <option value="source">Source Ratio</option>
          </select>
        </div>
        <input type="text" id="adhoc-url" placeholder="rtmps://a.rtmps.youtube.com/live2" style="width:100%;margin-top:0.45rem" />
        <input type="password" id="adhoc-key" placeholder="Stream Key (optional if saved in Admin)" style="width:100%;margin-top:0.45rem" />

        <div class="row" style="margin-top:0.75rem">
          <label style="margin:0;display:flex;align-items:center;gap:0.35rem">
            <input type="checkbox" id="chk-rtmp" checked /> Push to RTMP Targets
          </label>
          <label style="margin:0;display:flex;align-items:center;gap:0.35rem">
            <input type="checkbox" id="chk-hls" checked /> Publish Web Video HLS
          </label>
        </div>
        <div class="muted" style="margin-top:0.55rem">
          Manage permanent YouTube/TikTok Stream Keys in <a href="/" target="_blank">Admin Dashboard &rarr; Mounts &amp; Relays</a>.
        </div>
      </div>
    </div>

    <div class="grid">
      <!-- DEVICE / SYSTEM AUDIO CAPTURE -->
      <div class="card">
        <div class="row between">
          <h2>System / Device Audio Capture</h2>
          <span id="sys-badge" class="badge">Inactive</span>
        </div>
        <p class="muted" style="margin:0.2rem 0 0.7rem">
          Capture audio from Spotify, YouTube, VirtualDJ, rekordbox, or any browser tab/desktop window.
        </p>
        <button class="primary" id="btn-sys" onclick="toggleSystemAudio()">Capture System / Tab Audio</button>
        <label>System Audio Gain</label>
        <input type="range" id="sys-gain" min="0" max="2" step="0.05" value="1" oninput="updateGains()" />
      </div>

      <!-- AUDIO INPUT DEVICE (MIC / USB MIXER / VIRTUAL CABLE) -->
      <div class="card">
        <div class="row between">
          <h2>Audio Input Device (Mic / Line-In)</h2>
          <span id="mic-badge" class="badge">Muted</span>
        </div>
        <label>Select Input Device (Mic, USB Interface, VB-Cable, BlackHole)</label>
        <select id="mic-device" style="width:100%;margin-top:0.35rem" onchange="switchMicDevice()">
          <option value="">Default Audio Input</option>
        </select>
        <div class="row" style="margin-top:0.65rem">
          <button onclick="toggleMic()" id="btn-mic">Enable Input Device</button>
          <button onclick="refreshDevices()">Refresh Devices</button>
        </div>
        <label>Input Gain</label>
        <input type="range" id="mic-gain" min="0" max="2" step="0.05" value="1" oninput="updateGains()" />
      </div>
    </div>

    <div class="card">
      <h2>Live Metadata (Updates Radio ICY + Video Overlay)</h2>
      <div class="row">
        <input type="text" id="meta-artist" placeholder="Artist" />
        <input type="text" id="meta-title" placeholder="Track / Show Title" style="flex:1;min-width:180px" />
        <button class="primary" onclick="sendMetadata()">Update Now Playing</button>
      </div>
    </div>

    <div class="grid">
      <div class="card">
        <h2>Deck A</h2>
        <input type="file" id="deck-a-file" accept="audio/*" onchange="loadDeck('a', this)" />
        <audio id="deck-a-audio" controls style="width:100%;margin-top:0.5rem"></audio>
      </div>

      <div class="card">
        <h2>Deck B</h2>
        <input type="file" id="deck-b-file" accept="audio/*" onchange="loadDeck('b', this)" />
        <audio id="deck-b-audio" controls style="width:100%;margin-top:0.5rem"></audio>
      </div>
    </div>

    <div class="card">
      <h2>Deck Crossfader (Deck A &harr; Deck B)</h2>
      <input type="range" id="crossfader" min="0" max="1" step="0.01" value="0.5" oninput="updateGains()" />
    </div>
  </div>

  <!-- Hidden video elements feeding the canvas compositor -->
  <video id="cam-video" autoplay playsinline muted style="display:none"></video>
  <video id="screen-video" autoplay playsinline muted style="display:none"></video>

  <script>
    const shortcode = "{shortcode}";
    const stationName = "{name}";
    let audioCtx = null, destNode = null, analyser = null;
    let sysGain = null, micGain = null, deckAGain = null, deckBGain = null;
    let sysStream = null, sysSource = null;
    let micStream = null, micSource = null;
    let camStream = null, screenStream = null;
    let ws = null, recorder = null, isLive = false;
    let overlayNowPlaying = "Live Broadcast";

    const stage = document.getElementById('video-stage');
    const stageCtx = stage.getContext('2d');
    const camVideo = document.getElementById('cam-video');
    const screenVideo = document.getElementById('screen-video');

    function onModeChange() {{
      const mode = document.getElementById('broadcast-mode').value;
      document.getElementById('video-studio-panel').style.display = mode === 'video' ? 'grid' : 'none';
    }}

    function updateStageSize() {{
      const layout = document.getElementById('stage-layout').value;
      if (layout === 'portrait') {{
        stage.width = 720; stage.height = 1280;
      }} else {{
        stage.width = 1280; stage.height = 720;
      }}
    }}

    function drawCover(ctx, video, x, y, w, h) {{
      if (!video || video.readyState < 2 || !video.videoWidth) return false;
      const vr = video.videoWidth / video.videoHeight;
      const cr = w / h;
      let sx = 0, sy = 0, sw = video.videoWidth, sh = video.videoHeight;
      if (vr > cr) {{
        sw = video.videoHeight * cr;
        sx = (video.videoWidth - sw) / 2;
      }} else {{
        sh = video.videoWidth / cr;
        sy = (video.videoHeight - sh) / 2;
      }}
      ctx.drawImage(video, sx, sy, sw, sh, x, y, w, h);
      return true;
    }}

    function renderStageFrame() {{
      const w = stage.width, h = stage.height;
      const grad = stageCtx.createLinearGradient(0, 0, w, h);
      grad.addColorStop(0, '#18181b');
      grad.addColorStop(1, '#2e1065');
      stageCtx.fillStyle = grad;
      stageCtx.fillRect(0, 0, w, h);

      const layout = document.getElementById('stage-layout').value;
      let drewAny = false;

      if (layout === 'screen') {{
        drewAny = drawCover(stageCtx, screenVideo, 0, 0, w, h) || drawCover(stageCtx, camVideo, 0, 0, w, h);
      }} else if (layout === 'cam' || layout === 'portrait') {{
        drewAny = drawCover(stageCtx, camVideo, 0, 0, w, h) || drawCover(stageCtx, screenVideo, 0, 0, w, h);
      }} else {{
        // PiP: Screen background + Camera bottom-right
        const hasScreen = drawCover(stageCtx, screenVideo, 0, 0, w, h);
        if (hasScreen) {{
          drewAny = true;
          if (camVideo.readyState >= 2 && camVideo.videoWidth) {{
            const pw = Math.round(w * 0.26), ph = Math.round(h * 0.26);
            const px = w - pw - 28, py = h - ph - 88;
            stageCtx.fillStyle = '#09090b';
            stageCtx.fillRect(px - 4, py - 4, pw + 8, ph + 8);
            drawCover(stageCtx, camVideo, px, py, pw, ph);
          }}
        }} else {{
          drewAny = drawCover(stageCtx, camVideo, 0, 0, w, h);
        }}
      }}

      if (!drewAny) {{
        stageCtx.fillStyle = '#e879f9';
        stageCtx.font = 'bold 40px system-ui, sans-serif';
        stageCtx.textAlign = 'center';
        stageCtx.fillText(stationName, w / 2, h / 2 - 14);
        stageCtx.fillStyle = '#a1a1aa';
        stageCtx.font = '22px system-ui, sans-serif';
        stageCtx.fillText('Enable Webcam or Share Screen to broadcast video', w / 2, h / 2 + 28);
        stageCtx.textAlign = 'left';
      }}

      if (document.getElementById('chk-overlay').checked) {{
        // Top-left LIVE / Station badge
        stageCtx.fillStyle = isLive ? 'rgba(239,68,68,0.9)' : 'rgba(24,24,27,0.78)';
        stageCtx.fillRect(24, 24, 110, 38);
        stageCtx.fillStyle = '#ffffff';
        stageCtx.font = 'bold 18px system-ui, sans-serif';
        stageCtx.fillText(isLive ? '● LIVE' : 'PREVIEW', 40, 49);

        stageCtx.fillStyle = 'rgba(24,24,27,0.78)';
        stageCtx.fillRect(144, 24, Math.min(w - 168, 360), 38);
        stageCtx.fillStyle = '#e879f9';
        stageCtx.font = 'bold 18px system-ui, sans-serif';
        stageCtx.fillText(stationName, 160, 49);

        // Bottom Now Playing ticker bar
        stageCtx.fillStyle = 'rgba(9,9,11,0.82)';
        stageCtx.fillRect(0, h - 64, w, 64);
        stageCtx.fillStyle = '#c026d3';
        stageCtx.fillRect(0, h - 64, 8, 64);
        stageCtx.fillStyle = '#fafafa';
        stageCtx.font = 'bold 22px system-ui, sans-serif';
        stageCtx.fillText('♫  ' + overlayNowPlaying, 28, h - 24);
      }}

      requestAnimationFrame(renderStageFrame);
    }}
    requestAnimationFrame(renderStageFrame);

    function applyAdhocPreset() {{
      const p = document.getElementById('adhoc-preset').value;
      const urlEl = document.getElementById('adhoc-url');
      const orEl = document.getElementById('adhoc-orient');
      if (p === 'youtube') {{
        urlEl.value = 'rtmps://a.rtmps.youtube.com/live2';
        orEl.value = 'landscape';
      }} else if (p === 'tiktok') {{
        urlEl.value = 'rtmp://push-rtmp-l11-sg01.tiktokcdn.com/game';
        orEl.value = 'portrait';
      }} else if (p === 'twitch') {{
        urlEl.value = 'rtmp://live.twitch.tv/app';
        orEl.value = 'landscape';
      }}
    }}

    async function loadRtmpTargets() {{
      try {{
        const list = await (await fetch(`/api/stations/${{shortcode}}/rtmp-targets`)).json();
        const box = document.getElementById('rtmp-target-pills');
        if (!list.length) {{
          box.innerHTML = '<span class="badge">No saved RTMP targets (use Quick Ad-Hoc below or Admin Dashboard)</span>';
          return;
        }}
        box.innerHTML = list.map((t) => {{
          const cls = t.platform === 'youtube' ? 'yt' : (t.platform === 'tiktok' ? 'tt' : 'active');
          const st = t.is_enabled ? 'ON' : 'OFF';
          return `<span class="badge ${{t.is_enabled ? cls : ''}}">${{t.name}} (${{t.platform}} · ${{t.orientation}} · ${{st}})</span>`;
        }}).join('');
      }} catch (_) {{}}
    }}

    function ensureAudioGraph() {{
      if (audioCtx) return;
      audioCtx = new (window.AudioContext || window.webkitAudioContext)();
      destNode = audioCtx.createMediaStreamDestination();
      analyser = audioCtx.createAnalyser();
      analyser.fftSize = 256;

      sysGain = audioCtx.createGain();
      micGain = audioCtx.createGain();
      deckAGain = audioCtx.createGain();
      deckBGain = audioCtx.createGain();

      const srcA = audioCtx.createMediaElementSource(document.getElementById('deck-a-audio'));
      const srcB = audioCtx.createMediaElementSource(document.getElementById('deck-b-audio'));
      srcA.connect(deckAGain);
      srcB.connect(deckBGain);

      [sysGain, micGain, deckAGain, deckBGain].forEach((g) => {{
        g.connect(destNode);
        g.connect(analyser);
      }});

      deckAGain.connect(audioCtx.destination);
      deckBGain.connect(audioCtx.destination);

      updateGains();
      requestAnimationFrame(drawMeter);
    }}

    function drawMeter() {{
      if (analyser) {{
        const arr = new Uint8Array(analyser.frequencyBinCount);
        analyser.getByteFrequencyData(arr);
        const avg = arr.reduce((a, b) => a + b, 0) / arr.length;
        document.getElementById('vu-bar').style.width = Math.min(100, (avg / 140) * 100) + '%';
      }}
      requestAnimationFrame(drawMeter);
    }}

    function updateGains() {{
      if (!audioCtx) return;
      const cf = parseFloat(document.getElementById('crossfader').value);
      deckAGain.gain.value = Math.cos(cf * Math.PI * 0.5);
      deckBGain.gain.value = Math.cos((1 - cf) * Math.PI * 0.5);
      sysGain.gain.value = parseFloat(document.getElementById('sys-gain').value);
      micGain.gain.value = parseFloat(document.getElementById('mic-gain').value);
    }}

    async function refreshDevices() {{
      if (!navigator.mediaDevices?.enumerateDevices) return;
      const devices = await navigator.mediaDevices.enumerateDevices();
      const micSel = document.getElementById('mic-device');
      const camSel = document.getElementById('cam-device');
      const prevMic = micSel.value, prevCam = camSel.value;
      micSel.innerHTML = '<option value="">Default Audio Input</option>';
      camSel.innerHTML = '<option value="">Default Camera</option>';
      devices.filter((d) => d.kind === 'audioinput').forEach((d, idx) => {{
        const opt = document.createElement('option');
        opt.value = d.deviceId;
        opt.textContent = d.label || `Audio Input #${{idx + 1}}`;
        micSel.appendChild(opt);
      }});
      devices.filter((d) => d.kind === 'videoinput').forEach((d, idx) => {{
        const opt = document.createElement('option');
        opt.value = d.deviceId;
        opt.textContent = d.label || `Camera #${{idx + 1}}`;
        camSel.appendChild(opt);
      }});
      if (prevMic) micSel.value = prevMic;
      if (prevCam) camSel.value = prevCam;
    }}

    async function toggleCamera() {{
      if (camStream) {{
        camStream.getTracks().forEach((t) => t.stop());
        camStream = null;
        camVideo.srcObject = null;
        document.getElementById('btn-cam').textContent = 'Enable Webcam';
        document.getElementById('cam-badge').textContent = 'No Camera';
        document.getElementById('cam-badge').className = 'badge';
        return;
      }}
      const deviceId = document.getElementById('cam-device').value;
      try {{
        camStream = await navigator.mediaDevices.getUserMedia({{
          video: deviceId ? {{ deviceId: {{ exact: deviceId }}, width: 1280, height: 720 }} : {{ width: 1280, height: 720 }},
          audio: false
        }});
        camVideo.srcObject = camStream;
        await camVideo.play();
        document.getElementById('btn-cam').textContent = 'Stop Webcam';
        document.getElementById('cam-badge').textContent = 'Camera Active';
        document.getElementById('cam-badge').className = 'badge active';
        refreshDevices();
      }} catch (err) {{
        document.getElementById('status-msg').textContent = 'Camera error: ' + err.message;
      }}
    }}

    async function switchCameraDevice() {{
      if (camStream) {{
        await toggleCamera();
        await toggleCamera();
      }}
    }}

    async function toggleScreenVideo() {{
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') await audioCtx.resume();
      if (screenStream) {{
        screenStream.getTracks().forEach((t) => t.stop());
        screenStream = null;
        screenVideo.srcObject = null;
        document.getElementById('btn-screen').textContent = 'Share Screen + Audio';
        return;
      }}
      try {{
        screenStream = await navigator.mediaDevices.getDisplayMedia({{
          video: {{ width: 1280, height: 720, frameRate: 30 }},
          audio: {{ echoCancellation: false, noiseSuppression: false, autoGainControl: false }}
        }});
        screenVideo.srcObject = screenStream;
        await screenVideo.play();
        const audioTracks = screenStream.getAudioTracks();
        if (audioTracks.length) {{
          if (sysSource) sysSource.disconnect();
          sysStream = new MediaStream(audioTracks);
          sysSource = audioCtx.createMediaStreamSource(sysStream);
          sysSource.connect(sysGain);
          document.getElementById('sys-badge').textContent = 'Capturing (Screen)';
          document.getElementById('sys-badge').className = 'badge active';
        }}
        screenStream.getVideoTracks()[0].onended = () => {{ if (screenStream) toggleScreenVideo(); }};
        document.getElementById('btn-screen').textContent = 'Stop Screen Share';
      }} catch (err) {{
        document.getElementById('status-msg').textContent = 'Screen share cancelled: ' + err.message;
      }}
    }}

    async function toggleSystemAudio() {{
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') await audioCtx.resume();
      if (sysStream) {{
        sysStream.getTracks().forEach((t) => t.stop());
        if (sysSource) sysSource.disconnect();
        sysStream = null; sysSource = null;
        document.getElementById('btn-sys').textContent = 'Capture System / Tab Audio';
        document.getElementById('sys-badge').textContent = 'Inactive';
        document.getElementById('sys-badge').className = 'badge';
        return;
      }}
      try {{
        const stream = await navigator.mediaDevices.getDisplayMedia({{
          video: true,
          audio: {{ echoCancellation: false, noiseSuppression: false, autoGainControl: false }}
        }});
        stream.getVideoTracks().forEach((t) => t.stop());
        const audioTracks = stream.getAudioTracks();
        if (!audioTracks.length) {{
          document.getElementById('status-msg').textContent = 'No audio track shared — check "Share audio" in the dialog!';
          return;
        }}
        sysStream = new MediaStream(audioTracks);
        sysSource = audioCtx.createMediaStreamSource(sysStream);
        sysSource.connect(sysGain);
        audioTracks[0].onended = () => {{ if (sysStream) toggleSystemAudio(); }};
        document.getElementById('btn-sys').textContent = 'Stop System Audio Capture';
        document.getElementById('sys-badge').textContent = 'Capturing';
        document.getElementById('sys-badge').className = 'badge active';
        document.getElementById('status-msg').textContent = 'System/Tab audio capture active!';
      }} catch (err) {{
        document.getElementById('status-msg').textContent = 'System capture cancelled: ' + err.message;
      }}
    }}

    async function toggleMic() {{
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') await audioCtx.resume();
      if (micStream) {{
        micStream.getTracks().forEach((t) => t.stop());
        if (micSource) micSource.disconnect();
        micStream = null; micSource = null;
        document.getElementById('btn-mic').textContent = 'Enable Input Device';
        document.getElementById('mic-badge').textContent = 'Muted';
        document.getElementById('mic-badge').className = 'badge';
        return;
      }}
      const deviceId = document.getElementById('mic-device').value;
      const constraints = {{
        audio: deviceId
          ? {{ deviceId: {{ exact: deviceId }}, echoCancellation: false, noiseSuppression: false, autoGainControl: false }}
          : {{ echoCancellation: false, noiseSuppression: false, autoGainControl: false }}
      }};
      try {{
        micStream = await navigator.mediaDevices.getUserMedia(constraints);
        micSource = audioCtx.createMediaStreamSource(micStream);
        micSource.connect(micGain);
        document.getElementById('btn-mic').textContent = 'Mute Input Device';
        document.getElementById('mic-badge').textContent = 'Live';
        document.getElementById('mic-badge').className = 'badge active';
        refreshDevices();
      }} catch (err) {{
        document.getElementById('status-msg').textContent = 'Input error: ' + err.message;
      }}
    }}

    async function switchMicDevice() {{
      if (micStream) {{
        await toggleMic();
        await toggleMic();
      }}
    }}

    function loadDeck(which, input) {{
      ensureAudioGraph();
      const file = input.files[0];
      if (!file) return;
      document.getElementById(`deck-${{which}}-audio`).src = URL.createObjectURL(file);
      const title = file.name.replace(/\.[^/.]+$/, '');
      document.getElementById('meta-title').value = title;
      overlayNowPlaying = title;
    }}

    function toggleBroadcast() {{
      if (isLive) {{ stopBroadcast(); return; }}
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') audioCtx.resume();

      const isVideo = document.getElementById('broadcast-mode').value === 'video';
      const mime = isVideo
        ? (MediaRecorder.isTypeSupported('video/webm;codecs=vp8,opus') ? 'video/webm;codecs=vp8,opus' : 'video/webm')
        : (MediaRecorder.isTypeSupported('audio/webm;codecs=opus') ? 'audio/webm;codecs=opus' : 'audio/webm');

      const extraTargets = [];
      const adhocUrl = document.getElementById('adhoc-url').value.trim();
      if (isVideo && adhocUrl) {{
        extraTargets.push({{
          name: document.getElementById('adhoc-preset').value || 'Quick RTMP',
          rtmp_url: adhocUrl,
          stream_key: document.getElementById('adhoc-key').value.trim(),
          orientation: document.getElementById('adhoc-orient').value,
          video_bitrate_kbps: 2500
        }});
      }}

      const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
      ws = new WebSocket(`${{proto}}//${{location.host}}/ws/dj/${{shortcode}}`);
      ws.binaryType = 'arraybuffer';

      ws.onopen = () => {{
        ws.send(JSON.stringify({{
          type: 'auth',
          username: document.getElementById('dj-user').value.trim(),
          password: document.getElementById('dj-pass').value,
          mimeType: mime,
          video: isVideo,
          enable_rtmp: document.getElementById('chk-rtmp').checked,
          enable_hls: document.getElementById('chk-hls').checked,
          extra_rtmp_targets: extraTargets
        }}));
      }};

      ws.onmessage = (ev) => {{
        const msg = JSON.parse(ev.data);
        if (msg.type === 'auth_ok') {{
          isLive = true;
          document.getElementById('air-badge').textContent = msg.video ? 'LIVE VIDEO + RADIO' : 'ON AIR';
          document.getElementById('air-badge').className = 'badge live';
          document.getElementById('btn-live').textContent = 'Stop Broadcast';
          document.getElementById('btn-live').className = 'danger';
          const rtmpSummary = (msg.rtmp_targets && msg.rtmp_targets.length)
            ? ` · RTMP: ${{msg.rtmp_targets.join(', ')}}` : '';
          document.getElementById('status-msg').textContent =
            `Live as ${{msg.dj}} (${{msg.transcoding ? 'FFmpeg active' : 'raw passthrough'}})${{rtmpSummary}}`;

          if (msg.video_hls_url) {{
            const hlsEl = document.getElementById('hls-info');
            hlsEl.style.display = 'block';
            hlsEl.innerHTML = `Video HLS Live Stream: <a href="${{msg.video_hls_url}}" target="_blank">${{location.origin}}${{msg.video_hls_url}}</a>`;
          }}

          let streamToRecord;
          if (isVideo) {{
            const canvasStream = stage.captureStream(30);
            streamToRecord = new MediaStream([
              ...canvasStream.getVideoTracks(),
              ...destNode.stream.getAudioTracks()
            ]);
          }} else {{
            streamToRecord = destNode.stream;
          }}

          const recOpts = isVideo
            ? {{ mimeType: mime, videoBitsPerSecond: 2500000, audioBitsPerSecond: 128000 }}
            : {{ mimeType: mime, audioBitsPerSecond: 128000 }};
          recorder = new MediaRecorder(streamToRecord, recOpts);
          recorder.ondataavailable = async (e) => {{
            if (e.data.size > 0 && ws && ws.readyState === WebSocket.OPEN) {{
              ws.send(await e.data.arrayBuffer());
            }}
          }};
          recorder.start(250);
        }} else if (msg.type === 'auth_error') {{
          document.getElementById('status-msg').textContent = msg.error;
          stopBroadcast();
        }} else if (msg.type === 'metadata_ok') {{
          overlayNowPlaying = msg.stream_title;
          document.getElementById('status-msg').textContent = `Now playing: ${{msg.stream_title}}`;
        }}
      }};

      ws.onclose = () => stopBroadcast();
    }}

    function stopBroadcast() {{
      isLive = false;
      if (recorder && recorder.state !== 'inactive') recorder.stop();
      if (ws && ws.readyState === WebSocket.OPEN) ws.close();
      recorder = null; ws = null;
      document.getElementById('air-badge').textContent = 'OFF AIR';
      document.getElementById('air-badge').className = 'badge';
      document.getElementById('btn-live').textContent = 'Go Live';
      document.getElementById('btn-live').className = 'primary';
      document.getElementById('hls-info').style.display = 'none';
    }}

    function sendMetadata() {{
      const artist = document.getElementById('meta-artist').value.trim();
      const title = document.getElementById('meta-title').value.trim();
      if (artist && title) overlayNowPlaying = `${{artist}} - ${{title}}`;
      else if (title) overlayNowPlaying = title;
      if (!ws || ws.readyState !== WebSocket.OPEN) return;
      ws.send(JSON.stringify({{
        type: 'metadata',
        artist: artist || null,
        title: title || null,
      }}));
    }}

    refreshDevices();
    loadRtmpTargets();
  </script>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_webdj_client_messages() {
        let auth: WebDjClientMsg = serde_json::from_str(
            r#"{"type":"auth","username":"dj1","password":"secret","video":true}"#,
        )
        .unwrap();
        assert!(matches!(auth, WebDjClientMsg::Auth { video: true, .. }));

        let meta: WebDjClientMsg =
            serde_json::from_str(r#"{"type":"metadata","artist":"A","title":"B"}"#).unwrap();
        assert!(matches!(meta, WebDjClientMsg::Metadata { .. }));

        let ping: WebDjClientMsg = serde_json::from_str(r#"{"type":"ping"}"#).unwrap();
        assert!(matches!(ping, WebDjClientMsg::Ping));
    }

    #[test]
    fn builds_ffmpeg_transcode_args_for_mp3_and_opus() {
        let mp3_args = build_ffmpeg_transcode_args("audio/webm;codecs=opus", AudioFormat::Mp3, 128);
        assert!(mp3_args.contains(&"webm".to_string()));
        assert!(mp3_args.contains(&"libmp3lame".to_string()));
        assert!(mp3_args.contains(&"128k".to_string()));

        let aac_args = build_ffmpeg_transcode_args("audio/webm", AudioFormat::Aac, 64);
        assert!(aac_args.contains(&"aac".to_string()));
        assert!(aac_args.contains(&"adts".to_string()));
    }

    #[test]
    fn builds_ffmpeg_video_simulcast_args_for_youtube_tiktok_and_hls() {
        let now = Utc::now();
        let targets = vec![
            RtmpTarget {
                id: 1,
                station_id: 1,
                name: "YouTube Main".into(),
                platform: RtmpPlatform::Youtube,
                rtmp_url: "rtmps://a.rtmps.youtube.com/live2".into(),
                stream_key: "yt-key-1234".into(),
                stream_key_masked: "••••1234".into(),
                orientation: VideoOrientation::Landscape,
                video_bitrate_kbps: 3000,
                is_enabled: true,
                created_at: now,
            },
            RtmpTarget {
                id: 2,
                station_id: 1,
                name: "TikTok Live".into(),
                platform: RtmpPlatform::Tiktok,
                rtmp_url: "rtmp://push-rtmp.tiktokcdn.com/game".into(),
                stream_key: "tt-key-9999".into(),
                stream_key_masked: "••••9999".into(),
                orientation: VideoOrientation::Portrait,
                video_bitrate_kbps: 2500,
                is_enabled: true,
                created_at: now,
            },
        ];

        let hls_path = PathBuf::from("/tmp/rustcast_hls_test");
        let args = build_ffmpeg_video_simulcast_args(
            "video/webm;codecs=vp8,opus",
            AudioFormat::Mp3,
            128,
            &targets,
            Some(&hls_path),
        );

        // Radio audio split
        assert!(args.contains(&"libmp3lame".to_string()));
        assert!(args.contains(&"pipe:1".to_string()));
        // YouTube 16:9 + TikTok 9:16 RTMP outputs
        assert!(args.contains(&"rtmps://a.rtmps.youtube.com/live2/yt-key-1234".to_string()));
        assert!(args.contains(&"rtmp://push-rtmp.tiktokcdn.com/game/tt-key-9999".to_string()));
        assert!(args.iter().any(|a| a.contains("scale=1280:720")));
        assert!(args.iter().any(|a| a.contains("crop=720:1280")));
        // Video HLS output
        assert!(args.contains(&"hls".to_string()));
        assert!(args.iter().any(|a| a.ends_with("video.m3u8")));
    }
}
