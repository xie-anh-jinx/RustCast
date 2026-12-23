-- RustCast Phase 6: Advanced Playlist Scheduling, Multi-Mount Points, and Remote Relays

ALTER TABLE playlists
    ADD COLUMN IF NOT EXISTS playlist_type        TEXT NOT NULL DEFAULT 'default',
    ADD COLUMN IF NOT EXISTS play_per_songs       INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS play_per_minutes     INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS play_per_hour_minute INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS schedule_start_time  TEXT,
    ADD COLUMN IF NOT EXISTS schedule_end_time    TEXT,
    ADD COLUMN IF NOT EXISTS schedule_days        TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS is_jingle            BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE IF NOT EXISTS station_mounts (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    mount_path   TEXT NOT NULL UNIQUE,
    format       TEXT NOT NULL DEFAULT 'mp3',
    bitrate_kbps INTEGER NOT NULL DEFAULT 128,
    is_default   BOOLEAN NOT NULL DEFAULT FALSE,
    is_public    BOOLEAN NOT NULL DEFAULT TRUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_station_mounts_station_id ON station_mounts(station_id);

CREATE TABLE IF NOT EXISTS remote_relays (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    protocol     TEXT NOT NULL DEFAULT 'icecast',
    host         TEXT NOT NULL,
    port         INTEGER NOT NULL DEFAULT 8000,
    mount        TEXT NOT NULL DEFAULT '/stream',
    password     TEXT NOT NULL,
    format       TEXT NOT NULL DEFAULT 'mp3',
    bitrate_kbps INTEGER NOT NULL DEFAULT 128,
    is_enabled   BOOLEAN NOT NULL DEFAULT TRUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_remote_relays_station_id ON remote_relays(station_id);
