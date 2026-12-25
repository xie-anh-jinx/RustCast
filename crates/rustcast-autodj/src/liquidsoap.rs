//! Liquidsoap 2.x script generator, M3U playlist exporter, and process manager for RustCast.

use crate::AudioEngine;
use async_trait::async_trait;
use rustcast_core::{
    EngineStatus, Playlist, PlaylistType, RelayProtocol, RemoteRelay, RustCastError,
    StationConfig, StationMount, Track,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tracing::{info, warn};

/// Runtime settings for connecting Liquidsoap to RustCast.
#[derive(Debug, Clone)]
pub struct LiquidsoapConfig {
    /// Path to the `liquidsoap` binary (defaults to `"liquidsoap"` in `$PATH`).
    pub binary_path: String,
    /// Host where RustCast's built-in HTTP/ICY ingest & API server listens.
    pub rustcast_host: String,
    /// Port where RustCast listens.
    pub rustcast_port: u16,
    /// Directory where generated `.liq` scripts, `.m3u` playlists, and HLS segments are stored.
    pub data_dir: PathBuf,
    /// When enabled, Liquidsoap also writes an HLS stream (`live.m3u8` + `.ts` segments).
    pub enable_hls: bool,
}

impl Default for LiquidsoapConfig {
    fn default() -> Self {
        Self {
            binary_path: "liquidsoap".to_string(),
            rustcast_host: "127.0.0.1".to_string(),
            rustcast_port: 8000,
            data_dir: PathBuf::from("data/stations"),
            enable_hls: true,
        }
    }
}

/// Renders an extended M3U playlist file from a slice of tracks.
pub fn render_m3u_playlist(playlist_name: &str, tracks: &[Track]) -> String {
    let mut out = format!("#EXTM3U\n#PLAYLIST:{playlist_name}\n");
    for track in tracks {
        out.push_str(&format!(
            "#EXTINF:{},{} - {}\n{}\n",
            track.duration_secs, track.artist, track.title, track.file_path
        ));
    }
    out
}

/// Writes an `.m3u` playlist file under `data_dir/<shortcode>/playlists/<safe_name>.m3u`.
pub async fn write_m3u_playlist(
    cfg: &LiquidsoapConfig,
    shortcode: &str,
    playlist_name: &str,
    tracks: &[Track],
) -> Result<PathBuf, RustCastError> {
    let safe_name: String = playlist_name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let filename = if safe_name.is_empty() {
        "default.m3u".to_string()
    } else {
        format!("{safe_name}.m3u")
    };
    let dir = cfg.data_dir.join(shortcode).join("playlists");
    tokio::fs::create_dir_all(&dir).await?;
    let path = dir.join(filename);
    let content = render_m3u_playlist(playlist_name, tracks);
    tokio::fs::write(&path, content).await?;
    Ok(path)
}

/// Generates a Liquidsoap 2.x script that:
/// 1. Watches the station's media directory (or exported `.m3u` playlist) as AutoDJ
/// 2. Accepts Live DJ connections on `input.harbor` authenticated via RustCast PostgreSQL DJ API
/// 3. Notifies RustCast on Live DJ connect/disconnect and track metadata changes
/// 4. Applies crossfade transitions
/// 5. Pushes the encoded audio stream to RustCast's built-in Icecast-compatible mount
pub fn render_liquidsoap_script(station: &StationConfig, cfg: &LiquidsoapConfig) -> String {
    render_advanced_liquidsoap_script(station, &[], &[], &[], cfg)
}

fn playlist_safe_slug(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

fn format_liq_time_predicate(pl: &Playlist) -> Option<String> {
    let start = pl.schedule_start_time.as_deref()?.trim();
    let end = pl.schedule_end_time.as_deref()?.trim();
    if start.is_empty() || end.is_empty() {
        return None;
    }
    let start_liq = start.replace(':', "h");
    let end_liq = end.replace(':', "h");
    let time_range = format!("{start_liq}-{end_liq}");

    if pl.schedule_days.is_empty() {
        Some(time_range)
    } else {
        let days = pl
            .schedule_days
            .iter()
            .map(|d| format!("{d}w"))
            .collect::<Vec<_>>()
            .join(" or ");
        Some(format!("({days}) and {time_range}"))
    }
}

/// Generates a full AzuraCast-parity Liquidsoap 2.x script supporting:
/// - Weighted default playlists (`random(weights=[...], [...])`)
/// - Time/day scheduled playlists (`switch(...)`)
/// - Jingle/sweeper playlists (`once_per_x_songs` via `rotate`, `once_per_hour` via `switch`)
/// - Live DJ Harbor authentication + connect/disconnect callbacks
/// - Listener `request.queue`
/// - Multi-mount outputs (MP3, AAC, OGG, Opus)
/// - Outbound Remote Relays (Icecast & SHOUTcast)
pub fn render_advanced_liquidsoap_script(
    station: &StationConfig,
    playlists: &[Playlist],
    extra_mounts: &[StationMount],
    relays: &[RemoteRelay],
    cfg: &LiquidsoapConfig,
) -> String {
    let encoder = station.format.liquidsoap_encoder(station.bitrate_kbps);
    let mount = if station.mount_path.starts_with('/') {
        station.mount_path.clone()
    } else {
        format!("/{}", station.mount_path)
    };
    let base_url = format!("http://{}:{}", cfg.rustcast_host, cfg.rustcast_port);
    let metadata_url = format!("{base_url}/api/internal/metadata");
    let dj_auth_url = format!("{base_url}/api/internal/dj-auth");
    let live_event_url = format!("{base_url}/api/internal/live");

    // 1. Build AutoDJ playlist definitions & routing
    let enabled_playlists: Vec<&Playlist> = playlists.iter().filter(|p| p.is_enabled).collect();
    let mut playlist_section = String::new();
    if enabled_playlists.is_empty() {
        playlist_section.push_str(&format!(
            r#"# 1. AutoDJ playlist (watches media directory; supports exported .m3u playlists)
autodj = playlist(
  id="autodj_{sc}",
  mode="randomize",
  reload_mode="watch",
  "{media_dir}"
)
autodj = mksafe(autodj)
"#,
            sc = escape_liq(&station.shortcode),
            media_dir = escape_liq(&station.media_dir),
        ));
    } else {
        playlist_section.push_str("# 1. Multi-Playlist AutoDJ Scheduler\n");
        let mut default_vars: Vec<(String, i32)> = Vec::new();
        let mut scheduled_rules: Vec<(String, String)> = Vec::new();
        let mut per_song_jingles: Vec<(String, i32)> = Vec::new();
        let mut hourly_rules: Vec<(String, String)> = Vec::new();

        for pl in &enabled_playlists {
            let slug = playlist_safe_slug(&pl.name);
            let var = format!("pl_{}_{}", pl.id, slug);
            let m3u_path = cfg
                .data_dir
                .join(&station.shortcode)
                .join("playlists")
                .join(format!("{slug}.m3u"));

            playlist_section.push_str(&format!(
                r#"{var} = playlist(
  id="{var}",
  mode="randomize",
  reload_mode="watch",
  "{path}"
)
"#,
                var = var,
                path = escape_liq(&m3u_path.to_string_lossy()),
            ));

            match pl.playlist_type {
                PlaylistType::Default => default_vars.push((var, pl.weight.max(1))),
                PlaylistType::Scheduled => {
                    if let Some(pred) = format_liq_time_predicate(pl) {
                        scheduled_rules.push((pred, var));
                    } else {
                        default_vars.push((var, pl.weight.max(1)));
                    }
                }
                PlaylistType::OncePerXSongs => {
                    per_song_jingles.push((var, pl.play_per_songs.max(1)));
                }
                PlaylistType::OncePerHour => {
                    let min = pl.play_per_hour_minute.clamp(0, 59);
                    hourly_rules.push((format!("{min:02}m00s"), var));
                }
                PlaylistType::OncePerXMinutes => {
                    per_song_jingles.push((var, pl.play_per_minutes.max(1)));
                }
            }
        }

        if default_vars.is_empty() {
            playlist_section.push_str(&format!(
                "autodj = playlist(id=\"autodj_{sc}\", mode=\"randomize\", reload_mode=\"watch\", \"{media_dir}\")\n",
                sc = escape_liq(&station.shortcode),
                media_dir = escape_liq(&station.media_dir),
            ));
        } else if default_vars.len() == 1 {
            playlist_section.push_str(&format!("autodj = {}\n", default_vars[0].0));
        } else {
            let weights = default_vars
                .iter()
                .map(|(_, w)| w.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let srcs = default_vars
                .iter()
                .map(|(v, _)| v.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            playlist_section.push_str(&format!(
                "autodj = random(weights=[{weights}], [{srcs}])\n"
            ));
        }

        if !scheduled_rules.is_empty() {
            let branches = scheduled_rules
                .iter()
                .map(|(pred, var)| format!("  ({{ {pred} }}, {var})"))
                .collect::<Vec<_>>()
                .join(",\n");
            playlist_section.push_str(&format!(
                "autodj = switch(track_sensitive=true, [\n{branches},\n  ({{ true }}, autodj)\n])\n"
            ));
        }

        for (jingle_var, every_n) in per_song_jingles {
            playlist_section.push_str(&format!(
                "autodj = rotate(weights=[1, {every_n}], [{jingle_var}, autodj])\n"
            ));
        }

        if !hourly_rules.is_empty() {
            let branches = hourly_rules
                .iter()
                .map(|(pred, var)| format!("  ({{ {pred} }}, {var})"))
                .collect::<Vec<_>>()
                .join(",\n");
            playlist_section.push_str(&format!(
                "autodj = switch(track_sensitive=true, [\n{branches},\n  ({{ true }}, autodj)\n])\n"
            ));
        }

        playlist_section.push_str("autodj = mksafe(autodj)\n");
    }

    let crossfade_block = if station.crossfade_secs > 0.0 {
        format!(
            "radio = crossfade(duration={:.1}, fade_out={:.1}, fade_in={:.1}, radio)",
            station.crossfade_secs,
            station.crossfade_secs / 2.0,
            station.crossfade_secs / 2.0
        )
    } else {
        "# Crossfade disabled".to_string()
    };

    // Audio DSP: ReplayGain + master_me broadcast limiter
    let mut dsp_block = String::new();
    if station.enable_replaygain {
        dsp_block.push_str(
            "enable_replaygain_metadata()\nradio = amplify(1., override=\"replaygain_track_gain\", radio)\n",
        );
    }
    if station.enable_master_me {
        dsp_block.push_str("radio = ladspa.master_me(radio)\n");
    }

    let custom_top = if station.custom_liquidsoap_top.trim().is_empty() {
        String::new()
    } else {
        format!(
            "# Custom Liquidsoap (Top)\n{}\n",
            station.custom_liquidsoap_top.trim()
        )
    };
    let custom_bottom = if station.custom_liquidsoap_bottom.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n# Custom Liquidsoap (Bottom)\n{}\n",
            station.custom_liquidsoap_bottom.trim()
        )
    };

    // Extra multi-mount outputs (MP3 / AAC / OGG / Opus)
    let mut extra_outputs = String::new();
    for m in extra_mounts {
        if m.mount_path == mount {
            continue;
        }
        let m_enc = m.format.liquidsoap_encoder(m.bitrate_kbps);
        extra_outputs.push_str(&format!(
            r#"
output.icecast(
  {m_enc},
  id="output_{sc}_mount_{mid}",
  host="{host}",
  port={port},
  password="{source_password}",
  mount="{m_path}",
  name="{m_name}",
  description="{description}",
  radio
)
"#,
            m_enc = m_enc,
            sc = escape_liq(&station.shortcode),
            mid = m.id,
            host = cfg.rustcast_host,
            port = cfg.rustcast_port,
            source_password = escape_liq(&station.source_password),
            m_path = escape_liq(&m.mount_path),
            m_name = escape_liq(&m.name),
            description = escape_liq(&station.description),
        ));
    }

    // Remote relay outputs (Icecast / SHOUTcast)
    for r in relays.iter().filter(|r| r.is_enabled) {
        let r_enc = r.format.liquidsoap_encoder(r.bitrate_kbps);
        match r.protocol {
            RelayProtocol::Icecast => {
                extra_outputs.push_str(&format!(
                    r#"
# Remote Icecast Relay: {r_name}
output.icecast(
  {r_enc},
  id="relay_{sc}_{rid}",
  host="{r_host}",
  port={r_port},
  password="{r_pass}",
  mount="{r_mount}",
  name="{name}",
  radio
)
"#,
                    r_name = escape_liq(&r.name),
                    r_enc = r_enc,
                    sc = escape_liq(&station.shortcode),
                    rid = r.id,
                    r_host = escape_liq(&r.host),
                    r_port = r.port,
                    r_pass = escape_liq(&r.password),
                    r_mount = escape_liq(&r.mount),
                    name = escape_liq(&station.name),
                ));
            }
            RelayProtocol::Shoutcast => {
                extra_outputs.push_str(&format!(
                    r#"
# Remote SHOUTcast Relay: {r_name}
output.shoutcast(
  {r_enc},
  id="relay_{sc}_{rid}",
  host="{r_host}",
  port={r_port},
  password="{r_pass}",
  name="{name}",
  radio
)
"#,
                    r_name = escape_liq(&r.name),
                    r_enc = r_enc,
                    sc = escape_liq(&station.shortcode),
                    rid = r.id,
                    r_host = escape_liq(&r.host),
                    r_port = r.port,
                    r_pass = escape_liq(&r.password),
                    name = escape_liq(&station.name),
                ));
            }
        }
    }

    // Live DJ Auto-Recording (Archive)
    if station.enable_live_recording {
        let rec_dir = cfg.data_dir.join(&station.shortcode).join("recordings");
        extra_outputs.push_str(&format!(
            r#"
# Live DJ Broadcast Auto-Recording
output.file(
  %mp3(bitrate={br}),
  id="record_{sc}",
  fallible=true,
  "{rec_dir}/%Y-%m-%d_%H-%M-%S.mp3",
  live
)
"#,
            br = station.bitrate_kbps,
            sc = escape_liq(&station.shortcode),
            rec_dir = escape_liq(&rec_dir.to_string_lossy()),
        ));
    }

    // Optional HLS adaptive output (served by RustCast at /hls/:shortcode/live.m3u8)
    if cfg.enable_hls {
        let hls_dir = cfg.data_dir.join(&station.shortcode).join("hls");
        extra_outputs.push_str(&format!(
            r#"
# HLS Output (served at /hls/{sc}/live.m3u8)
output.file.hls(
  id="hls_{sc}",
  playlist="live.m3u8",
  segment_duration=4.0,
  segments=6,
  segments_overhead=4,
  persist_at="{hls_dir}/state.config",
  "{hls_dir}",
  [("aac_128", %ffmpeg(format="mpegts", %audio(codec="aac", b="128k")))],
  radio
)
"#,
            sc = escape_liq(&station.shortcode),
            hls_dir = escape_liq(&hls_dir.to_string_lossy()),
        ));
    }

    format!(
        r#"# Auto-generated by RustCast for station "{name}" ({shortcode})
settings.server.telnet := true
settings.server.telnet.bind_addr := "127.0.0.1"
settings.server.telnet.port := {telnet_port}
settings.log.stdout := true

{custom_top}{playlist_section}
# 2. Live DJ authentication against RustCast PostgreSQL DJ accounts
def authenticate_dj(login) =
  payload = json.stringify({{
    station = "{shortcode}",
    username = login.user,
    password = login.password
  }})
  res = http.post(
    "{dj_auth_url}",
    headers=[("Content-Type", "application/json")],
    data=payload
  )
  res.status_code == 200
end

def on_live_connect(_) =
  ignore(http.post(
    "{live_event_url}",
    headers=[("Content-Type", "application/json")],
    data=json.stringify({{ station = "{shortcode}", is_live = true }})
  ))
end

def on_live_disconnect() =
  ignore(http.post(
    "{live_event_url}",
    headers=[("Content-Type", "application/json")],
    data=json.stringify({{ station = "{shortcode}", is_live = false }})
  ))
end

# 3. Live DJ input via Icecast/Harbor protocol (BUTT, Mixxx, OBS, etc.)
live = input.harbor(
  id="live_{shortcode}",
  "{mount}",
  port={harbor_port},
  auth=authenticate_dj,
  on_connect=on_live_connect,
  on_disconnect=on_live_disconnect
)

# 4. Listener song request queue (pushed via telnet requests_{shortcode}.push <path>)
requests = request.queue(id="requests_{shortcode}")

# 5. Seamless fallback: Live DJ > Listener Requests > AutoDJ
radio = fallback(
  id="fallback_{shortcode}",
  track_sensitive=false,
  [live, requests, autodj, blank()]
)

{crossfade_block}
{dsp_block}
# 6. Push real-time metadata updates back to RustCast control plane
def notify_rustcast(m) =
  artist = m["artist"] ?? ""
  title = m["title"] ?? ""
  payload = json.stringify({{
    station = "{shortcode}",
    artist = artist,
    title = title
  }})
  ignore(http.post(
    "{metadata_url}",
    headers=[("Content-Type", "application/json")],
    data=payload
  ))
end

radio.on_metadata(notify_rustcast)

# 7. Primary stream output into RustCast's built-in HTTP/ICY ingest
output.icecast(
  {encoder},
  id="output_{shortcode}",
  host="{host}",
  port={port},
  password="{source_password}",
  mount="{mount}",
  name="{name}",
  description="{description}",
  radio
)
{extra_outputs}{custom_bottom}"#,
        name = escape_liq(&station.name),
        shortcode = escape_liq(&station.shortcode),
        telnet_port = station.telnet_port,
        custom_top = custom_top,
        playlist_section = playlist_section,
        dj_auth_url = dj_auth_url,
        live_event_url = live_event_url,
        mount = escape_liq(&mount),
        harbor_port = station.harbor_port,
        crossfade_block = crossfade_block,
        dsp_block = dsp_block,
        metadata_url = metadata_url,
        encoder = encoder,
        host = cfg.rustcast_host,
        port = cfg.rustcast_port,
        source_password = escape_liq(&station.source_password),
        description = escape_liq(&station.description),
        extra_outputs = extra_outputs,
        custom_bottom = custom_bottom,
    )
}

fn escape_liq(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Manages a Liquidsoap child process for a single station.
pub struct LiquidsoapEngine {
    station: StationConfig,
    config: LiquidsoapConfig,
    child: Mutex<Option<Child>>,
}

impl LiquidsoapEngine {
    pub fn new(station: StationConfig, config: LiquidsoapConfig) -> Self {
        Self {
            station,
            config,
            child: Mutex::new(None),
        }
    }

    pub fn script_path(&self) -> PathBuf {
        self.config
            .data_dir
            .join(&self.station.shortcode)
            .join("radio.liq")
    }

    /// Writes the generated (or custom pre-rendered) `radio.liq` script to disk.
    pub async fn write_script(&self, custom_script: Option<&str>) -> Result<PathBuf, RustCastError> {
        let path = self.script_path();
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
            if self.config.enable_hls {
                tokio::fs::create_dir_all(parent.join("hls")).await?;
            }
            if self.station.enable_live_recording {
                tokio::fs::create_dir_all(parent.join("recordings")).await?;
            }
        }
        tokio::fs::create_dir_all(Path::new(&self.station.media_dir)).await?;
        let script = match custom_script {
            Some(s) => s.to_string(),
            None => self.render_config(),
        };
        tokio::fs::write(&path, script).await?;
        Ok(path)
    }

    async fn send_telnet_command(&self, cmd: &str) -> Result<String, RustCastError> {
        let addr = format!("127.0.0.1:{}", self.station.telnet_port);
        let mut stream = TcpStream::connect(&addr).await.map_err(|e| {
            RustCastError::Engine(format!(
                "failed to connect to Liquidsoap telnet {addr}: {e}"
            ))
        })?;

        stream
            .write_all(format!("{cmd}\nquit\n").as_bytes())
            .await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        Ok(response)
    }
}

#[async_trait]
impl AudioEngine for LiquidsoapEngine {
    fn name(&self) -> &'static str {
        "liquidsoap"
    }

    async fn status(&self) -> EngineStatus {
        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut() {
            match child.try_wait() {
                Ok(None) => {
                    if let Some(pid) = child.id() {
                        return EngineStatus::Running { pid };
                    }
                }
                Ok(Some(_)) | Err(_) => {
                    *guard = None;
                }
            }
        }
        EngineStatus::Stopped
    }

    async fn start(&self) -> Result<EngineStatus, RustCastError> {
        self.start_with_script(None).await
    }

    async fn start_with_script(
        &self,
        custom_script: Option<String>,
    ) -> Result<EngineStatus, RustCastError> {
        let mut guard = self.child.lock().await;
        if let Some(child) = guard.as_mut() {
            if let Ok(None) = child.try_wait() {
                if let Some(pid) = child.id() {
                    return Ok(EngineStatus::Running { pid });
                }
            }
        }

        let script_path = self.write_script(custom_script.as_deref()).await?;
        info!(
            station = %self.station.shortcode,
            script = %script_path.display(),
            binary = %self.config.binary_path,
            "starting Liquidsoap engine"
        );

        let child = Command::new(&self.config.binary_path)
            .arg(&script_path)
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                warn!(error = %e, "failed to spawn Liquidsoap binary");
                RustCastError::Engine(format!(
                    "failed to launch '{}': {e} (is Liquidsoap installed?)",
                    self.config.binary_path
                ))
            })?;

        let pid = child.id().unwrap_or(0);
        *guard = Some(child);
        Ok(EngineStatus::Running { pid })
    }

    async fn stop(&self) -> Result<(), RustCastError> {
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            info!(station = %self.station.shortcode, "stopping Liquidsoap engine");
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        Ok(())
    }

    async fn skip(&self) -> Result<(), RustCastError> {
        let cmd = format!("output_{}.skip", self.station.shortcode);
        let _ = self.send_telnet_command(&cmd).await?;
        Ok(())
    }

    async fn enqueue_request(&self, file_path: &str) -> Result<(), RustCastError> {
        let cmd = format!("requests_{}.push {}", self.station.shortcode, file_path);
        let _ = self.send_telnet_command(&cmd).await?;
        Ok(())
    }

    fn render_config(&self) -> String {
        render_liquidsoap_script(&self.station, &self.config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_liquidsoap_script_with_dj_auth_and_live_callbacks() {
        let station = StationConfig::default_station();
        let cfg = LiquidsoapConfig::default();
        let script = render_liquidsoap_script(&station, &cfg);

        assert!(script.contains("settings.server.telnet.port := 1234"));
        assert!(script.contains("auth=authenticate_dj"));
        assert!(script.contains("http://127.0.0.1:8000/api/internal/dj-auth"));
        assert!(script.contains("http://127.0.0.1:8000/api/internal/live"));
        assert!(script.contains("request.queue(id=\"requests_rustcast\")"));
        assert!(script.contains("output.icecast("));
        assert!(script.contains("%mp3(bitrate=128)"));
        assert!(script.contains("mount=\"/radio.mp3\""));
    }

    #[test]
    fn renders_m3u_playlist() {
        let tracks = vec![Track {
            id: 1,
            station_id: 1,
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: None,
            file_path: "media/rustcast/m83.mp3".into(),
            duration_secs: 243,
            is_independent: false,
            artist_tipping_enabled: false,
            artist_wallet_address: None,
            artist_payout_info: None,
        }];
        let m3u = render_m3u_playlist("Night Rotation", &tracks);
        assert!(m3u.starts_with("#EXTM3U"));
        assert!(m3u.contains("#EXTINF:243,M83 - Midnight City"));
        assert!(m3u.contains("media/rustcast/m83.mp3"));
    }

    #[test]
    fn renders_advanced_playlists_multi_mounts_and_relays() {
        use chrono::Utc;
        use rustcast_core::AudioFormat;

        let station = StationConfig::default_station();
        let cfg = LiquidsoapConfig::default();
        let playlists = vec![
            Playlist {
                id: 1,
                station_id: 1,
                name: "General".into(),
                is_enabled: true,
                weight: 5,
                playlist_type: PlaylistType::Default,
                play_per_songs: 0,
                play_per_minutes: 0,
                play_per_hour_minute: 0,
                schedule_start_time: None,
                schedule_end_time: None,
                schedule_days: vec![],
                is_jingle: false,
                schedule_cron: None,
                created_at: Utc::now(),
            },
            Playlist {
                id: 2,
                station_id: 1,
                name: "Hits".into(),
                is_enabled: true,
                weight: 3,
                playlist_type: PlaylistType::Default,
                play_per_songs: 0,
                play_per_minutes: 0,
                play_per_hour_minute: 0,
                schedule_start_time: None,
                schedule_end_time: None,
                schedule_days: vec![],
                is_jingle: false,
                schedule_cron: None,
                created_at: Utc::now(),
            },
            Playlist {
                id: 3,
                station_id: 1,
                name: "Morning Show".into(),
                is_enabled: true,
                weight: 3,
                playlist_type: PlaylistType::Scheduled,
                play_per_songs: 0,
                play_per_minutes: 0,
                play_per_hour_minute: 0,
                schedule_start_time: Some("08:00".into()),
                schedule_end_time: Some("11:00".into()),
                schedule_days: vec![1, 2, 3, 4, 5],
                is_jingle: false,
                schedule_cron: None,
                created_at: Utc::now(),
            },
            Playlist {
                id: 4,
                station_id: 1,
                name: "Station ID".into(),
                is_enabled: true,
                weight: 1,
                playlist_type: PlaylistType::OncePerXSongs,
                play_per_songs: 5,
                play_per_minutes: 0,
                play_per_hour_minute: 0,
                schedule_start_time: None,
                schedule_end_time: None,
                schedule_days: vec![],
                is_jingle: true,
                schedule_cron: None,
                created_at: Utc::now(),
            },
        ];
        let mounts = vec![StationMount {
            id: 10,
            station_id: 1,
            name: "Mobile AAC".into(),
            mount_path: "/radio-64.aac".into(),
            format: AudioFormat::Aac,
            bitrate_kbps: 64,
            is_default: false,
            is_public: true,
            created_at: Utc::now(),
        }];
        let relays = vec![RemoteRelay {
            id: 20,
            station_id: 1,
            name: "Backup SHOUTcast".into(),
            protocol: RelayProtocol::Shoutcast,
            host: "relay.example.com".into(),
            port: 8000,
            mount: "/stream".into(),
            password: "relay-secret".into(),
            format: AudioFormat::Mp3,
            bitrate_kbps: 128,
            is_enabled: true,
            created_at: Utc::now(),
        }];

        let script =
            render_advanced_liquidsoap_script(&station, &playlists, &mounts, &relays, &cfg);
        assert!(script.contains("random(weights=[5, 3]"));
        assert!(script.contains("(1w or 2w or 3w or 4w or 5w) and 08h00-11h00"));
        assert!(script.contains("rotate(weights=[1, 5], [pl_4_station_id, autodj])"));
        assert!(script.contains("mount=\"/radio-64.aac\""));
        assert!(script.contains("output.shoutcast("));
        assert!(script.contains("host=\"relay.example.com\""));
        assert!(script.contains("output.file.hls("));
        assert!(script.contains("playlist=\"live.m3u8\""));
    }

    #[test]
    fn renders_dsp_replaygain_master_me_recording_and_custom_snippets() {
        let mut station = StationConfig::default_station();
        station.enable_replaygain = true;
        station.enable_master_me = true;
        station.enable_live_recording = true;
        station.custom_liquidsoap_top = "# custom top hook".into();
        station.custom_liquidsoap_bottom = "# custom bottom hook".into();

        let script = render_liquidsoap_script(&station, &LiquidsoapConfig::default());
        assert!(script.contains("enable_replaygain_metadata()"));
        assert!(script.contains("ladspa.master_me(radio)"));
        assert!(script.contains("output.file("));
        assert!(script.contains("# custom top hook"));
        assert!(script.contains("# custom bottom hook"));
    }
}
