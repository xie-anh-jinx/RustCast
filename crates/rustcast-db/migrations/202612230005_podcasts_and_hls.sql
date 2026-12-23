-- RustCast Phase 7: Podcasts & Episodes (RSS 2.0 / iTunes)

CREATE TABLE IF NOT EXISTS podcasts (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    title        TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    author       TEXT NOT NULL DEFAULT '',
    email        TEXT NOT NULL DEFAULT '',
    language     TEXT NOT NULL DEFAULT 'en',
    category     TEXT NOT NULL DEFAULT 'Music',
    is_published BOOLEAN NOT NULL DEFAULT TRUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_podcasts_station_id ON podcasts(station_id);

CREATE TABLE IF NOT EXISTS podcast_episodes (
    id            BIGSERIAL PRIMARY KEY,
    podcast_id    BIGINT NOT NULL REFERENCES podcasts(id) ON DELETE CASCADE,
    title         TEXT NOT NULL,
    description   TEXT NOT NULL DEFAULT '',
    file_path     TEXT NOT NULL,
    file_size     BIGINT NOT NULL DEFAULT 0,
    mime_type     TEXT NOT NULL DEFAULT 'audio/mpeg',
    duration_secs BIGINT NOT NULL DEFAULT 0,
    published_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_podcast_episodes_podcast_id
    ON podcast_episodes(podcast_id, published_at DESC);
