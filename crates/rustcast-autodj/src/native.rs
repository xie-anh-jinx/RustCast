//! Native pure-Rust MP3 passthrough AutoDJ engine (zero external binaries, ~0% CPU).

use crate::AudioEngine;
use async_trait::async_trait;
use bytes::Bytes;
use rustcast_core::{EngineStatus, RustCastError, StationConfig};
use rustcast_stream::MountState;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch, Mutex};
use tokio::task::JoinHandle;
use tracing::{info, warn};

/// Chunk size (in bytes) pushed per pacing tick during MP3 passthrough.
const STREAM_CHUNK_BYTES: usize = 4096;

/// Strips an ID3v2 header (if present) from raw MP3 bytes so listeners receive clean MPEG frames.
pub fn strip_id3v2_header(data: &[u8]) -> &[u8] {
    if data.len() < 10 || &data[0..3] != b"ID3" {
        return data;
    }

    // Synchsafe 28-bit integer (7 bits per byte)
    let size = ((data[6] as usize & 0x7f) << 21)
        | ((data[7] as usize & 0x7f) << 14)
        | ((data[8] as usize & 0x7f) << 7)
        | (data[9] as usize & 0x7f);

    let has_footer = (data[5] & 0x10) != 0;
    let total_header = 10 + size + if has_footer { 10 } else { 0 };

    if total_header >= data.len() {
        &data[data.len()..]
    } else {
        &data[total_header..]
    }
}

/// Strips a trailing 128-byte ID3v1 tag (`TAG...`) if present.
pub fn strip_id3v1_trailer(data: &[u8]) -> &[u8] {
    if data.len() >= 128 && &data[data.len() - 128..data.len() - 125] == b"TAG" {
        &data[..data.len() - 128]
    } else {
        data
    }
}

/// Parses `(artist, title)` from a file stem (`"Artist - Title"` or fallback stem).
fn parse_track_label(path: &Path) -> (Option<String>, String) {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track");
    match stem.split_once(" - ") {
        Some((artist, title)) => (Some(artist.trim().to_string()), title.trim().to_string()),
        None => (None, stem.trim().to_string()),
    }
}

fn collect_mp3_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(collect_mp3_files(&path));
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("mp3"))
            .unwrap_or(false)
        {
            files.push(path);
        }
    }
    files.sort();
    files
}

struct RunningTask {
    stop_tx: watch::Sender<bool>,
    skip_tx: mpsc::Sender<()>,
    handle: JoinHandle<()>,
}

/// Ultra-lightweight pure-Rust MP3 passthrough AutoDJ engine.
///
/// Streams `.mp3` files from `station.media_dir` directly into [`MountState`] at the
/// configured station bitrate without spawning Liquidsoap or FFmpeg.
pub struct NativePassthroughEngine {
    station: StationConfig,
    mount: Arc<MountState>,
    request_queue: Arc<Mutex<VecDeque<PathBuf>>>,
    task: Mutex<Option<RunningTask>>,
}

impl NativePassthroughEngine {
    pub fn new(station: StationConfig, mount: Arc<MountState>) -> Self {
        Self {
            station,
            mount,
            request_queue: Arc::new(Mutex::new(VecDeque::new())),
            task: Mutex::new(None),
        }
    }
}

#[async_trait]
impl AudioEngine for NativePassthroughEngine {
    fn name(&self) -> &'static str {
        "native_passthrough"
    }

    async fn status(&self) -> EngineStatus {
        let mut guard = self.task.lock().await;
        if let Some(running) = guard.as_ref() {
            if !running.handle.is_finished() {
                return EngineStatus::Running {
                    pid: std::process::id(),
                };
            }
            *guard = None;
        }
        EngineStatus::Stopped
    }

    async fn start(&self) -> Result<EngineStatus, RustCastError> {
        let mut guard = self.task.lock().await;
        if let Some(running) = guard.as_ref() {
            if !running.handle.is_finished() {
                return Ok(EngineStatus::Running {
                    pid: std::process::id(),
                });
            }
        }

        let media_dir = PathBuf::from(&self.station.media_dir);
        tokio::fs::create_dir_all(&media_dir).await?;

        let (stop_tx, mut stop_rx) = watch::channel(false);
        let (skip_tx, mut skip_rx) = mpsc::channel::<()>(8);

        let station = self.station.clone();
        let mount = Arc::clone(&self.mount);
        let request_queue = Arc::clone(&self.request_queue);

        let bytes_per_sec = ((station.bitrate_kbps.max(32) as u64) * 1000 / 8).max(4000);
        let chunk_duration_ms = ((STREAM_CHUNK_BYTES as u64) * 1000 / bytes_per_sec).max(10);
        let chunk_interval = Duration::from_millis(chunk_duration_ms);

        info!(
            station = %station.shortcode,
            media_dir = %media_dir.display(),
            bitrate_kbps = station.bitrate_kbps,
            chunk_interval_ms = chunk_duration_ms,
            "starting NativePassthroughEngine"
        );

        let handle = tokio::spawn(async move {
            mount.set_online(true);

            'outer: loop {
                if *stop_rx.borrow() {
                    break;
                }

                let dir_clone = media_dir.clone();
                let files = tokio::task::spawn_blocking(move || collect_mp3_files(&dir_clone))
                    .await
                    .unwrap_or_default();

                if files.is_empty() {
                    tokio::select! {
                        _ = stop_rx.changed() => {
                            if *stop_rx.borrow() { break 'outer; }
                        }
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                    continue;
                }

                for auto_file in files {
                    if *stop_rx.borrow() {
                        break 'outer;
                    }

                    // Priority: play queued listener request before next AutoDJ track.
                    let file = {
                        let mut q = request_queue.lock().await;
                        q.pop_front().unwrap_or(auto_file)
                    };

                    let Ok(raw) = tokio::fs::read(&file).await else {
                        warn!(file = %file.display(), "failed to read MP3 file");
                        continue;
                    };

                    let clean = strip_id3v1_trailer(strip_id3v2_header(&raw));
                    if clean.is_empty() {
                        continue;
                    }

                    let (artist, title) = parse_track_label(&file);
                    mount.update_metadata(artist, Some(title), None, Some(false));

                    // Drain any stale skip signals before starting the track.
                    while skip_rx.try_recv().is_ok() {}

                    let mut offset = 0;
                    let mut ticker = tokio::time::interval(chunk_interval);
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

                    while offset < clean.len() {
                        let end = (offset + STREAM_CHUNK_BYTES).min(clean.len());
                        let chunk = Bytes::copy_from_slice(&clean[offset..end]);
                        mount.publish_audio(chunk);
                        offset = end;

                        tokio::select! {
                            _ = stop_rx.changed() => {
                                if *stop_rx.borrow() { break 'outer; }
                            }
                            Some(()) = skip_rx.recv() => {
                                info!(station = %station.shortcode, "native engine skipped track");
                                break;
                            }
                            _ = ticker.tick() => {}
                        }
                    }
                }
            }

            mount.set_online(false);
            info!(station = %station.shortcode, "NativePassthroughEngine stopped");
        });

        *guard = Some(RunningTask {
            stop_tx,
            skip_tx,
            handle,
        });

        Ok(EngineStatus::Running {
            pid: std::process::id(),
        })
    }

    async fn stop(&self) -> Result<(), RustCastError> {
        let mut guard = self.task.lock().await;
        if let Some(running) = guard.take() {
            let _ = running.stop_tx.send(true);
            let _ = running.handle.await;
        }
        Ok(())
    }

    async fn skip(&self) -> Result<(), RustCastError> {
        let guard = self.task.lock().await;
        let Some(running) = guard.as_ref() else {
            return Err(RustCastError::Engine(
                "native passthrough engine is not running".into(),
            ));
        };
        running
            .skip_tx
            .send(())
            .await
            .map_err(|e| RustCastError::Engine(format!("failed to send skip signal: {e}")))
    }

    async fn enqueue_request(&self, file_path: &str) -> Result<(), RustCastError> {
        let path = PathBuf::from(file_path);
        self.request_queue.lock().await.push_back(path);
        info!(station = %self.station.shortcode, file = file_path, "queued listener request in NativePassthroughEngine");
        Ok(())
    }

    fn render_config(&self) -> String {
        format!(
            r#"# RustCast Native Passthrough Engine (Pure Rust — Zero External Binaries)
engine = "native_passthrough"
station = "{shortcode}"
mount_path = "{mount}"
media_dir = "{media_dir}"
bitrate_kbps = {bitrate}
chunk_bytes = {chunk}
id3_strip = true
"#,
            shortcode = self.station.shortcode,
            mount = self.station.mount_path,
            media_dir = self.station.media_dir,
            bitrate = self.station.bitrate_kbps,
            chunk = STREAM_CHUNK_BYTES,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_id3v2_header_and_id3v1_trailer() {
        // ID3v2 header with synchsafe size = 4 bytes -> total header = 14 bytes
        let mut buf = vec![b'I', b'D', b'3', 3, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4];
        buf.extend_from_slice(b"MPEG_FRAME_DATA");
        let mut id3v1 = vec![0u8; 128];
        id3v1[0..3].copy_from_slice(b"TAG");
        buf.extend_from_slice(&id3v1);

        let stripped = strip_id3v1_trailer(strip_id3v2_header(&buf));
        assert_eq!(stripped, b"MPEG_FRAME_DATA");
    }

    #[tokio::test]
    async fn streams_mp3_bytes_and_updates_metadata() {
        let temp_dir = std::env::temp_dir().join(format!(
            "rustcast_native_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let mp3_path = temp_dir.join("Daft Punk - Voyager.mp3");
        let mut fake_mp3 = vec![b'I', b'D', b'3', 3, 0, 0, 0, 0, 0, 2, 0xAA, 0xBB];
        fake_mp3.extend_from_slice(&vec![0xFF; 5000]);
        std::fs::write(&mp3_path, fake_mp3).unwrap();

        let mut station = StationConfig::default_station();
        station.media_dir = temp_dir.to_string_lossy().to_string();
        let mount = MountState::new(station.clone());
        let mut listener = mount.subscribe_listener();

        let engine = NativePassthroughEngine::new(station, Arc::clone(&mount));
        let status = engine.start().await.unwrap();
        assert!(matches!(status, EngineStatus::Running { .. }));

        let first_chunk = tokio::time::timeout(Duration::from_secs(2), listener.rx.recv())
            .await
            .expect("timed out waiting for audio chunk")
            .expect("broadcast closed");
        assert_eq!(first_chunk.len(), STREAM_CHUNK_BYTES);
        assert!(first_chunk.iter().all(|&b| b == 0xFF));

        let np = mount.now_playing();
        assert!(np.is_online);
        assert_eq!(np.stream_title, "Daft Punk - Voyager");

        engine.stop().await.unwrap();
        assert_eq!(engine.status().await, EngineStatus::Stopped);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
