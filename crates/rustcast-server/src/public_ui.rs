//! AzuraCast-style Public Station Page, Embeddable Player Widget, and M3U/PLS playlist generators.

use rustcast_core::{Playlist, StationConfig};

/// Renders a standard `#EXTM3U` stream playlist for external players (VLC, Winamp, Foobar2000).
pub fn render_stream_m3u(station: &StationConfig, stream_url: &str) -> String {
    format!(
        "#EXTM3U\n#EXTINF:-1,{} ({} kbps)\n{}\n",
        station.name, station.bitrate_kbps, stream_url
    )
}

/// Renders a standard `.pls` stream playlist for external players.
pub fn render_stream_pls(station: &StationConfig, stream_url: &str) -> String {
    format!(
        "[playlist]\nNumberOfEntries=1\nFile1={}\nTitle1={}\nLength1=-1\nVersion=2\n",
        stream_url, station.name
    )
}

/// Renders the dedicated AzuraCast-style Public Station Page (`/public/:shortcode`).
pub fn render_public_station_page(station: &StationConfig) -> String {
    let name = escape_html(&station.name);
    let desc = escape_html(&station.description);
    let shortcode = escape_html(&station.shortcode);
    let mount = escape_html(&station.mount_path);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — RustCast Public Radio</title>
  <style>
    :root {{
      --bg: #0b1120; --card: #111827; --border: #1f2937;
      --text: #f9fafb; --muted: #9ca3af; --accent: #f97316; --green: #22c55e;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: radial-gradient(circle at top, #1e293b 0%, var(--bg) 55%);
      color: var(--text); padding: 2rem 1rem 4rem;
    }}
    .wrap {{ max-width: 880px; margin: 0 auto; }}
    .card {{
      background: var(--card); border: 1px solid var(--border);
      border-radius: 16px; padding: 1.4rem; margin-bottom: 1.2rem;
    }}
    .hero {{ display: flex; gap: 1.25rem; align-items: center; flex-wrap: wrap; }}
    .art {{
      width: 112px; height: 112px; border-radius: 14px; object-fit: cover;
      border: 1px solid var(--border); background: #0f172a;
    }}
    .badge {{
      display: inline-block; padding: 0.2rem 0.65rem; border-radius: 999px;
      font-size: 0.78rem; font-weight: 600; background: #1f2937; color: var(--text);
    }}
    .badge.live {{ background: rgba(34,197,94,0.2); color: var(--green); }}
    h1 {{ margin: 0; font-size: 1.5rem; }}
    h2 {{ margin: 0 0 0.75rem; font-size: 1.05rem; }}
    .muted {{ color: var(--muted); font-size: 0.9rem; }}
    .song {{ font-size: 1.3rem; font-weight: 700; margin: 0.4rem 0; color: var(--accent); }}
    audio {{ width: 100%; margin: 1rem 0 0.5rem; }}
    .row {{ display: flex; gap: 0.6rem; flex-wrap: wrap; align-items: center; }}
    a.btn, button {{
      background: #1f2937; color: var(--text); border: 1px solid #374151;
      padding: 0.45rem 0.85rem; border-radius: 8px; text-decoration: none;
      cursor: pointer; font-size: 0.86rem; font-weight: 600;
    }}
    button.primary {{ background: var(--accent); border-color: var(--accent); color: #0b1120; }}
    input[type="text"] {{
      background: #0b1120; color: var(--text); border: 1px solid #374151;
      padding: 0.45rem 0.75rem; border-radius: 8px; flex: 1; min-width: 200px;
    }}
    table {{ width: 100%; border-collapse: collapse; margin-top: 0.75rem; font-size: 0.88rem; }}
    th, td {{ text-align: left; padding: 0.5rem 0.4rem; border-bottom: 1px solid var(--border); }}
    th {{ color: var(--muted); }}
    #msg {{ margin-top: 0.6rem; font-size: 0.86rem; color: var(--accent); min-height: 1.2rem; }}
    code {{ background: #020617; padding: 0.25rem 0.45rem; border-radius: 6px; font-size: 0.8rem; }}
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <div class="hero">
        <img class="art" id="cover" src="/api/stations/{shortcode}/art/0" alt="Album Art" />
        <div style="flex:1">
          <div class="row">
            <h1>{name}</h1>
            <span class="badge" id="status-badge">Connecting...</span>
            <span class="badge" id="listener-badge">0 listeners</span>
          </div>
          <div class="muted">{desc}</div>
          <div class="song" id="np-title">Loading stream metadata...</div>
        </div>
      </div>

      <audio controls preload="none" src="{mount}"></audio>

      <div class="row" style="margin-top:0.5rem">
        <a class="btn" href="/public/{shortcode}/playlist.m3u">Download .M3U</a>
        <a class="btn" href="/public/{shortcode}/playlist.pls">Download .PLS</a>
        <a class="btn" href="/public/{shortcode}/schedule">Weekly Schedule</a>
        <button onclick="reactSong('like')">&#128077; Like</button>
        <button onclick="reactSong('dislike')">&#128078; Dislike</button>
        <a class="btn" href="/public/{shortcode}/embed" target="_blank">Open Embed Widget</a>
        <a class="btn" href="/api/nowplaying/azura/{shortcode}" target="_blank">NowPlaying JSON</a>
      </div>
    </div>

    <div class="card">
      <h2>Request a Song</h2>
      <div class="row">
        <input type="text" id="req-search" placeholder="Search artist or title..." oninput="loadRequests()" />
      </div>
      <div id="msg"></div>
      <table>
        <thead><tr><th>Artist</th><th>Title</th><th>Action</th></tr></thead>
        <tbody id="req-rows"><tr><td colspan="3" class="muted">Loading catalog...</td></tr></tbody>
      </table>
    </div>

    <div class="card">
      <h2>Recently Played</h2>
      <table>
        <thead><tr><th>Track</th><th>Mode</th></tr></thead>
        <tbody id="hist-rows"><tr><td colspan="2" class="muted">No history yet.</td></tr></tbody>
      </table>
    </div>
  </div>

  <script>
    const shortcode = "{shortcode}";

    function renderNP(np) {{
      document.getElementById('np-title').textContent = np.stream_title || np.station_name;
      document.getElementById('listener-badge').textContent = `${{np.listener_count}} listener${{np.listener_count === 1 ? '' : 's'}}`;
      const st = document.getElementById('status-badge');
      st.textContent = np.is_online ? (np.is_live ? 'LIVE DJ' : 'AutoDJ Online') : 'Offline';
      st.className = 'badge' + (np.is_online ? ' live' : '');
    }}

    const es = new EventSource(`/api/nowplaying/sse?station=${{encodeURIComponent(shortcode)}}`);
    es.onmessage = (ev) => {{
      try {{ renderNP(JSON.parse(ev.data)); loadHistory(); }} catch (_) {{}}
    }};

    async function loadRequests() {{
      const q = document.getElementById('req-search').value.trim();
      const url = `/api/stations/${{shortcode}}/requests` + (q ? `?q=${{encodeURIComponent(q)}}` : '');
      const res = await fetch(url);
      const tracks = await res.json();
      const tbody = document.getElementById('req-rows');
      if (!tracks.length) {{
        tbody.innerHTML = '<tr><td colspan="3" class="muted">No requestable songs found.</td></tr>';
        return;
      }}
      tbody.innerHTML = tracks.map((t) =>
        `<tr><td>${{t.artist}}</td><td>${{t.title}}</td><td><button class="primary" onclick="submitRequest(${{t.id}})">Request</button></td></tr>`
      ).join('');
    }}

    async function submitRequest(trackId) {{
      const msg = document.getElementById('msg');
      msg.textContent = 'Submitting request...';
      const res = await fetch(`/api/stations/${{shortcode}}/requests/${{trackId}}`, {{ method: 'POST' }});
      const data = await res.json();
      msg.textContent = data.message || data.error || 'Done';
    }}

    async function reactSong(reaction) {{
      const msg = document.getElementById('msg');
      const res = await fetch(`/api/stations/${{shortcode}}/reactions`, {{
        method: 'POST',
        headers: {{ 'Content-Type': 'application/json' }},
        body: JSON.stringify({{ reaction }}),
      }});
      const data = await res.json();
      msg.textContent = data.message || data.error || 'Thanks for voting!';
    }}

    async function loadHistory() {{
      const res = await fetch(`/api/stations/${{shortcode}}/history?limit=10`);
      const list = await res.json();
      const tbody = document.getElementById('hist-rows');
      if (!list.length) {{
        tbody.innerHTML = '<tr><td colspan="2" class="muted">No history yet.</td></tr>';
        return;
      }}
      tbody.innerHTML = list.map((h) =>
        `<tr><td>${{h.stream_title}}</td><td class="muted">${{h.is_live ? 'Live DJ' : 'AutoDJ'}}</td></tr>`
      ).join('');
    }}

    loadRequests();
    loadHistory();
  </script>
</body>
</html>
"#
    )
}

/// Renders the compact iframe-ready Embeddable Player Widget (`/public/:shortcode/embed`).
pub fn render_embed_player_page(station: &StationConfig) -> String {
    let name = escape_html(&station.name);
    let shortcode = escape_html(&station.shortcode);
    let mount = escape_html(&station.mount_path);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — Embed Player</title>
  <style>
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: #0f172a; color: #f8fafc; padding: 0.75rem;
    }}
    .box {{
      display: flex; align-items: center; gap: 0.75rem;
      background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 0.75rem;
    }}
    img {{ width: 56px; height: 56px; border-radius: 8px; object-fit: cover; }}
    .meta {{ flex: 1; min-width: 0; }}
    .title {{ font-weight: 700; font-size: 0.95rem; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: #f97316; }}
    .sub {{ font-size: 0.8rem; color: #94a3b8; }}
    audio {{ width: 100%; height: 34px; margin-top: 0.4rem; }}
  </style>
</head>
<body>
  <div class="box">
    <img src="/api/stations/{shortcode}/art/0" alt="Art" />
    <div class="meta">
      <div class="title" id="np-title">{name}</div>
      <div class="sub" id="np-sub">Connecting...</div>
      <audio controls preload="none" src="{mount}"></audio>
    </div>
  </div>
  <script>
    const es = new EventSource('/api/nowplaying/sse?station={shortcode}');
    es.onmessage = (ev) => {{
      try {{
        const np = JSON.parse(ev.data);
        document.getElementById('np-title').textContent = np.stream_title || np.station_name;
        document.getElementById('np-sub').textContent = `${{np.station_name}} • ${{np.listener_count}} listeners`;
      }} catch (_) {{}}
    }};
  </script>
</body>
</html>
"#
    )
}

fn day_name(d: u8) -> &'static str {
    match d {
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        6 => "Sat",
        7 => "Sun",
        _ => "Daily",
    }
}

/// Renders the AzuraCast-style Public Weekly Schedule Page (`/public/:shortcode/schedule`).
pub fn render_public_schedule_page(station: &StationConfig, playlists: &[Playlist]) -> String {
    let name = escape_html(&station.name);
    let shortcode = escape_html(&station.shortcode);

    let mut rows = String::new();
    for pl in playlists.iter().filter(|p| p.is_enabled) {
        let days = if pl.schedule_days.is_empty() {
            "Every day".to_string()
        } else {
            pl.schedule_days
                .iter()
                .map(|&d| day_name(d))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let window = match (
            pl.schedule_start_time.as_deref(),
            pl.schedule_end_time.as_deref(),
        ) {
            (Some(s), Some(e)) if !s.is_empty() && !e.is_empty() => format!("{s} - {e}"),
            _ => "24/7 Rotation".to_string(),
        };
        rows.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&pl.name),
            pl.playlist_type.as_str(),
            escape_html(&days),
            escape_html(&window),
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"4\" class=\"muted\">24/7 AutoDJ Rotation (no scheduled shows yet).</td></tr>");
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — Broadcast Schedule</title>
  <style>
    body {{
      margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: #0b1120; color: #f8fafc; padding: 2rem 1rem;
    }}
    .wrap {{ max-width: 820px; margin: 0 auto; }}
    .card {{ background: #111827; border: 1px solid #1f2937; border-radius: 14px; padding: 1.4rem; }}
    h1 {{ margin: 0 0 0.4rem; color: #f97316; font-size: 1.45rem; }}
    .muted {{ color: #9ca3af; font-size: 0.9rem; }}
    table {{ width: 100%; border-collapse: collapse; margin-top: 1rem; font-size: 0.9rem; }}
    th, td {{ text-align: left; padding: 0.6rem 0.5rem; border-bottom: 1px solid #1f2937; }}
    th {{ color: #9ca3af; }}
    a {{ color: #f97316; text-decoration: none; }}
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <h1>{name} — Weekly Schedule</h1>
      <div class="muted"><a href="/public/{shortcode}">&larr; Back to Public Radio Player</a></div>
      <table>
        <thead><tr><th>Show / Playlist</th><th>Type</th><th>Days</th><th>Hours</th></tr></thead>
        <tbody>{rows}</tbody>
      </table>
    </div>
  </div>
</body>
</html>
"#
    )
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_m3u_and_pls_stream_playlists() {
        let station = StationConfig::default_station();
        let m3u = render_stream_m3u(&station, "http://127.0.0.1:8000/radio.mp3");
        assert!(m3u.starts_with("#EXTM3U"));
        assert!(m3u.contains("http://127.0.0.1:8000/radio.mp3"));

        let pls = render_stream_pls(&station, "http://127.0.0.1:8000/radio.mp3");
        assert!(pls.starts_with("[playlist]"));
        assert!(pls.contains("File1=http://127.0.0.1:8000/radio.mp3"));
        assert!(pls.contains("NumberOfEntries=1"));
    }
}
