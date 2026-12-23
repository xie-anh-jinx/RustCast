# Studi Arsitektur: AzuraCast vs RustCast

Dokumen ini merangkum hasil studi terhadap [AzuraCast](https://github.com/azuracast/azuracast) serta analisis teknis apakah membangun versi Rust (**RustCast**) akan membuatnya lebih ringan.

---

## 1. Bedah Arsitektur AzuraCast

AzuraCast adalah suite radio web *all-in-one* berbasis Docker yang menggabungkan beberapa teknologi lintas bahasa:

1. **Web Panel & REST API**: **PHP (PHP-FPM)** dengan **Slim 4**, **Doctrine ORM**, dan **Vue.js** di balik **Nginx**.
2. **Database & Cache/Queue**: **MariaDB/MySQL** untuk data relasional dan **Redis/Valkey** untuk cache, session, serta antrean background job.
3. **Real-Time NowPlaying**: **Centrifugo** (Go) untuk push WebSocket/SSE agar PHP tidak terbebani polling ribuan pendengar.
4. **Media Upload (SFTP)**: **SFTPGo** (Go) dengan callback ke backend PHP saat file baru diunggah.
5. **AutoDJ & Audio Processing**: **Liquidsoap** (OCaml) untuk penjadwalan playlist, crossfade, jingle, live DJ handover, audio DSP, dan encoding.
6. **Stream Distribution**: **Icecast2** (C) — atau SHOUTcast / RSAS — untuk menyalurkan stream audio ke pendengar.

### Kebutuhan Resource AzuraCast
- **RAM**: Minimal **2 GB**, rekomendasi **4 GB+**.
- **CPU**: Minimal **2 vCPU**, rekomendasi **4 vCPU**.
- **Disk**: Minimal **20 GB** (belum termasuk koleksi musik).
- **Arsitektur**: Fokus `x86_64`; perangkat ARM ber-RAM kecil (seperti Raspberry Pi 1–2 GB) sering terkena OOM.

---

## 2. Apakah Versi Rust Akan Lebih Ringan?

**Ya, jauh lebih ringan (potensi hemat RAM 5x–10x), namun perlu membedakan dua jenis beban kerja:**

### A. Control Plane, I/O, Real-Time, & Distribusi Stream (Penghematan Sangat Besar)
Sebagian besar penggunaan RAM di AzuraCast berasal dari banyaknya daemon terpisah (PHP-FPM workers, MariaDB buffer pool, Redis, Nginx, Centrifugo, SFTPGo).

Dengan Rust:
- **Single Binary Async (`tokio` + `axum`)**: Web API, panel admin (static assets ter-embed), SSE/WebSocket NowPlaying, background worker, dan HTTP/ICY stream server berjalan di satu proses tanpa GC pause.
- **Database Embedded (`SQLite` via `sqlx`)**: Nol proses database eksternal untuk skala kecil–menengah (tetap bisa mendukung PostgreSQL untuk skala besar).
- **Zero-Copy Stream Fan-Out**: Chunk audio dibagikan ke ribuan pendengar memakai `bytes::Bytes` lewat `tokio::sync::broadcast` — konsumsi RAM per pendengar hanya beberapa kilobyte.

### B. Audio Decoding, DSP, & Transcoding (Tetap Compute-Bound)
Jika stasiun melakukan **re-encoding real-time** (misal decode FLAC/MP3 -> crossfade -> normalisasi -> encode ke MP3/AAC/Opus), beban **CPU** terutama ditentukan oleh algoritma codec audio itu sendiri (LAME, Opus, FDK-AAC, FFmpeg).

Namun RustCast tetap bisa jauh lebih efisien pada lapisan ini dengan **2 mode operasi**:
1. **Passthrough / Remux Mode (Ultra-Ringan)**: Jika file audio sudah dalam format/bitrate target (misal MP3 128 kbps), RustCast langsung mengalirkan frame audio dengan pacing yang akurat — **CPU mendekati 0%**.
2. **Transcode / DSP Mode**: Menggunakan crate Rust (`symphonia`, `rubato`, `opus`) atau pipeline FFmpeg untuk fitur crossfade, live DJ mixing, dan multi-bitrate.

---

## 3. Rencana Stack Crate RustCast

- **Async & HTTP**: `tokio`, `axum`, `tower-http`, `bytes`
- **Database**: `sqlx` (SQLite default, PostgreSQL opsional)
- **Audio Metadata**: `lofty` (membaca ID3, Vorbis, FLAC, MP4 tags & cover art)
- **Audio Decode/Encode**: `symphonia` (pure Rust decoder), `ffmpeg-next` / subprocess FFmpeg (opsional untuk transcoding kompleks)
- **Serialization & Config**: `serde`, `serde_json`, `toml`
- **Observability**: `tracing`, `tracing-subscriber`
