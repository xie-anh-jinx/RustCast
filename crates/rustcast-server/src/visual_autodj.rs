//! Phase 17B: 24/7 Visual AutoDJ ("Lofi Girl" Mode)
//!
//! Renders a continuous 24/7 video stream from the station's live audio mount:
//! - Looped custom background video/image OR built-in dark neon canvas
//! - Real-time FFmpeg audio waveform visualizer (`showwaves`)
//! - Live auto-reloading "Now Playing" ticker (`nowplaying.txt` synced from `MountState`)
//! - Simultaneous output to enabled RTMP targets (YouTube 16:9, TikTok 9:16, Twitch) + Video HLS

use crate::state::VideoLiveStatus;
use chrono::Utc;
use rustcast_core::{RtmpTarget, VideoOrientation};
use rustcast_stream::MountState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use tokio::process::{Child, Command};
use tracing::{info, warn};

/// Configuration options for starting a 24/7 Visual AutoDJ session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualAutoDjConfig {
    /// Optional custom background file path (`.mp4`, `.webm`, `.gif`, `.png`, `.jpg`).
    pub background_path: Option<String>,
    /// Show animated real-time audio waveform visualizer (`showwaves`).
    #[serde(default = "default_true")]
    pub show_visualizer: bool,
    /// Show live auto-reloading "Now Playing" text bar.
    #[serde(default = "default_true")]
    pub show_nowplaying: bool,
    /// Push to enabled station RTMP targets (YouTube, TikTok, Twitch, etc.).
    #[serde(default = "default_true")]
    pub enable_rtmp: bool,
    /// Publish live Video HLS at `/hls/:shortcode/video.m3u8`.
    #[serde(default = "default_true")]
    pub enable_hls: bool,
    /// Video framerate (default 24 fps for low CPU 24/7 operation).
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// Base canvas resolution bitrate in kbps (default 2500).
    #[serde(default = "default_bitrate")]
    pub video_bitrate_kbps: u32,
}

fn default_true() -> bool {
    true
}
fn default_fps() -> u32 {
    24
}
fn default_bitrate() -> u32 {
    2500
}

impl Default for VisualAutoDjConfig {
    fn default() -> Self {
        Self {
            background_path: None,
            show_visualizer: true,
            show_nowplaying: true,
            enable_rtmp: true,
            enable_hls: true,
            fps: 24,
            video_bitrate_kbps: 2500,
        }
    }
}

/// Public status snapshot of a station's 24/7 Visual AutoDJ process.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualAutoDjStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub background_file: Option<String>,
    pub hls_url: Option<String>,
    pub rtmp_targets: Vec<String>,
    pub started_at: Option<chrono::DateTime<Utc>>,
}

struct RunningVisualJob {
    child: Child,
    metadata_task: tokio::task::JoinHandle<()>,
    status: VisualAutoDjStatus,
}

/// Manages active 24/7 Visual AutoDJ FFmpeg processes across stations.
#[derive(Clone, Default)]
pub struct VisualAutoDjManager {
    jobs: Arc<tokio::sync::Mutex<HashMap<String, RunningVisualJob>>>,
    backgrounds: Arc<RwLock<HashMap<String, String>>>,
}

impl VisualAutoDjManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_background(&self, shortcode: &str, path: String) {
        self.backgrounds
            .write()
            .expect("backgrounds lock poisoned")
            .insert(shortcode.to_string(), path);
    }

    pub fn get_background(&self, shortcode: &str) -> Option<String> {
        self.backgrounds
            .read()
            .expect("backgrounds lock poisoned")
            .get(shortcode)
            .cloned()
    }

    pub async fn status(&self, shortcode: &str) -> VisualAutoDjStatus {
        let mut guard = self.jobs.lock().await;
        if let Some(job) = guard.get_mut(shortcode) {
            if let Ok(Some(_)) = job.child.try_wait() {
                job.metadata_task.abort();
                guard.remove(shortcode);
            } else {
                return job.status.clone();
            }
        }
        VisualAutoDjStatus {
            running: false,
            pid: None,
            background_file: self.get_background(shortcode),
            hls_url: None,
            rtmp_targets: Vec::new(),
            started_at: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        mount: Arc<MountState>,
        audio_input_url: &str,
        data_dir: &Path,
        mut cfg: VisualAutoDjConfig,
        rtmp_targets: &[RtmpTarget],
        video_live: &Arc<RwLock<HashMap<String, VideoLiveStatus>>>,
    ) -> Result<VisualAutoDjStatus, String> {
        let shortcode = mount.station.shortcode.clone();

        // Stop any previous visual job for this station
        self.stop(&shortcode, video_live).await;

        if cfg.background_path.is_none() {
            cfg.background_path = self.get_background(&shortcode).or_else(|| {
                let default_lofi = Path::new("assets/lofi-girl-fallback.mp4");
                if default_lofi.exists() {
                    Some(default_lofi.to_string_lossy().to_string())
                } else {
                    None
                }
            });
        }

        let visual_dir = data_dir.join(&shortcode).join("visual");
        tokio::fs::create_dir_all(&visual_dir)
            .await
            .map_err(|e| format!("failed to create visual directory: {e}"))?;

        let nowplaying_file = visual_dir.join("nowplaying.txt");
        let initial_np = format_nowplaying_line(&mount.station.name, &mount.now_playing().stream_title);
        write_text_atomic(&nowplaying_file, &initial_np).await;

        let hls_dir = if cfg.enable_hls {
            let dir = data_dir.join(&shortcode).join("hls");
            tokio::fs::create_dir_all(&dir)
                .await
                .map_err(|e| format!("failed to create hls directory: {e}"))?;
            Some(dir)
        } else {
            None
        };

        let active_targets: Vec<RtmpTarget> = if cfg.enable_rtmp {
            rtmp_targets.to_vec()
        } else {
            Vec::new()
        };

        let args = build_visual_autodj_ffmpeg_args(
            audio_input_url,
            &mount.station.name,
            &nowplaying_file,
            &cfg,
            &active_targets,
            hls_dir.as_deref(),
        );

        let child = Command::new("ffmpeg")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("failed to spawn ffmpeg for 24/7 Visual AutoDJ: {e}"))?;

        let pid = child.id();
        let started_at = Utc::now();
        let hls_url = if hls_dir.is_some() {
            Some(format!("/hls/{shortcode}/video.m3u8"))
        } else {
            None
        };
        let target_names: Vec<String> = active_targets
            .iter()
            .map(|t| format!("{} ({})", t.name, t.platform.as_str()))
            .collect();

        // Spawn live metadata watcher to update nowplaying.txt whenever the track changes
        let np_file_clone = nowplaying_file.clone();
        let station_name = mount.station.name.clone();
        let mut rx = mount.subscribe_now_playing();
        let metadata_task = tokio::spawn(async move {
            while let Ok(np) = rx.recv().await {
                let line = format_nowplaying_line(&station_name, &np.stream_title);
                write_text_atomic(&np_file_clone, &line).await;
            }
        });

        let status = VisualAutoDjStatus {
            running: true,
            pid,
            background_file: cfg.background_path.clone(),
            hls_url: hls_url.clone(),
            rtmp_targets: target_names.clone(),
            started_at: Some(started_at),
        };

        video_live
            .write()
            .expect("video_live lock poisoned")
            .insert(
                shortcode.clone(),
                VideoLiveStatus {
                    is_live: true,
                    dj: "24/7 Visual AutoDJ".to_string(),
                    hls_url,
                    rtmp_targets: target_names,
                    started_at,
                },
            );

        self.jobs.lock().await.insert(
            shortcode.clone(),
            RunningVisualJob {
                child,
                metadata_task,
                status: status.clone(),
            },
        );

        info!(
            station = %shortcode,
            pid = ?pid,
            rtmp_targets = active_targets.len(),
            "started 24/7 Visual AutoDJ (Lofi Girl mode)"
        );

        Ok(status)
    }

    pub async fn stop(
        &self,
        shortcode: &str,
        video_live: &Arc<RwLock<HashMap<String, VideoLiveStatus>>>,
    ) -> bool {
        let removed = self.jobs.lock().await.remove(shortcode);
        if let Some(mut job) = removed {
            job.metadata_task.abort();
            let _ = job.child.kill().await;
            let _ = job.child.wait().await;
            video_live
                .write()
                .expect("video_live lock poisoned")
                .remove(shortcode);
            info!(station = %shortcode, "stopped 24/7 Visual AutoDJ");
            true
        } else {
            false
        }
    }

    pub async fn stop_all(&self) {
        let mut guard = self.jobs.lock().await;
        for (shortcode, mut job) in guard.drain() {
            job.metadata_task.abort();
            let _ = job.child.kill().await;
            let _ = job.child.wait().await;
            info!(station = %shortcode, "stopped 24/7 Visual AutoDJ on shutdown");
        }
    }
}

fn format_nowplaying_line(station_name: &str, stream_title: &str) -> String {
    let clean = stream_title.replace(['\r', '\n'], " ").trim().to_string();
    if clean.is_empty() {
        format!("LIVE 24/7  |  {station_name}")
    } else {
        format!("NOW PLAYING:  {clean}  |  {station_name}")
    }
}

async fn write_text_atomic(path: &Path, content: &str) {
    let tmp = path.with_extension("txt.tmp");
    if tokio::fs::write(&tmp, content).await.is_ok() {
        if let Err(err) = tokio::fs::rename(&tmp, path).await {
            warn!(error = %err, "failed to atomically update nowplaying.txt");
        }
    }
}

/// Checks if a background file path is a static image (needs `-loop 1`) vs video/gif (`-stream_loop -1`).
pub fn is_static_image_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".bmp")
}

/// Escapes a file path for FFmpeg `drawtext=textfile=...`.
fn escape_ffmpeg_filter_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

/// Builds the complete FFmpeg command for 24/7 Visual AutoDJ ("Lofi Girl" mode):
/// - Input 0: Looped video/image background or synthetic dark neon canvas
/// - Input 1: Station's live HTTP radio stream with auto-reconnect
/// - Filtergraph: 1280x720 base + optional `showwaves` audio visualizer + live `drawtext` NowPlaying bar
/// - Outputs: All enabled RTMP targets (16:9 YouTube, 9:16 TikTok, etc.) + optional Video HLS
pub fn build_visual_autodj_ffmpeg_args(
    audio_input_url: &str,
    _station_name: &str,
    nowplaying_file: &Path,
    cfg: &VisualAutoDjConfig,
    rtmp_targets: &[RtmpTarget],
    hls_dir: Option<&Path>,
) -> Vec<String> {
    let fps = cfg.fps.clamp(10, 60);
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-re".to_string(),
    ];

    // Input 0: Visual background (custom looped video/image OR generated dark canvas)
    if let Some(bg) = cfg.background_path.as_deref().filter(|s| !s.trim().is_empty()) {
        if is_static_image_path(bg) {
            args.extend([
                "-loop".into(),
                "1".into(),
                "-framerate".into(),
                fps.to_string(),
                "-i".into(),
                bg.to_string(),
            ]);
        } else {
            args.extend(["-stream_loop".into(), "-1".into(), "-i".into(), bg.to_string()]);
        }
    } else {
        args.extend([
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            format!("color=c=0x18181b:s=1280x720:r={fps}"),
        ]);
    }

    // Input 1: Live audio stream from RustCast mount with auto-reconnect
    args.extend([
        "-reconnect".into(),
        "1".into(),
        "-reconnect_streamed".into(),
        "1".into(),
        "-reconnect_delay_max".into(),
        "5".into(),
        "-i".into(),
        audio_input_url.to_string(),
    ]);

    // Build filter_complex: scale base -> optional showwaves -> optional drawtext NowPlaying
    let mut filters: Vec<String> = Vec::new();
    filters.push(format!(
        "[0:v]scale=1280:720:force_original_aspect_ratio=increase,crop=1280:720,fps={fps},format=yuv420p[bg]"
    ));

    let mut current_v = "bg".to_string();
    if cfg.show_visualizer {
        filters.push(format!(
            "[1:a]showwaves=s=1200x120:mode=cline:rate={fps}:colors=0xe879f9@0.85|0x7c3aed@0.85[waves]"
        ));
        filters.push(format!("[{current_v}][waves]overlay=40:520:shortest=0[v_wave]"));
        current_v = "v_wave".to_string();
    }

    if cfg.show_nowplaying {
        let np_escaped = escape_ffmpeg_filter_path(nowplaying_file);
        filters.push(format!(
            "[{current_v}]drawbox=x=0:y=650:w=1280:h=70:color=0x09090b@0.78:t=fill,drawtext=textfile='{np_escaped}':reload=1:fontcolor=white:fontsize=26:x=32:y=673[v_out]"
        ));
        current_v = "v_out".to_string();
    }

    // Split video stream if we have multiple outputs (RTMP targets + HLS)
    let total_outputs = rtmp_targets.len() + usize::from(hls_dir.is_some());
    let output_count = total_outputs.max(1);
    let mut split_labels: Vec<String> = Vec::new();
    if output_count > 1 {
        let mut split_str = format!("[{current_v}]split={output_count}");
        for idx in 0..output_count {
            let lbl = format!("vout{idx}");
            split_str.push_str(&format!("[{lbl}]"));
            split_labels.push(lbl);
        }
        filters.push(split_str);
    } else {
        split_labels.push(current_v);
    }

    args.extend(["-filter_complex".into(), filters.join(";")]);

    let mut label_idx = 0;

    // Output 1..N: RTMP Targets (YouTube, TikTok, Twitch, etc.)
    for target in rtmp_targets {
        let push_url = target.full_push_url();
        if push_url.is_empty() {
            continue;
        }
        let vlbl = &split_labels[label_idx];
        label_idx += 1;
        let vbr = target.video_bitrate_kbps.clamp(300, 12000);
        let buf = vbr * 2;
        let gop = fps * 2;

        args.extend(["-map".into(), format!("[{vlbl}]"), "-map".into(), "1:a:0".into()]);
        if target.orientation == VideoOrientation::Portrait {
            args.extend([
                "-vf".into(),
                "scale=720:1280:force_original_aspect_ratio=increase,crop=720:1280,format=yuv420p"
                    .into(),
            ]);
        }
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-b:v".into(),
            format!("{vbr}k"),
            "-maxrate".into(),
            format!("{vbr}k"),
            "-bufsize".into(),
            format!("{buf}k"),
            "-g".into(),
            gop.to_string(),
            "-keyint_min".into(),
            gop.to_string(),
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

    // Optional Video HLS Output
    if let Some(dir) = hls_dir {
        let vlbl = &split_labels[label_idx];
        let vbr = cfg.video_bitrate_kbps.clamp(300, 12000);
        let gop = fps * 2;
        let seg_pattern = dir.join("video_%03d.ts").to_string_lossy().to_string();
        let playlist_path = dir.join("video.m3u8").to_string_lossy().to_string();

        args.extend([
            "-map".into(),
            format!("[{vlbl}]"),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-b:v".into(),
            format!("{vbr}k"),
            "-g".into(),
            gop.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustcast_core::RtmpPlatform;
    use std::path::PathBuf;

    #[test]
    fn detects_static_image_vs_video_background() {
        assert!(is_static_image_path("/app/data/lofi.png"));
        assert!(is_static_image_path("/app/data/cover.JPG"));
        assert!(!is_static_image_path("/app/data/lofi_loop.mp4"));
        assert!(!is_static_image_path("/app/data/loop.webm"));
    }

    #[test]
    fn builds_visual_autodj_args_with_visualizer_nowplaying_rtmp_and_hls() {
        let now = Utc::now();
        let targets = vec![
            RtmpTarget {
                id: 1,
                station_id: 1,
                name: "YouTube Lofi 24/7".into(),
                platform: RtmpPlatform::Youtube,
                rtmp_url: "rtmps://a.rtmps.youtube.com/live2".into(),
                stream_key: "yt-lofi-key".into(),
                stream_key_masked: "••••-key".into(),
                orientation: VideoOrientation::Landscape,
                video_bitrate_kbps: 2500,
                is_enabled: true,
                created_at: now,
            },
            RtmpTarget {
                id: 2,
                station_id: 1,
                name: "TikTok 24/7".into(),
                platform: RtmpPlatform::Tiktok,
                rtmp_url: "rtmp://push-rtmp.tiktokcdn.com/game".into(),
                stream_key: "tt-lofi-key".into(),
                stream_key_masked: "••••-key".into(),
                orientation: VideoOrientation::Portrait,
                video_bitrate_kbps: 2000,
                is_enabled: true,
                created_at: now,
            },
        ];

        let cfg = VisualAutoDjConfig {
            background_path: Some("/app/data/lofi_loop.mp4".into()),
            show_visualizer: true,
            show_nowplaying: true,
            enable_rtmp: true,
            enable_hls: true,
            fps: 24,
            video_bitrate_kbps: 2500,
        };

        let np_file = PathBuf::from("/tmp/rustcast_visual/nowplaying.txt");
        let hls_dir = PathBuf::from("/tmp/rustcast_hls");
        let args = build_visual_autodj_ffmpeg_args(
            "http://127.0.0.1:8000/radio.mp3",
            "RustCast Radio",
            &np_file,
            &cfg,
            &targets,
            Some(&hls_dir),
        );

        assert!(args.contains(&"-stream_loop".to_string()));
        assert!(args.contains(&"/app/data/lofi_loop.mp4".to_string()));
        assert!(args.contains(&"http://127.0.0.1:8000/radio.mp3".to_string()));
        assert!(args.iter().any(|a| a.contains("showwaves=")));
        assert!(args.iter().any(|a| a.contains("drawtext=textfile=")));
        assert!(args.iter().any(|a| a.contains("split=3")));
        assert!(args.contains(&"rtmps://a.rtmps.youtube.com/live2/yt-lofi-key".to_string()));
        assert!(args.contains(&"rtmp://push-rtmp.tiktokcdn.com/game/tt-lofi-key".to_string()));
        assert!(args.iter().any(|a| a.ends_with("video.m3u8")));
    }
}
