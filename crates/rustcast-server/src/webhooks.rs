//! Outbound webhook dispatcher for Discord, Slack, and generic JSON endpoints.

use rustcast_core::{NowPlaying, Webhook, WebhookKind};
use serde_json::{json, Value};
use tracing::warn;

/// Formats a webhook JSON payload tailored to Discord, Slack, or generic HTTP consumers.
pub fn build_webhook_payload(kind: WebhookKind, event: &str, np: &NowPlaying) -> Value {
    let summary = match event {
        "live_connect" => format!("🎙️ **{}** is now LIVE!", np.station_name),
        "live_disconnect" => format!("📻 **{}** returned to AutoDJ.", np.station_name),
        _ => format!(
            "🎵 Now playing on **{}**: {}",
            np.station_name, np.stream_title
        ),
    };

    match kind {
        WebhookKind::Discord => json!({
            "content": summary,
            "embeds": [{
                "title": np.stream_title,
                "description": format!("Station: {} ({})", np.station_name, np.mount_path),
                "color": 16347926,
                "fields": [
                    { "name": "Listeners", "value": np.listener_count.to_string(), "inline": true },
                    { "name": "Mode", "value": if np.is_live { "Live DJ" } else { "AutoDJ" }, "inline": true }
                ]
            }]
        }),
        WebhookKind::Slack => json!({
            "text": summary,
            "blocks": [{
                "type": "section",
                "text": {
                    "type": "mrkdwn",
                    "text": format!("{summary}\n*Listeners:* {} | *Mount:* `{}`", np.listener_count, np.mount_path)
                }
            }]
        }),
        WebhookKind::Generic => json!({
            "event": event,
            "now_playing": np
        }),
    }
}

/// Dispatches all matching webhooks asynchronously in the background without blocking audio/API.
pub fn dispatch_webhooks(
    client: reqwest::Client,
    webhooks: Vec<Webhook>,
    event: String,
    now_playing: NowPlaying,
) {
    if webhooks.is_empty() {
        return;
    }

    tokio::spawn(async move {
        for hook in webhooks {
            let body = build_webhook_payload(hook.kind, &event, &now_playing);
            match client.post(&hook.url).json(&body).send().await {
                Ok(resp) if !resp.status().is_success() => {
                    warn!(
                        webhook = %hook.name,
                        status = %resp.status(),
                        "webhook returned non-success status"
                    );
                }
                Err(err) => {
                    warn!(webhook = %hook.name, error = %err, "webhook delivery failed");
                }
                Ok(_) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn builds_discord_slack_and_generic_payloads() {
        let np = NowPlaying {
            station_id: 1,
            shortcode: "rustcast".into(),
            station_name: "RustCast Radio".into(),
            mount_path: "/radio.mp3".into(),
            stream_title: "Daft Punk - Digital Love".into(),
            artist: Some("Daft Punk".into()),
            title: Some("Digital Love".into()),
            listener_count: 12,
            is_live: false,
            is_online: true,
            updated_at: Utc::now(),
        };

        let discord = build_webhook_payload(WebhookKind::Discord, "song_changed", &np);
        assert!(discord["content"]
            .as_str()
            .unwrap()
            .contains("Daft Punk - Digital Love"));
        assert!(discord["embeds"].is_array());

        let slack = build_webhook_payload(WebhookKind::Slack, "live_connect", &np);
        assert!(slack["text"].as_str().unwrap().contains("LIVE"));

        let generic = build_webhook_payload(WebhookKind::Generic, "song_changed", &np);
        assert_eq!(generic["event"], "song_changed");
        assert_eq!(generic["now_playing"]["listener_count"], 12);
    }
}
