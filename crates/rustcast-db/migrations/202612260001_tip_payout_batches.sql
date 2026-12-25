-- Phase 18C: Payout Settlement Batches for DJs & Independent Artists
CREATE TABLE IF NOT EXISTS station_tip_payouts (
    id BIGSERIAL PRIMARY KEY,
    station_id BIGINT NOT NULL REFERENCES stations(id) ON DELETE CASCADE,
    target_type TEXT NOT NULL DEFAULT 'dj',
    recipient_name TEXT NOT NULL,
    recipient_wallet TEXT,
    currency TEXT NOT NULL DEFAULT 'IDR',
    tip_count BIGINT NOT NULL DEFAULT 0,
    gross_total DOUBLE PRECISION NOT NULL DEFAULT 0.0,
    platform_fee_total DOUBLE PRECISION NOT NULL DEFAULT 0.0,
    net_payout_total DOUBLE PRECISION NOT NULL DEFAULT 0.0,
    payout_tx_ref TEXT,
    notes TEXT NOT NULL DEFAULT '',
    settled_by TEXT NOT NULL DEFAULT 'admin',
    settled_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_station_tip_payouts_station
    ON station_tip_payouts(station_id, settled_at DESC);
