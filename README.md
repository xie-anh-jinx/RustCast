# RustCast

**RustCast** adalah alternatif ringan dan modern untuk [AzuraCast](https://github.com/azuracast/azuracast) yang dibangun dengan **Rust** — dirancang sebagai *single-binary* (atau stack minimal) untuk manajemen stasiun radio web, AutoDJ, dan streaming audio real-time.

## Kenapa RustCast?

AzuraCast sangat kaya fitur, namun secara default membutuhkan **minimal 2 GB RAM (rekomendasi 4 GB RAM)** dan **20 GB disk** karena menjalankan banyak service terpisah sekaligus (Nginx, PHP-FPM/Slim/Doctrine, MariaDB, Redis, Centrifugo, SFTPGo, Liquidsoap, dan Icecast).

**RustCast** bertujuan memangkas overhead tersebut secara drastis dengan mengonsolidasikan sebagian besar lapisan kontrol, streaming, real-time metadata, dan scheduling ke dalam satu runtime Rust async (`tokio` + `axum`) dengan SQLite embedded sebagai default:

| Aspek | AzuraCast | Target RustCast |
| :--- | :--- | :--- |
| **Runtime & Deployment** | Multi-service Docker (PHP + Go + OCaml + C + MariaDB + Redis) | Single binary Rust (+ opsional FFmpeg/Liquidsoap) |
| **Estimasi RAM (1 stasiun)** | ~1.2 – 2.5 GB (min 2 GB) | ~15 – 40 MB (passthrough) / ~80 – 150 MB (transcode) |
| **Database Default** | MariaDB + Redis | SQLite (embedded) + in-memory pub/sub (opsional PostgreSQL) |
| **Real-time NowPlaying** | Centrifugo (service terpisah) | Built-in SSE / WebSocket (`tokio::sync::broadcast`) |
| **Streaming Server** | Icecast2 / SHOUTcast | Built-in HTTP/ICY streaming server (zero-copy `Bytes`) |
| **Dukungan Perangkat** | x86_64 (VPS >= 2 GB RAM) | x86_64 & ARM64 (VPS 512 MB / Raspberry Pi) |

Lihat analisis lengkap arsitektur di [docs/architecture.md](docs/architecture.md).

## Struktur Workspace

```text
RustCast/
├── Cargo.toml
├── docs/
│   └── architecture.md        # Studi AzuraCast & desain arsitektur RustCast
└── crates/
    ├── rustcast-core/         # Model domain (Station, Track, Playlist, NowPlaying)
    ├── rustcast-autodj/       # Scheduler playlist, queue, dan playout AutoDJ
    ├── rustcast-stream/       # HTTP/ICY stream mount & encoder metadata ICY
    └── rustcast-server/       # Binary utama: HTTP API, SSE/WS, dan Web UI
```

## Memulai

```bash
cargo test
cargo run -p rustcast-server
```

## Roadmap Awal

- [ ] **Phase 1 — Core Streaming & AutoDJ MVP**: `tokio` + `axum` HTTP/ICY server, baca tag audio (`lofty`), streaming MP3 passthrough dengan `Icy-MetaInt`, API NowPlaying + SSE.
- [ ] **Phase 2 — Persistence & Media Library**: `sqlx` (SQLite/PostgreSQL), manajemen stasiun, upload & scan folder media, playlist terjadwal.
- [ ] **Phase 3 — Live DJ & Audio Pipeline**: Input Icecast/SHOUTcast source (BUTT/Mixxx/OBS), transcoding & crossfade (Symphonia / FFmpeg / opsi Liquidsoap).
- [ ] **Phase 4 — Web Admin Panel & Analytics**: Dashboard modern (embedded static assets), statistik pendengar, webhook, dan multi-station.
