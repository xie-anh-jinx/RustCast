-- RustCast Phase 5: Listener Song Requests

CREATE TABLE IF NOT EXISTS song_requests (
    id           BIGSERIAL PRIMARY KEY,
    station_id   BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    track_id     BIGINT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    requester_ip TEXT NOT NULL DEFAULT '',
    status       TEXT NOT NULL DEFAULT 'queued',
    requested_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    played_at    TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_song_requests_station_status
    ON song_requests(station_id, status, requested_at ASC);
