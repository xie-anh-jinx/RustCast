//! Phase 18A: Hybrid Tipping / Sawer Hub (Web3 EVM/Solana + QRIS/Saweria, 5% Platform Fee)
//!
//! Provides:
//! - Real-time per-station SSE broadcast channel for live tip alerts
//! - In-memory fallback ledger (when running without PostgreSQL)
//! - Basic message sanitizer / profanity guard for YouTube & TikTok live overlays
//! - Transparent OBS / Browser Source Alert Overlay (`/public/:shortcode/alerts`)

use rustcast_core::{
    PendingPayoutRow, StationConfig, TipEarningsLedgerRow, TipRecord, TipStatus, TopSupporterRow,
};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;

const MAX_RECENT_TIPS: usize = 100;

/// Real-time broadcast hub + in-memory ring buffer for station tips.
#[derive(Clone, Default)]
pub struct TipHub {
    channels: Arc<RwLock<HashMap<String, broadcast::Sender<TipRecord>>>>,
    recent: Arc<RwLock<HashMap<String, VecDeque<TipRecord>>>>,
    next_ephemeral_id: Arc<std::sync::atomic::AtomicU64>,
}

impl TipHub {
    pub fn new() -> Self {
        Self {
            channels: Arc::new(RwLock::new(HashMap::new())),
            recent: Arc::new(RwLock::new(HashMap::new())),
            next_ephemeral_id: Arc::new(std::sync::atomic::AtomicU64::new(1)),
        }
    }

    pub fn next_id(&self) -> u64 {
        self.next_ephemeral_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn subscribe(&self, shortcode: &str) -> broadcast::Receiver<TipRecord> {
        let mut guard = self.channels.write().expect("tip channels lock poisoned");
        let tx = guard
            .entry(shortcode.to_string())
            .or_insert_with(|| broadcast::channel(64).0);
        tx.subscribe()
    }

    pub fn publish(&self, shortcode: &str, tip: TipRecord) {
        {
            let mut rec = self.recent.write().expect("tip recent lock poisoned");
            let buf = rec.entry(shortcode.to_string()).or_default();
            buf.push_front(tip.clone());
            while buf.len() > MAX_RECENT_TIPS {
                buf.pop_back();
            }
        }
        let guard = self.channels.read().expect("tip channels lock poisoned");
        if let Some(tx) = guard.get(shortcode) {
            let _ = tx.send(tip);
        }
    }

    pub fn list_recent(&self, shortcode: &str, limit: usize) -> Vec<TipRecord> {
        let guard = self.recent.read().expect("tip recent lock poisoned");
        guard
            .get(shortcode)
            .map(|buf| buf.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }

    pub fn has_tx_reference(&self, shortcode: &str, tx_ref: &str) -> bool {
        let guard = self.recent.read().expect("tip recent lock poisoned");
        guard
            .get(shortcode)
            .map(|buf| {
                buf.iter()
                    .any(|t| t.tx_reference.as_deref() == Some(tx_ref))
            })
            .unwrap_or(false)
    }

    pub fn store_pending(&self, shortcode: &str, tip: TipRecord) {
        let mut rec = self.recent.write().expect("tip recent lock poisoned");
        let buf = rec.entry(shortcode.to_string()).or_default();
        buf.push_front(tip);
        while buf.len() > MAX_RECENT_TIPS {
            buf.pop_back();
        }
    }

    pub fn confirm_by_tx_reference(
        &self,
        shortcode: &str,
        tx_ref: &str,
    ) -> Option<TipRecord> {
        let updated = {
            let mut rec = self.recent.write().expect("tip recent lock poisoned");
            let buf = rec.get_mut(shortcode)?;
            let found = buf
                .iter_mut()
                .find(|t| t.tx_reference.as_deref() == Some(tx_ref))?;
            found.status = rustcast_core::TipStatus::Confirmed;
            found.clone()
        };
        let guard = self.channels.read().expect("tip channels lock poisoned");
        if let Some(tx) = guard.get(shortcode) {
            let _ = tx.send(updated.clone());
        }
        Some(updated)
    }

    /// Computes an in-memory earnings ledger when PostgreSQL is not configured.
    pub fn ephemeral_ledger(&self, shortcode: &str) -> Vec<TipEarningsLedgerRow> {
        let tips = self.list_recent(shortcode, MAX_RECENT_TIPS);
        let mut map: HashMap<(String, String, String), TipEarningsLedgerRow> = HashMap::new();
        for t in tips {
            let key = (
                t.target_type.as_str().to_string(),
                t.recipient_name.clone(),
                t.currency.clone(),
            );
            let entry = map.entry(key).or_insert_with(|| TipEarningsLedgerRow {
                target_type: t.target_type,
                recipient_name: t.recipient_name.clone(),
                currency: t.currency.clone(),
                tip_count: 0,
                gross_total: 0.0,
                platform_fee_total: 0.0,
                net_total: 0.0,
            });
            entry.tip_count += 1;
            entry.gross_total += t.amount_gross;
            entry.platform_fee_total += t.platform_fee_amount;
            entry.net_total += t.recipient_net_amount;
        }
        let mut out: Vec<_> = map.into_values().collect();
        out.sort_by(|a, b| {
            b.gross_total
                .partial_cmp(&a.gross_total)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    /// Computes an in-memory top supporters leaderboard when PostgreSQL is not configured.
    pub fn ephemeral_leaderboard(&self, shortcode: &str, limit: usize) -> Vec<TopSupporterRow> {
        let tips = self.list_recent(shortcode, MAX_RECENT_TIPS);
        let mut map: HashMap<(String, String), TopSupporterRow> = HashMap::new();
        for t in tips {
            let key = (t.sender_name.clone(), t.currency.clone());
            let entry = map.entry(key).or_insert_with(|| TopSupporterRow {
                sender_name: t.sender_name.clone(),
                currency: t.currency.clone(),
                tip_count: 0,
                total_amount: 0.0,
            });
            entry.tip_count += 1;
            entry.total_amount += t.amount_gross;
        }
        let mut out: Vec<_> = map.into_values().collect();
        out.sort_by(|a, b| {
            b.total_amount
                .partial_cmp(&a.total_amount)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out.truncate(limit);
        out
    }

    /// Computes unsettled (confirmed, not yet settled) balances in ephemeral in-memory mode.
    pub fn ephemeral_pending_payouts(&self, shortcode: &str) -> Vec<PendingPayoutRow> {
        let tips = self.list_recent(shortcode, MAX_RECENT_TIPS);
        let mut map: HashMap<(String, String, String), PendingPayoutRow> = HashMap::new();
        for t in tips {
            if t.status != TipStatus::Confirmed {
                continue;
            }
            let key = (
                t.target_type.as_str().to_string(),
                t.recipient_name.clone(),
                t.currency.clone(),
            );
            let entry = map.entry(key).or_insert_with(|| PendingPayoutRow {
                target_type: t.target_type,
                recipient_name: t.recipient_name.clone(),
                recipient_wallet: t.recipient_wallet.clone(),
                currency: t.currency.clone(),
                tip_count: 0,
                gross_total: 0.0,
                platform_fee_total: 0.0,
                net_payout_total: 0.0,
            });
            entry.tip_count += 1;
            entry.gross_total += t.amount_gross;
            entry.platform_fee_total += t.platform_fee_amount;
            entry.net_payout_total += t.recipient_net_amount;
        }
        let mut out: Vec<_> = map.into_values().collect();
        out.sort_by(|a, b| {
            b.net_payout_total
                .partial_cmp(&a.net_payout_total)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }
}

/// Renders the Tip Earnings Ledger as an RFC 4180 CSV spreadsheet for accounting/payouts.
pub fn render_tip_ledger_csv(rows: &[TipEarningsLedgerRow]) -> String {
    let mut out = String::from(
        "target_type,recipient_name,currency,tip_count,gross_total,platform_fee_5pct,net_payout_95pct\n",
    );
    for r in rows {
        let escaped_name = r.recipient_name.replace('"', "\"\"");
        out.push_str(&format!(
            "{},\"{}\",{},{},{:.6},{:.6},{:.6}\n",
            r.target_type.as_str(),
            escaped_name,
            r.currency,
            r.tip_count,
            r.gross_total,
            r.platform_fee_total,
            r.net_total
        ));
    }
    out
}

/// Sanitizes listener tip messages for safe display on YouTube/TikTok live overlays.
pub fn sanitize_tip_message(raw: &str) -> String {
    let trimmed: String = raw
        .replace(['\r', '\n'], " ")
        .trim()
        .chars()
        .take(200)
        .collect();
    // Lightweight profanity mask for public broadcasts
    let banned = ["anjing", "bangsat", "kontol", "memek", "fuck", "bitch"];
    let mut cleaned = trimmed;
    for word in banned {
        let lower = cleaned.to_ascii_lowercase();
        if lower.contains(word) {
            let stars = "*".repeat(word.len());
            // Case-insensitive replacement
            let mut result = String::with_capacity(cleaned.len());
            let mut rest = cleaned.as_str();
            while let Some(idx) = rest.to_ascii_lowercase().find(word) {
                result.push_str(&rest[..idx]);
                result.push_str(&stars);
                rest = &rest[idx + word.len()..];
            }
            result.push_str(rest);
            cleaned = result;
        }
    }
    cleaned
}

/// Renders a transparent OBS / YouTube / TikTok Live Alert Overlay (`/public/:shortcode/alerts`).
pub fn render_tip_alert_overlay(station: &StationConfig) -> String {
    let shortcode = &station.shortcode;
    let name = station
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — Live Tip Alert Overlay</title>
  <style>
    * {{ box-sizing: border-box; }}
    html, body {{
      margin: 0; padding: 0; width: 100%; height: 100%;
      background: transparent; overflow: hidden;
      font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      display: flex; align-items: flex-start; justify-content: center;
      padding-top: 28px;
    }}
    .alert-box {{
      width: min(560px, 92vw);
      background: linear-gradient(135deg, rgba(24,24,27,0.94), rgba(46,16,101,0.94));
      border: 2px solid #e879f9;
      box-shadow: 0 18px 50px rgba(192,38,211,0.45);
      border-radius: 20px;
      padding: 1.25rem 1.5rem;
      color: #fafafa;
      opacity: 0;
      transform: translateY(-28px) scale(0.95);
      transition: all 360ms cubic-bezier(0.22, 1, 0.36, 1);
      pointer-events: none;
    }}
    .alert-box.show {{
      opacity: 1;
      transform: translateY(0) scale(1);
    }}
    .alert-box.artist {{
      border-color: #34d399;
      box-shadow: 0 18px 50px rgba(16,185,129,0.42);
    }}
    .tag {{
      display: inline-block; padding: 0.22rem 0.7rem; border-radius: 999px;
      font-size: 0.75rem; font-weight: 800; letter-spacing: 0.05em; text-transform: uppercase;
      background: linear-gradient(45deg, #c026d3, #7c3aed); color: #fff; margin-bottom: 0.5rem;
    }}
    .alert-box.artist .tag {{
      background: linear-gradient(45deg, #059669, #10b981);
    }}
    .headline {{ font-size: 1.35rem; font-weight: 900; line-height: 1.25; }}
    .amount {{ color: #f0abfc; }}
    .alert-box.artist .amount {{ color: #6ee7b7; }}
    .msg {{
      margin-top: 0.55rem; font-size: 1.02rem; color: #e4e4e7;
      background: rgba(9,9,11,0.55); border-radius: 12px; padding: 0.6rem 0.85rem;
    }}
    .sub {{ margin-top: 0.45rem; font-size: 0.78rem; color: #a1a1aa; }}
  </style>
</head>
<body>
  <div id="alert-box" class="alert-box">
    <div id="alert-tag" class="tag">LIVE TIP</div>
    <div id="alert-headline" class="headline"></div>
    <div id="alert-msg" class="msg" style="display:none"></div>
    <div id="alert-sub" class="sub"></div>
  </div>

  <script>
    const shortcode = "{shortcode}";
    const queue = [];
    let showing = false;

    function playChime() {{
      try {{
        const ctx = new (window.AudioContext || window.webkitAudioContext)();
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = 'triangle';
        osc.frequency.setValueAtTime(587.33, ctx.currentTime);
        osc.frequency.setValueAtTime(880.0, ctx.currentTime + 0.12);
        gain.gain.setValueAtTime(0.18, ctx.currentTime);
        gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.5);
        osc.connect(gain); gain.connect(ctx.destination);
        osc.start(); osc.stop(ctx.currentTime + 0.52);
      }} catch (_) {{}}
    }}

    function showNext() {{
      if (showing || !queue.length) return;
      showing = true;
      const tip = queue.shift();
      const box = document.getElementById('alert-box');
      const isArtist = tip.target_type === 'artist';
      box.className = 'alert-box' + (isArtist ? ' artist' : '');
      document.getElementById('alert-tag').textContent = isArtist
        ? 'INDIE ARTIST TIP' : 'DJ / HOST TIP';
      const amtText = tip.currency === 'IDR'
        ? `Rp ${{Number(tip.amount_gross).toLocaleString('id-ID')}}`
        : `${{tip.amount_gross}} ${{tip.currency}}`;
      document.getElementById('alert-headline').innerHTML =
        `${{tip.sender_name}} tipped <span class="amount">${{amtText}}</span> to ${{tip.recipient_name}}!`;

      const msgEl = document.getElementById('alert-msg');
      if (tip.message) {{
        msgEl.textContent = `"${{tip.message}}"`;
        msgEl.style.display = 'block';
      }} else {{
        msgEl.style.display = 'none';
      }}
      document.getElementById('alert-sub').textContent =
        `via ${{tip.provider.toUpperCase()}} · 95% to ${{isArtist ? 'Indie Artist' : 'Host'}} (5% platform fee)`;

      requestAnimationFrame(() => box.classList.add('show'));
      playChime();

      setTimeout(() => {{
        box.classList.remove('show');
        setTimeout(() => {{ showing = false; showNext(); }}, 420);
      }}, 6500);
    }}

    const es = new EventSource(`/api/stations/${{shortcode}}/tips/sse`);
    es.onmessage = (ev) => {{
      try {{
        const tip = JSON.parse(ev.data);
        queue.push(tip);
        showNext();
      }} catch (_) {{}}
    }};
  </script>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustcast_core::calculate_tip_split;

    #[test]
    fn calculates_five_percent_platform_fee_split_accurately() {
        let (fee_idr, net_idr) = calculate_tip_split(100_000.0, 500);
        assert_eq!(fee_idr, 5_000.0);
        assert_eq!(net_idr, 95_000.0);

        let (fee_usdc, net_usdc) = calculate_tip_split(10.0, 500);
        assert_eq!(fee_usdc, 0.5);
        assert_eq!(net_usdc, 9.5);
    }

    #[test]
    fn sanitizes_profanity_in_tip_messages() {
        assert_eq!(
            sanitize_tip_message("Keren banget lagunya!"),
            "Keren banget lagunya!"
        );
        assert_eq!(sanitize_tip_message("Dasar ANJING keren"), "Dasar ****** keren");
    }

    #[test]
    fn renders_tip_ledger_csv_with_five_percent_split() {
        let csv = render_tip_ledger_csv(&[TipEarningsLedgerRow {
            target_type: rustcast_core::TipTargetType::Artist,
            recipient_name: "Band Indie \"Senja\"".into(),
            currency: "IDR".into(),
            tip_count: 3,
            gross_total: 100_000.0,
            platform_fee_total: 5_000.0,
            net_total: 95_000.0,
        }]);
        assert!(csv.starts_with("target_type,recipient_name,currency,tip_count"));
        assert!(csv.contains("\"Band Indie \"\"Senja\"\"\""));
        assert!(csv.contains("95000.000000"));
    }
}

