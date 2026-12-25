-- Phase 18A: Hybrid Tipping / Sawer System (Web3 + QRIS/Saweria, 5% Platform Fee)
-- Supports 2 formats:
--   1. Host / DJ Tip (`station_djs` payout fields)
--   2. Independent Artist / Track Tip (`tracks.is_independent` whitelist)

ALTER TABLE tracks
    ADD COLUMN IF NOT EXISTS is_independent BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS artist_tipping_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS artist_wallet_address TEXT,
    ADD COLUMN IF NOT EXISTS artist_payout_info TEXT;

ALTER TABLE dj_accounts
    ADD COLUMN IF NOT EXISTS tipping_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN IF NOT EXISTS wallet_address TEXT,
    ADD COLUMN IF NOT EXISTS payout_info TEXT;

CREATE TABLE IF NOT EXISTS station_tips (
    id BIGSERIAL PRIMARY KEY,
    station_id BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    target_type TEXT NOT NULL DEFAULT 'dj',
    dj_id BIGINT REFERENCES dj_accounts(id) ON DELETE SET NULL,
    track_id BIGINT REFERENCES tracks(id) ON DELETE SET NULL,
    recipient_name TEXT NOT NULL,
    recipient_wallet TEXT,
    sender_name TEXT NOT NULL,
    message TEXT NOT NULL DEFAULT '',
    provider TEXT NOT NULL DEFAULT 'qris',
    currency TEXT NOT NULL DEFAULT 'IDR',
    amount_gross DOUBLE PRECISION NOT NULL,
    platform_fee_bps INTEGER NOT NULL DEFAULT 500,
    platform_fee_amount DOUBLE PRECISION NOT NULL,
    recipient_net_amount DOUBLE PRECISION NOT NULL,
    tx_reference TEXT,
    status TEXT NOT NULL DEFAULT 'confirmed',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_station_tips_station_created
    ON station_tips(station_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_station_tips_station_status
    ON station_tips(station_id, status);
