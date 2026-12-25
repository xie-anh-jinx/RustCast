-- Phase 17A: Video Live Streaming & Multi-RTMP Simulcast Targets (YouTube, TikTok, Twitch, Facebook, Custom)
CREATE TABLE IF NOT EXISTS station_rtmp_targets (
    id BIGSERIAL PRIMARY KEY,
    station_id BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    platform TEXT NOT NULL DEFAULT 'youtube',
    rtmp_url TEXT NOT NULL,
    stream_key TEXT NOT NULL,
    orientation TEXT NOT NULL DEFAULT 'landscape',
    video_bitrate_kbps INTEGER NOT NULL DEFAULT 2500,
    is_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_station_rtmp_targets_station
    ON station_rtmp_targets(station_id);
