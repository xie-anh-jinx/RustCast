//! Phase 11 & 16: Web DJ — Browser Device/System Audio Capture Studio via WebSocket + Web Audio API
//! with automatic server-side FFmpeg WebM/Opus -> MP3/AAC/OGG real-time transcoding.

use crate::auth;
use crate::state::AppState;
use crate::webhooks;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use bytes::Bytes;
use chrono::Utc;
use rustcast_core::{AudioFormat, StationConfig};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tracing::{info, warn};

/// JSON control messages sent from browser Web DJ or `app-web3radio/LiveBroadcast.jsx`.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebDjClientMsg {
    Auth {
        username: String,
        password: String,
        #[serde(rename = "mimeType")]
        mime_type: Option<String>,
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

/// JSON control messages sent from RustCast back to the browser Web DJ client.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebDjServerMsg {
    AuthOk {
        station: String,
        dj: String,
        transcoding: bool,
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

async fn spawn_ffmpeg_transcoder(
    input_mime: &str,
    mount: std::sync::Arc<rustcast_stream::MountState>,
    rec_path: Option<String>,
) -> Option<TranscoderHandle> {
    let args = build_ffmpeg_transcode_args(
        input_mime,
        mount.station.format,
        mount.station.bitrate_kbps,
    );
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
        "started real-time FFmpeg transcoder for Web DJ device audio capture"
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

    // 1. Wait for initial auth (RustCast Web DJ) OR init (app-web3radio LiveBroadcast.jsx) frame
    let (dj_name, initial_title, input_mime, is_legacy_init) = match socket.recv().await {
        Some(Ok(Message::Text(text))) => match serde_json::from_str::<WebDjClientMsg>(&text) {
            Ok(WebDjClientMsg::Auth {
                username,
                password,
                mime_type,
            }) => {
                if authenticate_webdj(&state, &mount.station, &username, &password).await {
                    let dj = if username.trim().is_empty() {
                        "Web DJ".to_string()
                    } else {
                        username.trim().to_string()
                    };
                    (
                        dj,
                        "Live Device Audio Relay".to_string(),
                        mime_type.unwrap_or_else(|| "audio/webm;codecs=opus".into()),
                        false,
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

    // Try spawning FFmpeg real-time transcoder (WebM/Opus -> station target format e.g. MP3)
    let mut transcoder =
        spawn_ffmpeg_transcoder(&input_mime, std::sync::Arc::clone(&mount), rec_path.clone()).await;
    let transcoding = transcoder.is_some();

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

/// Renders the browser-based Web DJ & Device Audio Capture Studio console (`/public/:shortcode/dj`).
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
  <title>{name} — RustCast Web DJ &amp; Device Audio Capture</title>
  <style>
    :root {{
      --bg1: #18181b; --bg2: #09090b; --border: rgba(63,63,70,0.5);
      --text: #fafafa; --muted: #a1a1aa; --fuchsia: #c026d3; --violet: #7c3aed;
      --green: #10b981; --red: #ef4444;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: linear-gradient(145deg, var(--bg1), var(--bg2));
      color: var(--text); padding: 1.5rem 1rem 3rem; min-height: 100vh;
    }}
    .wrap {{ max-width: 1020px; margin: 0 auto; }}
    .card {{
      background: linear-gradient(145deg, var(--bg1), var(--bg2));
      box-shadow: 6px 6px 12px #000, -5px -5px 10px #27272a;
      border: 1px solid var(--border); border-radius: 16px; padding: 1.25rem; margin-bottom: 1rem;
    }}
    .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(290px, 1fr)); gap: 1rem; }}
    .row {{ display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: center; }}
    .between {{ justify-content: space-between; }}
    h1 {{ margin: 0; font-size: 1.45rem; color: #e879f9; }}
    h2 {{ margin: 0 0 0.7rem; font-size: 1rem; }}
    .badge {{ padding: 0.25rem 0.75rem; border-radius: 999px; font-size: 0.78rem; font-weight: 700; background: #27272a; }}
    .badge.live {{ background: rgba(239, 68, 68, 0.22); color: #fca5a5; border: 1px solid rgba(239,68,68,0.4); }}
    .badge.active {{ background: rgba(16, 185, 129, 0.2); color: #34d399; }}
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
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <div class="row between">
        <div>
          <h1>RustCast Web DJ Studio — {name}</h1>
          <div class="muted">Capture System/Tab Audio, USB Audio Interface, Mic &amp; Decks directly into your radio stream</div>
        </div>
        <span id="air-badge" class="badge">OFF AIR</span>
      </div>

      <div class="row" style="margin-top:0.9rem">
        <input type="text" id="dj-user" placeholder="DJ Username" value="dj" />
        <input type="password" id="dj-pass" placeholder="DJ / Harbor Password" />
        <button class="primary" id="btn-live" onclick="toggleBroadcast()">Start Live Relay</button>
        <span id="status-msg" class="muted">Ready</span>
      </div>

      <div class="meter-wrap"><div id="vu-bar" class="meter-bar"></div></div>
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
      <h2>Live Metadata</h2>
      <div class="row">
        <input type="text" id="meta-artist" placeholder="Artist" />
        <input type="text" id="meta-title" placeholder="Track Title" style="flex:1;min-width:180px" />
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

  <script>
    const shortcode = "{shortcode}";
    let audioCtx = null, destNode = null, analyser = null;
    let sysGain = null, micGain = null, deckAGain = null, deckBGain = null;
    let sysStream = null, sysSource = null;
    let micStream = null, micSource = null;
    let ws = null, recorder = null, isLive = false;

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

      // Local monitor for decks only (avoid mic/system echo loop)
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
      const sel = document.getElementById('mic-device');
      const prev = sel.value;
      sel.innerHTML = '<option value="">Default Audio Input</option>';
      devices.filter((d) => d.kind === 'audioinput').forEach((d, idx) => {{
        const opt = document.createElement('option');
        opt.value = d.deviceId;
        opt.textContent = d.label || `Audio Input #${{idx + 1}}`;
        sel.appendChild(opt);
      }});
      if (prev) sel.value = prev;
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
        // Request display media with audio; check "Share system audio" / "Share tab audio" in browser prompt
        const stream = await navigator.mediaDevices.getDisplayMedia({{
          video: true,
          audio: {{
            echoCancellation: false,
            noiseSuppression: false,
            autoGainControl: false
          }}
        }});
        // Stop video tracks immediately — we only need the captured audio track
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
      document.getElementById('meta-title').value = file.name.replace(/\.[^/.]+$/, '');
    }}

    function toggleBroadcast() {{
      if (isLive) {{ stopBroadcast(); return; }}
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') audioCtx.resume();

      const mime = MediaRecorder.isTypeSupported('audio/webm;codecs=opus')
        ? 'audio/webm;codecs=opus' : 'audio/webm';
      const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
      ws = new WebSocket(`${{proto}}//${{location.host}}/ws/dj/${{shortcode}}`);
      ws.binaryType = 'arraybuffer';

      ws.onopen = () => {{
        ws.send(JSON.stringify({{
          type: 'auth',
          username: document.getElementById('dj-user').value.trim(),
          password: document.getElementById('dj-pass').value,
          mimeType: mime,
        }}));
      }};

      ws.onmessage = (ev) => {{
        const msg = JSON.parse(ev.data);
        if (msg.type === 'auth_ok') {{
          isLive = true;
          document.getElementById('air-badge').textContent = 'ON AIR';
          document.getElementById('air-badge').className = 'badge live';
          document.getElementById('btn-live').textContent = 'Stop Live Relay';
          document.getElementById('btn-live').className = 'danger';
          document.getElementById('status-msg').textContent =
            `Live as ${{msg.dj}} (${{msg.transcoding ? 'FFmpeg MP3 transcode active' : 'raw passthrough'}})`;

          recorder = new MediaRecorder(destNode.stream, {{ mimeType: mime, audioBitsPerSecond: 128000 }});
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
      document.getElementById('btn-live').textContent = 'Start Live Relay';
      document.getElementById('btn-live').className = 'primary';
    }}

    function sendMetadata() {{
      if (!ws || ws.readyState !== WebSocket.OPEN) return;
      ws.send(JSON.stringify({{
        type: 'metadata',
        artist: document.getElementById('meta-artist').value.trim() || null,
        title: document.getElementById('meta-title').value.trim() || null,
      }}));
    }}

    refreshDevices();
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
        let auth: WebDjClientMsg =
            serde_json::from_str(r#"{"type":"auth","username":"dj1","password":"secret"}"#)
                .unwrap();
        assert!(matches!(auth, WebDjClientMsg::Auth { .. }));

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
}
