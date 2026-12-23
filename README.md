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

## Menjalankan RustCast (Phase 2 — PostgreSQL)

### 1. Jalankan PostgreSQL
```bash
docker compose up -d postgres
```
Atau gunakan instance PostgreSQL Anda sendiri lalu set `DATABASE_URL`.

### 2. Jalankan Test & Server
```bash
cargo test

export DATABASE_URL="postgres://rustcast:rustcast@127.0.0.1:5432/rustcast"
cargo run -p rustcast-server
```
Saat pertama kali berjalan dengan `DATABASE_URL`, RustCast otomatis menjalankan migrasi PostgreSQL (`stations`, `tracks`, `playlists`, `playlist_tracks`, `song_history`) dan membuat stasiun default bila database masih kosong.

Buka `http://127.0.0.1:8000` di browser untuk mengakses Web Player, pemilih multi-stasiun, Media Library (Upload & Scan), serta kontrol Liquidsoap.

### Endpoint Utama
- **UI & Health**: `GET /`, `GET /health`
- **Streaming (Icecast-compatible)**: `GET /:mount` (support `Icy-MetaData: 1`), `PUT /:mount` (Basic Auth)
- **NowPlaying & Real-Time SSE**: `GET /api/nowplaying`, `GET /api/nowplaying/:shortcode`, `GET /api/nowplaying/sse`
- **Multi-Station CRUD**: `GET /api/stations`, `POST /api/stations`, `DELETE /api/stations/:shortcode`
- **Liquidsoap Controls**: `GET /api/stations/:shortcode/liquidsoap/script`, `POST /api/stations/:shortcode/liquidsoap/{start,stop,skip}`
- **Media Library**: `GET /api/stations/:shortcode/media`, `POST /api/stations/:shortcode/media/upload`, `POST /api/stations/:shortcode/media/scan`, `DELETE /api/stations/:shortcode/media/:track_id`
- **Playlists**: `GET|POST /api/stations/:shortcode/playlists`, `GET|POST /api/stations/:shortcode/playlists/:playlist_id/tracks`
- **History & Metadata**: `GET /api/stations/:shortcode/history`, `POST /api/internal/metadata`, `GET /admin/metadata`

## Roadmap

- [x] **Phase 1 — Core Streaming, SSE & Liquidsoap Engine**: Pluggable `AudioEngine` trait, generator `radio.liq` + process manager + telnet skip, HTTP/ICY ingest & zero-copy fan-out, API NowPlaying + SSE, Web Player UI.
- [x] **Phase 2 — PostgreSQL Persistence & Media Library**: `rustcast-db` (`sqlx` + PostgreSQL migrations), multi-station CRUD dinamis, upload & scan metadata audio (`lofty`), playlists, dan `song_history`.
- [ ] **Phase 3 — Auth, DJ Accounts & Webhooks**: Login admin/DJ (JWT/session), manajemen akun Live DJ Harbor di PostgreSQL, webhook Discord/Slack, dan penjadwalan playlist ke Liquidsoap.
- [ ] **Phase 4 — Native Rust Passthrough/Mixer Engine (Opsional)**: Backend `AudioEngine` kedua berbasis Rust murni untuk VPS ultra-kecil tanpa Liquidsoap.
