//! Apple Podcasts & Spotify compatible RSS 2.0 + iTunes XML feed generator.

use rustcast_core::{Podcast, PodcastEpisode, StationConfig};

/// Formats duration in seconds as `HH:MM:SS` for `<itunes:duration>`.
fn format_itunes_duration(total_secs: u64) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Renders an RSS 2.0 + iTunes podcast XML feed compatible with Apple Podcasts, Spotify, and Pocket Casts.
pub fn render_podcast_rss(
    station: &StationConfig,
    podcast: &Podcast,
    episodes: &[PodcastEpisode],
    base_url: &str,
) -> String {
    let base = base_url.trim_end_matches('/');
    let sc = escape_xml(&station.shortcode);
    let self_url = format!("{base}/public/{sc}/podcasts/{}/rss", podcast.id);
    let public_url = format!("{base}/public/{sc}");
    let art_url = format!("{base}/api/stations/{sc}/art/0");

    let mut items_xml = String::new();
    for ep in episodes {
        let media_url = format!(
            "{base}/public/{sc}/podcasts/{}/episodes/{}/media",
            podcast.id, ep.id
        );
        let pub_date = ep.published_at.to_rfc2822();
        let dur = format_itunes_duration(ep.duration_secs);
        items_xml.push_str(&format!(
            r#"    <item>
      <title>{title}</title>
      <description>{desc}</description>
      <guid isPermaLink="false">rustcast-{sc}-podcast-{pid}-ep-{eid}</guid>
      <pubDate>{pub_date}</pubDate>
      <enclosure url="{media_url}" length="{size}" type="{mime}" />
      <itunes:duration>{dur}</itunes:duration>
    </item>
"#,
            title = escape_xml(&ep.title),
            desc = escape_xml(&ep.description),
            sc = sc,
            pid = podcast.id,
            eid = ep.id,
            pub_date = escape_xml(&pub_date),
            media_url = escape_xml(&media_url),
            size = ep.file_size,
            mime = escape_xml(&ep.mime_type),
            dur = dur,
        ));
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"
     xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"
     xmlns:atom="http://www.w3.org/2005/Atom">
  <channel>
    <title>{title}</title>
    <link>{public_url}</link>
    <atom:link href="{self_url}" rel="self" type="application/rss+xml" />
    <language>{lang}</language>
    <description>{desc}</description>
    <itunes:author>{author}</itunes:author>
    <itunes:owner>
      <itunes:name>{author}</itunes:name>
      <itunes:email>{email}</itunes:email>
    </itunes:owner>
    <itunes:image href="{art_url}" />
    <itunes:category text="{category}" />
    <itunes:explicit>false</itunes:explicit>
{items_xml}  </channel>
</rss>
"#,
        title = escape_xml(&podcast.title),
        public_url = escape_xml(&public_url),
        self_url = escape_xml(&self_url),
        lang = escape_xml(&podcast.language),
        desc = escape_xml(&podcast.description),
        author = escape_xml(&podcast.author),
        email = escape_xml(&podcast.email),
        art_url = escape_xml(&art_url),
        category = escape_xml(&podcast.category),
        items_xml = items_xml,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn renders_valid_itunes_rss_xml() {
        let station = StationConfig::default_station();
        let podcast = Podcast {
            id: 7,
            station_id: 1,
            title: "Rust & Radio".into(),
            description: "Weekly <audio> tech talk".into(),
            author: "DJ Ferris".into(),
            email: "ferris@rustcast.local".into(),
            language: "en".into(),
            category: "Technology".into(),
            is_published: true,
            created_at: Utc::now(),
        };
        let episodes = vec![PodcastEpisode {
            id: 11,
            podcast_id: 7,
            title: "Episode 1: Zero-Copy Streaming".into(),
            description: "Deep dive into tokio & ICY".into(),
            file_path: "media/rustcast/podcasts/7/ep1.mp3".into(),
            file_size: 4_200_000,
            mime_type: "audio/mpeg".into(),
            duration_secs: 3665,
            published_at: Utc::now(),
            created_at: Utc::now(),
        }];

        let xml = render_podcast_rss(&station, &podcast, &episodes, "https://radio.example.com");
        assert!(xml.contains("<title>Rust &amp; Radio</title>"));
        assert!(xml.contains("&lt;audio&gt;"));
        assert!(xml.contains("<itunes:duration>01:01:05</itunes:duration>"));
        assert!(xml.contains(
            "https://radio.example.com/public/rustcast/podcasts/7/episodes/11/media"
        ));
        assert!(xml.contains("length=\"4200000\""));
    }
}
