-- RustCast PostgreSQL initial schema (Phase 2)

CREATE TABLE IF NOT EXISTS stations (
    id              BIGSERIAL PRIMARY KEY,
    name            TEXT NOT NULL,
    shortcode       TEXT NOT NULL UNIQUE,
    description     TEXT NOT NULL DEFAULT '',
    mount_path      TEXT NOT NULL UNIQUE,
    format          TEXT NOT NULL DEFAULT 'mp3',
    bitrate_kbps    INTEGER NOT NULL DEFAULT 128,
    media_dir       TEXT NOT NULL,
    source_password TEXT NOT NULL,
    harbor_port     INTEGER NOT NULL,
    harbor_password TEXT NOT NULL,
    telnet_port     INTEGER NOT NULL,
    crossfade_secs  REAL NOT NULL DEFAULT 2.0,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS tracks (
    id            BIGSERIAL PRIMARY KEY,
    station_id    BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    artist        TEXT NOT NULL,
    album         TEXT,
    file_path     TEXT NOT NULL,
    duration_secs BIGINT NOT NULL DEFAULT 0,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (station_id, file_path)
);

CREATE INDEX IF NOT EXISTS idx_tracks_station_id ON tracks(station_id);

CREATE TABLE IF NOT EXISTS playlists (
    id            BIGSERIAL PRIMARY KEY,
    station_id    BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    is_enabled    BOOLEAN NOT NULL DEFAULT TRUE,
    weight        INTEGER NOT NULL DEFAULT 3,
    schedule_cron TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (station_id, name)
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id BIGINT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    BIGINT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (playlist_id, track_id)
);

CREATE TABLE IF NOT EXISTS song_history (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    stream_title TEXT NOT NULL,
    artist       TEXT,
    title        TEXT,
    is_live      BOOLEAN NOT NULL DEFAULT FALSE,
    listeners    INTEGER NOT NULL DEFAULT 0,
    played_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_song_history_station_played
    ON song_history(station_id, played_at DESC);
