//! Phase 17C: OBS / External RTMP Ingest Server
//!
//! Allows broadcasters using OBS Studio, Streamlabs, PRISM Live, or Larix Broadcaster (mobile)
//! to push RTMP directly to RustCast (`rtmp://<host>:1935/live/<stream_key>`).
//! RustCast splits the incoming RTMP feed in real time into:
//! 1. Station Radio Audio Mount (`pipe:1` -> MP3/AAC/OGG -> `MountState` + optional recording)
//! 2. External RTMP Simulcast Targets (YouTube 16:9, TikTok 9:16, Twitch, Facebook, Custom)
//! 3. Live Video HLS (`/hls/:shortcode/video.m3u8`) for web viewers & `app-web3radio`

use crate::state::VideoLiveStatus;
use bytes::Bytes;
use chrono::Utc;
use rustcast_core::{AudioFormat, RtmpTarget, VideoOrientation};
use rustcast_stream::MountState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::watch;
use tracing::{info, warn};

/// Configuration for starting an OBS / External RTMP Ingest listener on a station.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtmpIngestConfig {
    /// TCP port to listen for incoming RTMP connections (default `1935`).
    #[serde(default = "default_rtmp_port")]
    pub port: u16,
    /// Push incoming video+audio to all enabled station RTMP targets (YouTube, TikTok, etc.).
    #[serde(default = "default_true")]
    pub enable_rtmp: bool,
    /// Publish live Video HLS at `/hls/:shortcode/video.m3u8`.
    #[serde(default = "default_true")]
    pub enable_hls: bool,
    /// Automatically re-arm the listener after OBS disconnects so the station stays ready.
    #[serde(default = "default_true")]
    pub auto_rearm: bool,
    /// Optional custom stream key; defaults to `<shortcode>_<harbor_password>`.
    #[serde(default)]
    pub stream_key: Option<String>,
}

fn default_rtmp_port() -> u16 {
    std::env::var("RUSTCAST_RTMP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1935)
}

fn default_true() -> bool {
    true
}

impl Default for RtmpIngestConfig {
    fn default() -> Self {
        Self {
            port: default_rtmp_port(),
            enable_rtmp: true,
            enable_hls: true,
            auto_rearm: true,
            stream_key: None,
        }
    }
}

/// Public status snapshot of a station's OBS / RTMP Ingest listener.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RtmpIngestStatus {
    pub listening: bool,
    pub live: bool,
    pub port: u16,
    pub app_path: String,
    pub stream_key_masked: String,
    pub hls_url: Option<String>,
    pub rtmp_targets: Vec<String>,
    pub started_at: Option<chrono::DateTime<Utc>>,
}

struct RunningIngestJob {
    stop_tx: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
    status: Arc<RwLock<RtmpIngestStatus>>,
}

/// Manages active OBS / External RTMP Ingest listeners across stations.
#[derive(Clone, Default)]
pub struct RtmpIngestManager {
    jobs: Arc<tokio::sync::Mutex<HashMap<String, RunningIngestJob>>>,
}

impl RtmpIngestManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn status(&self, shortcode: &str, default_key: &str) -> RtmpIngestStatus {
        let guard = self.jobs.lock().await;
        if let Some(job) = guard.get(shortcode) {
            return job.status.read().expect("ingest status lock poisoned").clone();
        }
        RtmpIngestStatus {
            listening: false,
            live: false,
            port: default_rtmp_port(),
            app_path: "live".to_string(),
            stream_key_masked: RtmpTarget::mask_key(default_key),
            hls_url: None,
            rtmp_targets: Vec::new(),
            started_at: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        mount: Arc<MountState>,
        data_dir: &Path,
        cfg: RtmpIngestConfig,
        rtmp_targets: Vec<RtmpTarget>,
        video_live: Arc<RwLock<HashMap<String, VideoLiveStatus>>>,
    ) -> Result<RtmpIngestStatus, String> {
        let shortcode = mount.station.shortcode.clone();

        // Stop any existing ingest listener for this station first
        self.stop(&shortcode, &video_live).await;

        let stream_key = cfg
            .stream_key
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{}_{}", shortcode, mount.station.harbor_password));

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
            rtmp_targets
        } else {
            Vec::new()
        };

        let hls_url = if hls_dir.is_some() {
            Some(format!("/hls/{shortcode}/video.m3u8"))
        } else {
            None
        };
        let target_names: Vec<String> = active_targets
            .iter()
            .map(|t| format!("{} ({})", t.name, t.platform.as_str()))
            .collect();

        let initial_status = RtmpIngestStatus {
            listening: true,
            live: false,
            port: cfg.port,
            app_path: "live".to_string(),
            stream_key_masked: RtmpTarget::mask_key(&stream_key),
            hls_url: hls_url.clone(),
            rtmp_targets: target_names.clone(),
            started_at: Some(Utc::now()),
        };

        let shared_status = Arc::new(RwLock::new(initial_status.clone()));
        let (stop_tx, mut stop_rx) = watch::channel(false);

        let rec_dir = data_dir.join(&shortcode).join("recordings");
        let status_clone = Arc::clone(&shared_status);
        let shortcode_clone = shortcode.clone();

        let task = tokio::spawn(async move {
            loop {
                if *stop_rx.borrow() {
                    break;
                }

                let args = build_rtmp_ingest_ffmpeg_args(
                    cfg.port,
                    &stream_key,
                    mount.station.format,
                    mount.station.bitrate_kbps,
                    &active_targets,
                    hls_dir.as_deref(),
                );

                let mut child = match Command::new("ffmpeg")
                    .args(&args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .spawn()
                {
                    Ok(c) => c,
                    Err(err) => {
                        warn!(station = %shortcode_clone, error = %err, "failed to spawn ffmpeg RTMP ingest listener");
                        break;
                    }
                };

                info!(
                    station = %shortcode_clone,
                    port = cfg.port,
                    rtmp_targets = active_targets.len(),
                    "OBS/RTMP Ingest listener armed and waiting for connection"
                );

                let mut stdout = match child.stdout.take() {
                    Some(s) => s,
                    None => break,
                };

                let mut rec_file: Option<tokio::fs::File> = None;
                let mut went_live = false;
                let mut buf = vec![0u8; 4096];

                loop {
                    tokio::select! {
                        _ = stop_rx.changed() => {
                            if *stop_rx.borrow() {
                                let _ = child.kill().await;
                                break;
                            }
                        }
                        read_res = stdout.read(&mut buf) => {
                            match read_res {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    if !went_live {
                                        went_live = true;
                                        mount.set_online(true);
                                        mount.update_metadata(
                                            Some("OBS / RTMP Live".into()),
                                            Some(format!("{} Live Video", mount.station.name)),
                                            None,
                                            Some(true),
                                        );
                                        status_clone.write().expect("status lock").live = true;
                                        video_live.write().expect("video_live lock").insert(
                                            shortcode_clone.clone(),
                                            VideoLiveStatus {
                                                is_live: true,
                                                dj: "OBS / RTMP Ingest".into(),
                                                hls_url: hls_url.clone(),
                                                rtmp_targets: target_names.clone(),
                                                started_at: Utc::now(),
                                            },
                                        );
                                        if mount.station.enable_live_recording
                                            && tokio::fs::create_dir_all(&rec_dir).await.is_ok()
                                        {
                                            let ext = mount.station.format.as_str();
                                            let fname = format!(
                                                "obs_{}.{ext}",
                                                Utc::now().format("%Y-%m-%d_%H-%M-%S")
                                            );
                                            rec_file = tokio::fs::File::create(rec_dir.join(fname))
                                                .await
                                                .ok();
                                        }
                                        info!(station = %shortcode_clone, "OBS/RTMP broadcaster connected and live!");
                                    }
                                    let slice = &buf[..n];
                                    if let Some(f) = rec_file.as_mut() {
                                        let _ = f.write_all(slice).await;
                                    }
                                    mount.publish_audio(Bytes::copy_from_slice(slice));
                                }
                            }
                        }
                    }
                }

                let _ = child.wait().await;
                if let Some(mut f) = rec_file {
                    let _ = f.flush().await;
                }

                if went_live {
                    mount.update_metadata(None, None, None, Some(false));
                    mount.set_online(false);
                    status_clone.write().expect("status lock").live = false;
                    video_live
                        .write()
                        .expect("video_live lock")
                        .remove(&shortcode_clone);
                    info!(station = %shortcode_clone, "OBS/RTMP broadcaster disconnected");
                }

                if !cfg.auto_rearm || *stop_rx.borrow() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }

            let mut st = status_clone.write().expect("status lock");
            st.listening = false;
            st.live = false;
        });

        self.jobs.lock().await.insert(
            shortcode,
            RunningIngestJob {
                stop_tx,
                task,
                status: shared_status,
            },
        );

        Ok(initial_status)
    }

    pub async fn stop(
        &self,
        shortcode: &str,
        video_live: &Arc<RwLock<HashMap<String, VideoLiveStatus>>>,
    ) -> bool {
        let removed = self.jobs.lock().await.remove(shortcode);
        if let Some(job) = removed {
            let _ = job.stop_tx.send(true);
            job.task.abort();
            video_live
                .write()
                .expect("video_live lock poisoned")
                .remove(shortcode);
            info!(station = %shortcode, "stopped OBS/RTMP Ingest listener");
            true
        } else {
            false
        }
    }

    pub async fn stop_all(&self) {
        let mut guard = self.jobs.lock().await;
        for (shortcode, job) in guard.drain() {
            let _ = job.stop_tx.send(true);
            job.task.abort();
            info!(station = %shortcode, "stopped OBS/RTMP Ingest listener on shutdown");
        }
    }
}

/// Builds FFmpeg CLI arguments to act as an RTMP Ingest server (`-listen 1`) for OBS / Larix / PRISM:
/// - Input: `rtmp://0.0.0.0:{port}/live/{stream_key}`
/// - Output 1 (`pipe:1`): audio-only transcoded for RustCast radio mount
/// - Output 2..N (`-f flv`): multi-RTMP simulcast (zero-copy for `Source`, scaled/cropped for 16:9 / 9:16)
/// - Optional HLS output (`video.m3u8`): zero-copy video+audio HLS for web browsers
pub fn build_rtmp_ingest_ffmpeg_args(
    port: u16,
    stream_key: &str,
    audio_format: AudioFormat,
    audio_bitrate_kbps: u32,
    rtmp_targets: &[RtmpTarget],
    hls_dir: Option<&Path>,
) -> Vec<String> {
    let listen_url = format!("rtmp://0.0.0.0:{port}/live/{}", stream_key.trim());
    let br = format!("{}k", audio_bitrate_kbps.clamp(32, 320));

    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-listen".to_string(),
        "1".to_string(),
        "-f".to_string(),
        "flv".to_string(),
        "-i".to_string(),
        listen_url,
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
        args.extend(["-map".into(), "0:v:0".into(), "-map".into(), "0:a:0".into()]);

        if target.orientation == VideoOrientation::Source {
            // Zero-copy passthrough (minimal CPU — ideal when OBS already encodes H.264 + AAC)
            args.extend([
                "-c:v".into(),
                "copy".into(),
                "-c:a".into(),
                "copy".into(),
                "-f".into(),
                "flv".into(),
                push_url,
            ]);
        } else {
            let vbr = target.video_bitrate_kbps.clamp(300, 12000);
            let buf = vbr * 2;
            let vf = match target.orientation {
                VideoOrientation::Portrait => {
                    "scale=720:1280:force_original_aspect_ratio=increase,crop=720:1280,format=yuv420p"
                }
                _ => {
                    "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,format=yuv420p"
                }
            };
            args.extend([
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
    }

    // Optional Video HLS Output (zero-copy when OBS sends H.264 + AAC)
    if let Some(dir) = hls_dir {
        let seg_pattern = dir.join("video_%03d.ts").to_string_lossy().to_string();
        let playlist_path = dir.join("video.m3u8").to_string_lossy().to_string();
        args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "0:a:0".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            "copy".into(),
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
    fn builds_obs_rtmp_ingest_args_with_zero_copy_and_tiktok_crop() {
        let now = Utc::now();
        let targets = vec![
            RtmpTarget {
                id: 1,
                station_id: 1,
                name: "YouTube Passthrough".into(),
                platform: RtmpPlatform::Youtube,
                rtmp_url: "rtmps://a.rtmps.youtube.com/live2".into(),
                stream_key: "yt-obs-key".into(),
                stream_key_masked: "••••-key".into(),
                orientation: VideoOrientation::Source,
                video_bitrate_kbps: 4500,
                is_enabled: true,
                created_at: now,
            },
            RtmpTarget {
                id: 2,
                station_id: 1,
                name: "TikTok Vertical".into(),
                platform: RtmpPlatform::Tiktok,
                rtmp_url: "rtmp://push-rtmp.tiktokcdn.com/game".into(),
                stream_key: "tt-obs-key".into(),
                stream_key_masked: "••••-key".into(),
                orientation: VideoOrientation::Portrait,
                video_bitrate_kbps: 2500,
                is_enabled: true,
                created_at: now,
            },
        ];

        let hls_dir = PathBuf::from("/tmp/rustcast_obs_hls");
        let args = build_rtmp_ingest_ffmpeg_args(
            1935,
            "rustcast_secret",
            AudioFormat::Mp3,
            128,
            &targets,
            Some(&hls_dir),
        );

        assert!(args.contains(&"-listen".to_string()));
        assert!(args.contains(&"rtmp://0.0.0.0:1935/live/rustcast_secret".to_string()));
        assert!(args.contains(&"libmp3lame".to_string()));
        assert!(args.contains(&"pipe:1".to_string()));
        assert!(args.contains(&"copy".to_string()));
        assert!(args.contains(&"rtmps://a.rtmps.youtube.com/live2/yt-obs-key".to_string()));
        assert!(args.contains(&"rtmp://push-rtmp.tiktokcdn.com/game/tt-obs-key".to_string()));
        assert!(args.iter().any(|a| a.contains("crop=720:1280")));
        assert!(args.iter().any(|a| a.ends_with("video.m3u8")));
    }
}
