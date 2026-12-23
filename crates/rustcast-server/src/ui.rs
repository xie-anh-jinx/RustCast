//! Embedded lightweight HTML5 Web Player and Station Control Panel.

pub const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>RustCast — Lightweight Web Radio</title>
  <style>
    :root {
      --bg: #0f172a;
      --card: #1e293b;
      --border: #334155;
      --text: #f8fafc;
      --muted: #94a3b8;
      --accent: #f97316;
      --green: #22c55e;
      --red: #ef4444;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: var(--bg);
      color: var(--text);
      padding: 2rem 1rem;
    }
    .container { max-width: 820px; margin: 0 auto; }
    header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 1.5rem; }
    h1 { margin: 0; font-size: 1.6rem; color: var(--accent); }
    .badge {
      display: inline-block; padding: 0.2rem 0.6rem; border-radius: 999px;
      font-size: 0.78rem; font-weight: 600; background: #334155; color: var(--text);
    }
    .badge.online { background: rgba(34, 197, 94, 0.2); color: var(--green); }
    .badge.offline { background: rgba(239, 68, 68, 0.2); color: var(--red); }
    .card {
      background: var(--card); border: 1px solid var(--border);
      border-radius: 12px; padding: 1.25rem; margin-bottom: 1rem;
    }
    .row { display: flex; gap: 0.75rem; flex-wrap: wrap; align-items: center; }
    .between { justify-content: space-between; }
    .muted { color: var(--muted); font-size: 0.9rem; }
    .now-playing { font-size: 1.25rem; font-weight: 700; margin: 0.5rem 0; }
    audio { width: 100%; margin: 0.75rem 0; }
    button {
      background: #334155; color: var(--text); border: 1px solid #475569;
      padding: 0.5rem 0.9rem; border-radius: 8px; cursor: pointer; font-weight: 600;
    }
    button:hover { background: #475569; }
    button.primary { background: var(--accent); border-color: var(--accent); color: #0f172a; }
    pre {
      background: #020617; border: 1px solid var(--border); border-radius: 8px;
      padding: 1rem; overflow-x: auto; font-size: 0.82rem; color: #e2e8f0;
      display: none;
    }
    #toast { margin-top: 0.75rem; font-size: 0.85rem; color: var(--muted); }
  </style>
</head>
<body>
  <div class="container">
    <header>
      <h1>RustCast</h1>
      <span class="badge">Rust Core + Liquidsoap</span>
    </header>

    <div class="card">
      <div class="row between">
        <div>
          <strong id="station-name">Loading station...</strong>
          <div class="muted" id="station-mount">/radio.mp3</div>
        </div>
        <div class="row">
          <span id="stream-status" class="badge offline">Offline</span>
          <span id="listeners" class="badge">0 listeners</span>
        </div>
      </div>

      <div class="now-playing" id="now-playing">Waiting for metadata...</div>
      <audio id="player" controls preload="none" src="/radio.mp3"></audio>

      <div class="row">
        <button class="primary" onclick="controlEngine('start')">Start Liquidsoap</button>
        <button onclick="controlEngine('stop')">Stop Liquidsoap</button>
        <button onclick="controlEngine('skip')">Skip Track</button>
        <button onclick="toggleScript()">View radio.liq</button>
      </div>
      <div id="toast"></div>
      <pre id="liq-script"></pre>
    </div>
  </div>

  <script>
    let currentShortcode = 'rustcast';

    function renderNowPlaying(np) {
      currentShortcode = np.shortcode;
      document.getElementById('station-name').textContent = np.station_name;
      document.getElementById('station-mount').textContent = np.mount_path;
      document.getElementById('now-playing').textContent = np.stream_title || np.station_name;
      document.getElementById('listeners').textContent = `${np.listener_count} listener${np.listener_count === 1 ? '' : 's'}`;
      const st = document.getElementById('stream-status');
      st.textContent = np.is_online ? (np.is_live ? 'Live DJ' : 'Online (AutoDJ)') : 'Offline';
      st.className = 'badge ' + (np.is_online ? 'online' : 'offline');
    }

    async function loadInitial() {
      const res = await fetch('/api/nowplaying');
      const list = await res.json();
      if (list.length > 0) renderNowPlaying(list[0]);
    }

    function connectSSE() {
      const es = new EventSource('/api/nowplaying/sse');
      es.onmessage = (ev) => {
        try { renderNowPlaying(JSON.parse(ev.data)); } catch (_) {}
      };
    }

    async function controlEngine(action) {
      const toast = document.getElementById('toast');
      toast.textContent = `Running ${action}...`;
      const res = await fetch(`/api/stations/${currentShortcode}/liquidsoap/${action}`, { method: 'POST' });
      const data = await res.json();
      toast.textContent = data.message || JSON.stringify(data);
    }

    async function toggleScript() {
      const pre = document.getElementById('liq-script');
      if (pre.style.display === 'block') {
        pre.style.display = 'none';
        return;
      }
      const res = await fetch(`/api/stations/${currentShortcode}/liquidsoap/script`);
      pre.textContent = await res.text();
      pre.style.display = 'block';
    }

    loadInitial();
    connectSSE();
  </script>
</body>
</html>
"#;
