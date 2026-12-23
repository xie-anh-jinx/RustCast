-- RustCast Phase 12: Listener Song Reactions (Like / Dislike)

CREATE TABLE IF NOT EXISTS song_reactions (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    stream_title TEXT NOT NULL,
    reaction     SMALLINT NOT NULL,
    client_ip    TEXT NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_song_reactions_station_title
    ON song_reactions(station_id, stream_title);
