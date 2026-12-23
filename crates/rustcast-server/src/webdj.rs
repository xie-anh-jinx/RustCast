//! Phase 11: Web DJ — Browser-based Live Broadcasting Studio via WebSocket + Web Audio API.

use crate::auth;
use crate::state::AppState;
use crate::webhooks;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use bytes::Bytes;
use chrono::Utc;
use rustcast_core::StationConfig;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};

/// JSON control messages sent from browser Web DJ or `app-web3radio/LiveBroadcast.jsx`.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WebDjClientMsg {
    Auth {
        username: String,
        password: String,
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
    AuthOk { station: String, dj: String },
    Connected { mount: String },
    Disconnected,
    AuthError { error: String },
    MetadataOk { stream_title: String },
    Pong,
}

/// Serves the browser-based Web DJ Studio console (`/public/:shortcode/dj`).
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

/// Drop-in WebSocket relay alias (`/ws/relay`) for `app-web3radio/LiveBroadcast.jsx` (uses default station).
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

async fn handle_webdj_socket(state: AppState, shortcode: String, mut socket: WebSocket) {
    let Some(mount) = state.hub.by_shortcode(&shortcode) else {
        return;
    };

    // 1. Wait for initial auth (RustCast Web DJ) OR init (app-web3radio LiveBroadcast.jsx) frame
    let (dj_name, initial_title) = match socket.recv().await {
        Some(Ok(Message::Text(text))) => match serde_json::from_str::<WebDjClientMsg>(&text) {
            Ok(WebDjClientMsg::Auth { username, password }) => {
                if authenticate_webdj(&state, &mount.station, &username, &password).await {
                    let dj = if username.trim().is_empty() {
                        "Web DJ".to_string()
                    } else {
                        username.trim().to_string()
                    };
                    let ok_msg = serde_json::to_string(&WebDjServerMsg::AuthOk {
                        station: mount.station.name.clone(),
                        dj: dj.clone(),
                    })
                    .unwrap_or_default();
                    let _ = socket.send(Message::Text(ok_msg)).await;
                    (dj, "Live Web DJ Set".to_string())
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
                mime_type: _,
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
                let conn_msg = serde_json::to_string(&WebDjServerMsg::Connected {
                    mount: mount.station.mount_path.clone(),
                })
                .unwrap_or_default();
                let _ = socket.send(Message::Text(conn_msg)).await;
                (dj, track_title)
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

    info!(station = %shortcode, dj = %dj_name, "Web DJ connected and live");
    mount.set_online(true);
    let np_start = mount.update_metadata(
        Some(dj_name.clone()),
        Some(initial_title),
        None,
        Some(true),
    );
    dispatch_event_webhooks(&state, mount.station.id, "live_connect", &np_start).await;

    // Optional auto-recording of the Web DJ live broadcast
    let started_at = Utc::now();
    let mut rec_file: Option<(tokio::fs::File, String, u64)> = if mount.station.enable_live_recording
    {
        let rec_dir = state.liq_cfg.data_dir.join(&shortcode).join("recordings");
        if tokio::fs::create_dir_all(&rec_dir).await.is_ok() {
            let fname = format!("webdj_{}.webm", started_at.format("%Y-%m-%d_%H-%M-%S"));
            let path = rec_dir.join(&fname);
            match tokio::fs::File::create(&path).await {
                Ok(file) => Some((file, path.to_string_lossy().to_string(), 0)),
                Err(e) => {
                    warn!(error = %e, "failed to create Web DJ recording file");
                    None
                }
            }
        } else {
            None
        }
    } else {
        None
    };

    // 2. Stream loop: binary audio chunks -> MountState fan-out; text -> metadata/ping
    while let Some(Ok(msg)) = socket.recv().await {
        match msg {
            Message::Binary(data) => {
                if !data.is_empty() {
                    if let Some((file, _, total_bytes)) = rec_file.as_mut() {
                        if file.write_all(&data).await.is_ok() {
                            *total_bytes += data.len() as u64;
                        }
                    }
                    mount.publish_audio(Bytes::from(data));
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

    // 3. Cleanup on disconnect
    let np_end = mount.update_metadata(None, None, None, Some(false));
    mount.set_online(false);
    dispatch_event_webhooks(&state, mount.station.id, "live_disconnect", &np_end).await;

    if let Some((mut file, path, size)) = rec_file {
        let _ = file.flush().await;
        let duration_secs = (Utc::now() - started_at).num_seconds().max(0) as u64;
        if let Some(db) = &state.db {
            let title = format!("Web DJ Live ({dj_name})");
            let _ = db
                .create_live_recording(mount.station.id, &dj_name, &title, &path, size, duration_secs)
                .await;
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

/// Renders the browser-based Web DJ Studio console (`/public/:shortcode/dj`).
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
  <title>{name} — RustCast Web DJ Studio</title>
  <style>
    :root {{
      --bg: #0b1120; --card: #111827; --border: #1f2937;
      --text: #f8fafc; --muted: #94a3b8; --accent: #f97316; --green: #22c55e; --red: #ef4444;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: var(--bg); color: var(--text); padding: 1.5rem 1rem 3rem;
    }}
    .wrap {{ max-width: 980px; margin: 0 auto; }}
    .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 14px; padding: 1.2rem; margin-bottom: 1rem; }}
    .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 1rem; }}
    .row {{ display: flex; gap: 0.6rem; flex-wrap: wrap; align-items: center; }}
    .between {{ justify-content: space-between; }}
    h1 {{ margin: 0; font-size: 1.45rem; color: var(--accent); }}
    h2 {{ margin: 0 0 0.7rem; font-size: 1.02rem; }}
    .badge {{ padding: 0.25rem 0.7rem; border-radius: 999px; font-size: 0.78rem; font-weight: 700; background: #1f2937; }}
    .badge.live {{ background: rgba(239, 68, 68, 0.22); color: #fca5a5; }}
    input[type="text"], input[type="password"] {{
      background: #0b1120; color: var(--text); border: 1px solid #374151;
      padding: 0.45rem 0.7rem; border-radius: 8px;
    }}
    button {{
      background: #1f2937; color: var(--text); border: 1px solid #374151;
      padding: 0.48rem 0.9rem; border-radius: 8px; cursor: pointer; font-weight: 600;
    }}
    button.primary {{ background: var(--accent); border-color: var(--accent); color: #0b1120; }}
    button.danger {{ background: var(--red); border-color: var(--red); color: #fff; }}
    .meter-wrap {{ width: 100%; height: 12px; background: #020617; border-radius: 999px; overflow: hidden; margin-top: 0.5rem; }}
    .meter-bar {{ height: 100%; width: 0%; background: linear-gradient(90deg, var(--green), var(--accent), var(--red)); transition: width 60ms linear; }}
    .muted {{ color: var(--muted); font-size: 0.85rem; }}
    label {{ font-size: 0.84rem; color: var(--muted); display: block; margin-top: 0.5rem; }}
    input[type="range"] {{ width: 100%; }}
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <div class="row between">
        <div>
          <h1>RustCast Web DJ Studio — {name}</h1>
          <div class="muted">Broadcast live directly from your browser via Web Audio API + WebSocket</div>
        </div>
        <span id="air-badge" class="badge">OFF AIR</span>
      </div>

      <div class="row" style="margin-top:0.9rem">
        <input type="text" id="dj-user" placeholder="DJ Username" value="dj" />
        <input type="password" id="dj-pass" placeholder="DJ / Harbor Password" />
        <button class="primary" id="btn-live" onclick="toggleBroadcast()">Start Live Broadcast</button>
        <span id="status-msg" class="muted">Ready</span>
      </div>

      <div class="meter-wrap"><div id="vu-bar" class="meter-bar"></div></div>
    </div>

    <div class="card">
      <h2>Live Metadata</h2>
      <div class="row">
        <input type="text" id="meta-artist" placeholder="Artist" />
        <input type="text" id="meta-title" placeholder="Track Title" style="flex:1;min-width:180px" />
        <button onclick="sendMetadata()">Update Now Playing</button>
      </div>
    </div>

    <div class="grid">
      <div class="card">
        <h2>Microphone</h2>
        <button onclick="toggleMic()" id="btn-mic">Enable Microphone</button>
        <label>Mic Gain</label>
        <input type="range" id="mic-gain" min="0" max="2" step="0.05" value="1" oninput="updateGains()" />
      </div>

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
      <h2>Crossfader (Deck A &harr; Deck B)</h2>
      <input type="range" id="crossfader" min="0" max="1" step="0.01" value="0.5" oninput="updateGains()" />
    </div>
  </div>

  <script>
    const shortcode = "{shortcode}";
    let audioCtx = null, destNode = null, analyser = null;
    let micGain = null, deckAGain = null, deckBGain = null, micStream = null;
    let ws = null, recorder = null, isLive = false;

    function ensureAudioGraph() {{
      if (audioCtx) return;
      audioCtx = new (window.AudioContext || window.webkitAudioContext)();
      destNode = audioCtx.createMediaStreamDestination();
      analyser = audioCtx.createAnalyser();
      analyser.fftSize = 256;

      micGain = audioCtx.createGain();
      deckAGain = audioCtx.createGain();
      deckBGain = audioCtx.createGain();

      const elA = document.getElementById('deck-a-audio');
      const elB = document.getElementById('deck-b-audio');
      const srcA = audioCtx.createMediaElementSource(elA);
      const srcB = audioCtx.createMediaElementSource(elB);
      srcA.connect(deckAGain);
      srcB.connect(deckBGain);

      micGain.connect(destNode);
      deckAGain.connect(destNode);
      deckBGain.connect(destNode);

      // Monitor & VU meter
      deckAGain.connect(audioCtx.destination);
      deckBGain.connect(audioCtx.destination);
      micGain.connect(analyser);
      deckAGain.connect(analyser);
      deckBGain.connect(analyser);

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
      micGain.gain.value = parseFloat(document.getElementById('mic-gain').value);
    }}

    function loadDeck(which, input) {{
      ensureAudioGraph();
      const file = input.files[0];
      if (!file) return;
      const el = document.getElementById(`deck-${{which}}-audio`);
      el.src = URL.createObjectURL(file);
      document.getElementById('meta-title').value = file.name.replace(/\.[^/.]+$/, '');
    }}

    async function toggleMic() {{
      ensureAudioGraph();
      if (micStream) {{
        micStream.getTracks().forEach((t) => t.stop());
        micStream = null;
        document.getElementById('btn-mic').textContent = 'Enable Microphone';
        return;
      }}
      micStream = await navigator.mediaDevices.getUserMedia({{ audio: true }});
      const src = audioCtx.createMediaStreamSource(micStream);
      src.connect(micGain);
      document.getElementById('btn-mic').textContent = 'Mute Microphone';
    }}

    function toggleBroadcast() {{
      if (isLive) {{ stopBroadcast(); return; }}
      ensureAudioGraph();
      if (audioCtx.state === 'suspended') audioCtx.resume();

      const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
      ws = new WebSocket(`${{proto}}//${{location.host}}/ws/dj/${{shortcode}}`);
      ws.binaryType = 'arraybuffer';

      ws.onopen = () => {{
        ws.send(JSON.stringify({{
          type: 'auth',
          username: document.getElementById('dj-user').value.trim(),
          password: document.getElementById('dj-pass').value,
        }}));
      }};

      ws.onmessage = (ev) => {{
        const msg = JSON.parse(ev.data);
        if (msg.type === 'auth_ok') {{
          isLive = true;
          document.getElementById('air-badge').textContent = 'ON AIR';
          document.getElementById('air-badge').className = 'badge live';
          document.getElementById('btn-live').textContent = 'Stop Broadcast';
          document.getElementById('btn-live').className = 'danger';
          document.getElementById('status-msg').textContent = `Live as ${{msg.dj}}`;

          const mime = MediaRecorder.isTypeSupported('audio/webm;codecs=opus')
            ? 'audio/webm;codecs=opus' : 'audio/webm';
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
      document.getElementById('btn-live').textContent = 'Start Live Broadcast';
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
}
