-- RustCast Phase 10: Custom Liquidsoap, Audio DSP (ReplayGain / master_me), Live Recording & On-Demand

ALTER TABLE stations
    ADD COLUMN IF NOT EXISTS enable_replaygain      BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN IF NOT EXISTS enable_master_me       BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS enable_live_recording  BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS enable_on_demand       BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN IF NOT EXISTS custom_liquidsoap_top  TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS custom_liquidsoap_bottom TEXT NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS live_recordings (
    id            BIGSERIAL PRIMARY KEY,
    station_id    BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    dj_username   TEXT NOT NULL DEFAULT '',
    title         TEXT NOT NULL,
    file_path     TEXT NOT NULL,
    file_size     BIGINT NOT NULL DEFAULT 0,
    duration_secs BIGINT NOT NULL DEFAULT 0,
    recorded_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_live_recordings_station_id
    ON live_recordings(station_id, recorded_at DESC);
