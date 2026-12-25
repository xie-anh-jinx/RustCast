# RustCast

**RustCast** adalah alternatif ringan dan modern untuk [AzuraCast](https://github.com/azuracast/azuracast) yang dibangun dengan **Rust** + **PostgreSQL** + **Liquidsoap**.

Rust menggantikan Nginx, PHP-FPM/Slim/Doctrine, MariaDB, Redis, Centrifugo, SFTPGo, dan Icecast2 menjadi satu binary async (`axum` + `tokio` + `sqlx`), sementara Liquidsoap fokus menangani AutoDJ & audio DSP.

## Struktur Workspace

```text
RustCast/
├── Cargo.toml
├── rust-toolchain.toml        # Menggunakan Rust stable
├── docker-compose.yml         # PostgreSQL 16 siap pakai
├── .env.example               # Contoh konfigurasi environment
├── docs/
│   └── architecture.md        # Studi AzuraCast & desain arsitektur RustCast
└── crates/
    ├── rustcast-core/         # Model domain (StationConfig, Track, Playlist, SongHistory, NowPlaying)
    ├── rustcast-db/           # PostgreSQL pool, embedded SQL migrations, & repository (`sqlx`)
    ├── rustcast-autodj/       # Pluggable AudioEngine trait + Liquidsoap 2.x generator & process manager
    ├── rustcast-stream/       # Dynamic MountHub zero-copy fan-out & ICY metadata interleaver
    └── rustcast-server/       # Axum REST API, Media scanner/upload (`lofty`), SSE, Web UI, & ICY mount
```

## Menjalankan RustCast (Docker Compose Full Stack)

```bash
# Jalankan PostgreSQL 16 + RustCast (dengan Liquidsoap terpasang di container)
docker compose up -d --build
```

Atau jalankan secara lokal:

```bash
# 1. Jalankan PostgreSQL saja
docker compose up -d postgres

# 2. Jalankan test & server lokal
cargo test
export DATABASE_URL="postgres://rustcast:rustcast@127.0.0.1:5432/rustcast"
export RUSTCAST_REQUIRE_AUTH=true
cargo run -p rustcast-server
```
Saat pertama kali berjalan dengan `DATABASE_URL`, RustCast otomatis menjalankan migrasi PostgreSQL (`stations`, `tracks`, `playlists`, `playlist_tracks`, `song_history`) dan membuat stasiun default bila database masih kosong.

Buka `http://127.0.0.1:8000` di browser untuk mengakses Web Player, pemilih multi-stasiun, Media Library (Upload & Scan), serta kontrol Liquidsoap.

### Endpoint Utama
- **UI & Health**: `GET /`, `GET /health`
- **Auth (Argon2 + JWT)**: `POST /api/auth/setup`, `POST /api/auth/login`, `GET /api/auth/me`
- **Streaming (Icecast-compatible)**: `GET /:mount` (support `Icy-MetaData: 1`), `PUT /:mount` (Basic Auth)
- **NowPlaying & Real-Time SSE**: `GET /api/nowplaying`, `GET /api/nowplaying/:shortcode`, `GET /api/nowplaying/sse`
- **Multi-Station CRUD**: `GET /api/stations`, `POST /api/stations`, `DELETE /api/stations/:shortcode`
- **Audio Engine Controls**: `GET /api/stations/:shortcode/engine/config`, `POST /api/stations/:shortcode/engine/{start,stop,skip,switch}` (mendukung `liquidsoap` & `native`; alias `/liquidsoap/*` tetap aktif)
- **Media Library**: `GET /api/stations/:shortcode/media`, `POST /api/stations/:shortcode/media/upload`, `POST /api/stations/:shortcode/media/scan`, `DELETE /api/stations/:shortcode/media/:track_id`
- **Playlists & M3U Export**: `GET|POST /api/stations/:shortcode/playlists`, `GET|POST /api/stations/:shortcode/playlists/:playlist_id/tracks`, `POST /api/stations/:shortcode/playlists/:playlist_id/export`
- **Live DJ Harbor Accounts**: `GET|POST /api/stations/:shortcode/djs`, `DELETE /api/stations/:shortcode/djs/:dj_id`
- **Outbound Webhooks**: `GET|POST /api/stations/:shortcode/webhooks`, `DELETE /api/stations/:shortcode/webhooks/:webhook_id`
- **History & Internal Callbacks**: `GET /api/stations/:shortcode/history`, `POST /api/internal/{metadata,dj-auth,live}`, `GET /admin/metadata`

## Roadmap

- [x] **Phase 1 — Core Streaming, SSE & Liquidsoap Engine**: Pluggable `AudioEngine` trait, generator `radio.liq` + process manager + telnet skip, HTTP/ICY ingest & zero-copy fan-out, API NowPlaying + SSE, Web Player UI.
- [x] **Phase 2 — PostgreSQL Persistence & Media Library**: `rustcast-db` (`sqlx` + PostgreSQL migrations), multi-station CRUD dinamis, upload & scan metadata audio (`lofty`), playlists, dan `song_history`.
- [x] **Phase 3 — Auth, DJ Accounts, M3U Export & Webhooks**: Auth Argon2id + JWT Bearer, manajemen akun Live DJ Harbor di PostgreSQL + callback Liquidsoap (`dj-auth`, `live`), export playlist `.m3u`, dan outbound webhooks (Discord, Slack, Generic JSON).
- [x] **Phase 4 — Native Rust Passthrough Engine**: Backend `AudioEngine` kedua (`NativePassthroughEngine`) berbasis Rust murni dengan stripping ID3v2/ID3v1, bitrate pacing akurat, instant skip, serta switching runtime `liquidsoap` ↔ `native` via API & Web UI.
- [x] **Phase 5 — Public Radio, Song Requests, Album Art & Embed Player**: Halaman publik `/public/:shortcode`, Embed Player widget `/public/:shortcode/embed`, download `.m3u`/`.pls`, ekstraksi cover art (`lofty`), **Listener Song Requests** (cooldown + duplicate guard + Liquidsoap `request.queue` & Native priority queue), dan endpoint AzuraCast-compatible `/api/nowplaying/azura/:shortcode`.
- [x] **Phase 6 — Advanced Playlists, Scheduler, Multi-Mount & Remote Relays**: Rotasi berbobot (`random`), jadwal hari & jam (`switch`), jingle/sweeper (`once_per_x_songs` / `once_per_hour`), multi-mount point (MP3/AAC/OGG/Opus) dinamis di `MountHub`, serta outbound Remote Relays (Icecast & SHOUTcast).
- [x] **Phase 7 — Podcasts (RSS XML Apple/Spotify) & HLS Adaptive Streaming**: Manajemen Podcast & upload episode (PostgreSQL + `lofty`), generator RSS 2.0/iTunes XML (`/public/:shortcode/podcasts/:id/rss`), serta HLS output (`output.file.hls`) & endpoint `/hls/:shortcode/live.m3u8`.
- [x] **Phase 8 — Listener Analytics, Top Songs Reports, Audit Logs & System Backup**: Pelacakan sesi pendengar otomatis (IP, User-Agent, durasi), ringkasan analitik & laporan Top Songs, system audit logs, serta export backup JSON (`/api/system/backup`).
- [x] **Phase 9 — API Keys (`X-API-Key`), RBAC & Full AzuraCast-Style Sidebar Dashboard**: Manajemen API Keys (`GET|POST|DELETE /api/auth/keys`), dukungan autentikasi ganda (`Authorization: Bearer` + `X-API-Key`), dan Admin Dashboard bergaya AzuraCast dengan navigasi sidebar lengkap untuk seluruh modul.
- [x] **Phase 10 — Audio DSP (ReplayGain & `master_me`), Custom Liquidsoap, Live Recording Archive, On-Demand & Public Schedule**: Toggle ReplayGain & broadcast limiter `master_me`, injeksi custom `.liq` (top/bottom), arsip rekaman Live DJ (`output.file` + `live_recordings`), katalog On-Demand (`/public/:shortcode/ondemand`), dan halaman jadwal mingguan (`/public/:shortcode/schedule`).
- [x] **Phase 11 — Web DJ (Browser-Based Live Broadcasting Studio)**: Studio siaran langsung berbasis browser (`/public/:shortcode/dj`) dengan Web Audio API (2-Deck + Crossfader + Mic + VU Meter) yang mengirim stream audio & live metadata lewat WebSocket (`/ws/dj/:shortcode`) dengan autentikasi DJ PostgreSQL dan auto-recording.
- [x] **Phase 12 — Prometheus `/metrics`, Listener Reactions (👍/👎) & System Backup Restore**: Exporter metrik Prometheus siap Grafana (`/metrics`), voting reaksi pendengar & laporan Best/Worst Performing Songs (`/api/stations/:shortcode/reactions` & `/analytics/reactions`), serta restore konfigurasi sistem dari backup JSON (`POST /api/system/restore`).
- [x] **Phase 13 — Production Infrastructure & UI Completion**: Graceful shutdown (`SIGTERM`/`SIGINT`) menghentikan semua Liquidsoap & Native engine, sinkronisasi `engine.start()` dengan konfigurasi PostgreSQL penuh, panel UI lengkap (DSP/Custom `.liq`, Live Recordings, Song Reactions, Backup Restore), reverse proxy **Caddy Auto-HTTPS** (`docker compose --profile https up -d`), lisensi MIT selaras, & job CI PostgreSQL migrations.
- [x] **Phase 14 — AzuraCast Drop-in Compatibility Layer (untuk `app-web3radio`)**: Resolusi ID numerik (`1`) & shortcode, seluruh endpoint `/api/station/:id/*` (`files` paginasi & base64 upload, `requests`, `request/:song_id`, `queue`, `listeners`, `history`, `backend/{skip,restart,autodj,metadata}`), `/listen/:shortcode/:mount`, serta WebSocket relay (`/ws/relay`, `/stream-relay`) & `/stream-relay/metadata`.
- [x] **Phase 16 — Browser Device/System Audio Capture & Real-Time FFmpeg Transcoder**: Capture audio sistem/tab (`getDisplayMedia`), pemilih input audio device (`enumerateDevices` — Mic/USB Mixer/Virtual Audio Cable), serta transcoding real-time WebM/Opus → MP3/AAC/OGG otomatis di sisi server (`webdj.rs` + `ffmpeg` di Docker).
- [x] **Phase 17A — Browser Video Studio & Multi-RTMP Simulcast (YouTube / TikTok / Twitch / HLS)**: Studio siaran video+audio langsung di browser (`/public/:shortcode/dj`) dengan kompositor `<canvas>` (Webcam + Screen Share + PiP + 9:16 Portrait TikTok + overlay *LIVE* & *Now Playing*), manajemen target RTMP PostgreSQL (`/api/stations/:shortcode/rtmp-targets` + Admin Dashboard), serta pipeline FFmpeg single-ingest yang memecah stream secara simultan ke **Radio Audio Mount** + **YouTube/TikTok RTMP** + **Live Video HLS** (`/hls/:shortcode/video.m3u8`).
- [x] **Phase 17B — 24/7 Visual AutoDJ (Mode "Lofi Girl")**: Streaming video 24/7 otomatis dari audio mount stasiun ke YouTube/TikTok/HLS dengan upload background loop (`.mp4`/`.webm`/`.gif`/`.png`/`.jpg`) atau kanvas neon bawaan, audio waveform visualizer real-time (`showwaves`), serta teks *Now Playing* yang otomatis ter-update saat lagu berganti (`nowplaying.txt` reload + kontrol di Admin Dashboard).
- [x] **Phase 17C — OBS / External RTMP Ingest Server**: Menerima siaran RTMP langsung dari **OBS Studio, Streamlabs, PRISM Live, atau Larix Broadcaster** (`rtmp://<host>:1935/live/<stream_key>`), lalu memecahnya secara real-time ke **Radio Audio Mount** + **Multi-RTMP (YouTube zero-copy / TikTok 9:16 crop)** + **Video HLS** (`/hls/:shortcode/video.m3u8`) dengan fitur *Auto Re-Arm* dan panel kontrol di Admin Dashboard.
- [x] **Phase 18A — Hybrid Tipping / Sawer System (Web3 + QRIS/Saweria, 5% Platform Fee) & Indie Artist Whitelist**: Sistem tip 2 format (**Penyiar/DJ** dan **Artist Indie** khusus lagu whitelisted `is_independent = true`), split otomatis **95% penerima / 5% platform fee**, webhook Saweria (`/api/stations/:shortcode/tips/webhook/saweria`), SSE real-time (`/api/stations/:shortcode/tips/sse`), **OBS/Video Alert Overlay transparan** (`/public/:shortcode/alerts?tts=1`), Earnings Ledger, & Top Supporters Leaderboard.
- [x] **Phase 18B — Verifikasi Pembayaran Nyata (Web3 RPC + Midtrans Dynamic QRIS) & Integrasi `app-web3radio`**: Verifikasi on-chain EVM (`eth_getTransactionReceipt`) & Solana (`getSignatureStatuses`), anti-replay guard `tx_reference`, checkout QRIS dinamis Midtrans Core API (`POST /api/stations/:shortcode/tips/qris/checkout`) + verifikasi signature SHA-512 (`POST /api/stations/:shortcode/tips/webhook/midtrans`), serta komponen **Hybrid TipModal** terintegrasi di dashboard `app-web3radio`.
- [x] **Phase 18C — Payout Settlement & Top Supporters Leaderboard (Tanpa TTS)**: Antrean settlement batch (`station_tip_payouts`, `GET /tips/payouts/pending`, `POST /tips/payouts/settle`, `GET /tips/payouts`), export pembukuan **CSV Ledger** (`GET /api/stations/:shortcode/tips/ledger.csv`), serta widget real-time **Top Supporters Leaderboard** (SSE) di `app-web3radio`.
