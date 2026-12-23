# RustCast

**RustCast** adalah alternatif ringan dan modern untuk [AzuraCast](https://github.com/azuracast/azuracast) yang dibangun dengan **Rust** + **Liquidsoap** (Opsi 2: Rust menggantikan Nginx, PHP-FPM/Slim/Doctrine, MariaDB, Redis, Centrifugo, SFTPGo, dan Icecast2; sementara Liquidsoap fokus menangani AutoDJ & audio DSP).

## Kenapa RustCast?

| Aspek | AzuraCast | RustCast (Rust Core + Liquidsoap) |
| :--- | :--- | :--- |
| **Stack** | Nginx + PHP + MariaDB + Redis + Centrifugo + SFTPGo + Liquidsoap + Icecast2 | **Single binary Rust** (`axum` + `tokio`) + **Liquidsoap** |
| **Estimasi RAM (1 stasiun)** | ~1.2 – 2.5 GB (min 2 GB) | **~120 – 250 MB** (atau ~15 – 40 MB tanpa Liquidsoap) |
| **Real-time NowPlaying** | Centrifugo (service terpisah) | Built-in **SSE** (`/api/nowplaying/sse`) |
| **Streaming Server** | Icecast2 terpisah | Built-in **HTTP/ICY** ingest (`PUT`) & listener fan-out (`GET`) |

Lihat analisis lengkap arsitektur di [docs/architecture.md](docs/architecture.md).

## Struktur Workspace

```text
RustCast/
├── Cargo.toml
├── rust-toolchain.toml        # Menggunakan Rust stable
├── docs/
│   └── architecture.md        # Studi AzuraCast & desain arsitektur RustCast
└── crates/
    ├── rustcast-core/         # Model domain (StationConfig, AudioFormat, NowPlaying, EngineStatus)
    ├── rustcast-autodj/       # Pluggable AudioEngine trait + Liquidsoap 2.x generator & process manager
    ├── rustcast-stream/       # Zero-copy MountHub fan-out & ICY metadata interleaver
    └── rustcast-server/       # Axum HTTP API, SSE NowPlaying, Web Player UI, & Icecast-compatible mount
```

## Menjalankan RustCast (Phase 1 MVP)

```bash
# Jalankan unit & integration tests
cargo test

# Jalankan server RustCast di http://127.0.0.1:8000
cargo run -p rustcast-server
```

Buka `http://127.0.0.1:8000` di browser untuk melihat Web Player, status live via SSE, preview skrip `radio.liq`, serta kontrol Start/Stop/Skip Liquidsoap.

### Konfigurasi Environment (Opsional)
- `RUSTCAST_BIND` (default: `0.0.0.0:8000`)
- `RUSTCAST_MEDIA_DIR` (default: `media/rustcast`)
- `RUSTCAST_SOURCE_PASSWORD` (default: `rustcast-source-secret`)
- `RUSTCAST_LIQUIDSOAP_BIN` (default: `liquidsoap`)
- `RUSTCAST_AUTO_START` (`true` / `1` untuk auto-start Liquidsoap saat server jalan)

### Endpoint Utama Phase 1
- `GET /` — Embedded HTML5 Web Player & Station Control Panel
- `GET /radio.mp3` — Audio stream untuk pendengar (mendukung header `Icy-MetaData: 1`)
- `PUT /radio.mp3` — Icecast-compatible source ingest (HTTP Basic Auth, dipakai oleh Liquidsoap `output.icecast`)
- `GET /api/nowplaying` — JSON NowPlaying semua stasiun
- `GET /api/nowplaying/sse` — Real-time Server-Sent Events NowPlaying
- `GET /api/stations` — Daftar stasiun & status engine Liquidsoap
- `GET /api/stations/:shortcode/liquidsoap/script` — Lihat skrip `radio.liq` hasil generate
- `POST /api/stations/:shortcode/liquidsoap/{start,stop,skip}` — Kontrol proses Liquidsoap
- `POST /api/internal/metadata` — Webhook metadata dari Liquidsoap `radio.on_metadata`
- `GET /admin/metadata` — Endpoint kompatibel Icecast2 (`?mount=/radio.mp3&song=...`)

## Roadmap

- [x] **Phase 1 — Core Streaming, SSE & Liquidsoap Engine**: Pluggable `AudioEngine` trait, generator `radio.liq` + process manager + telnet skip, HTTP/ICY ingest & zero-copy fan-out, API NowPlaying + SSE, Web Player UI.
- [ ] **Phase 2 — Persistence & Media Library**: `sqlx` (SQLite/PostgreSQL), multi-station CRUD, upload & scan metadata audio (`lofty`), playlist terjadwal.
- [ ] **Phase 3 — Auth, DJ Accounts & Webhooks**: Login admin/DJ, manajemen akun Live DJ Harbor, webhook Discord/Slack, riwayat lagu.
- [ ] **Phase 4 — Native Rust Passthrough/Mixer Engine (Opsional)**: Backend `AudioEngine` kedua berbasis Rust murni untuk VPS ultra-kecil tanpa Liquidsoap.
