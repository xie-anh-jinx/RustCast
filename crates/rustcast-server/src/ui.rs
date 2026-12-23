//! Embedded lightweight HTML5 Web Player, Multi-Station Manager, and Media Library UI.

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
      padding: 1.5rem 1rem 3rem;
    }
    .container { max-width: 960px; margin: 0 auto; }
    header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 1.25rem; flex-wrap: wrap; gap: 0.75rem; }
    h1 { margin: 0; font-size: 1.6rem; color: var(--accent); }
    h2 { margin: 0 0 0.75rem; font-size: 1.05rem; }
    .badge {
      display: inline-block; padding: 0.2rem 0.65rem; border-radius: 999px;
      font-size: 0.78rem; font-weight: 600; background: #334155; color: var(--text);
    }
    .badge.online { background: rgba(34, 197, 94, 0.2); color: var(--green); }
    .badge.offline { background: rgba(239, 68, 68, 0.2); color: var(--red); }
    .card {
      background: var(--card); border: 1px solid var(--border);
      border-radius: 12px; padding: 1.25rem; margin-bottom: 1rem;
    }
    .row { display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: center; }
    .between { justify-content: space-between; }
    .muted { color: var(--muted); font-size: 0.88rem; }
    .now-playing { font-size: 1.25rem; font-weight: 700; margin: 0.5rem 0; }
    audio { width: 100%; margin: 0.75rem 0; }
    select, input[type="text"], input[type="number"] {
      background: #0f172a; color: var(--text); border: 1px solid var(--border);
      padding: 0.45rem 0.7rem; border-radius: 8px; font-size: 0.9rem;
    }
    button {
      background: #334155; color: var(--text); border: 1px solid #475569;
      padding: 0.48rem 0.85rem; border-radius: 8px; cursor: pointer; font-weight: 600; font-size: 0.88rem;
    }
    button:hover { background: #475569; }
    button.primary { background: var(--accent); border-color: var(--accent); color: #0f172a; }
    pre {
      background: #020617; border: 1px solid var(--border); border-radius: 8px;
      padding: 1rem; overflow-x: auto; font-size: 0.8rem; color: #e2e8f0;
      display: none;
    }
    table { width: 100%; border-collapse: collapse; margin-top: 0.75rem; font-size: 0.88rem; }
    th, td { text-align: left; padding: 0.5rem 0.4rem; border-bottom: 1px solid var(--border); }
    th { color: var(--muted); font-weight: 600; }
    #toast { margin-top: 0.75rem; font-size: 0.85rem; color: var(--accent); min-height: 1.2rem; }
  </style>
</head>
<body>
  <div class="container">
    <header>
      <div class="row">
        <h1>RustCast</h1>
        <span class="badge" id="db-badge">Checking DB...</span>
      </div>
      <div class="row">
        <select id="station-select" onchange="selectStation(this.value)"></select>
      </div>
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
        <select id="engine-select" onchange="switchEngine(this.value)">
          <option value="liquidsoap">Engine: Liquidsoap</option>
          <option value="native">Engine: Native Rust Passthrough</option>
        </select>
        <button class="primary" onclick="controlEngine('start')">Start Engine</button>
        <button onclick="controlEngine('stop')">Stop Engine</button>
        <button onclick="controlEngine('skip')">Skip Track</button>
        <button onclick="toggleScript()">View Config</button>
      </div>
      <div id="toast"></div>
      <pre id="liq-script"></pre>
    </div>

    <div class="card">
      <div class="row between">
        <h2>Media Library</h2>
        <div class="row">
          <input type="file" id="media-file" accept=".mp3,.flac,.ogg,.opus,.m4a,.aac,.wav" multiple />
          <button class="primary" onclick="uploadMedia()">Upload Audio</button>
          <button onclick="scanMedia()">Scan Folder</button>
        </div>
      </div>
      <table>
        <thead>
          <tr><th>Artist</th><th>Title</th><th>Duration</th><th>File</th></tr>
        </thead>
        <tbody id="media-rows">
          <tr><td colspan="4" class="muted">No tracks indexed yet.</td></tr>
        </tbody>
      </table>
    </div>

    <div class="card">
      <h2>Live DJ Accounts (Liquidsoap Harbor)</h2>
      <div class="row">
        <input type="text" id="dj-user" placeholder="DJ Username" />
        <input type="text" id="dj-pass" placeholder="Password (min 6 chars)" />
        <input type="text" id="dj-name" placeholder="Display Name" />
        <button class="primary" onclick="createDj()">Add DJ</button>
      </div>
      <table>
        <thead><tr><th>Username</th><th>Display Name</th><th>Status</th></tr></thead>
        <tbody id="dj-rows"><tr><td colspan="3" class="muted">No DJ accounts configured.</td></tr></tbody>
      </table>
    </div>

    <div class="card">
      <h2>Outbound Webhooks (Discord / Slack / Generic)</h2>
      <div class="row">
        <input type="text" id="wh-name" placeholder="Webhook Name" />
        <select id="wh-kind">
          <option value="discord">Discord</option>
          <option value="slack">Slack</option>
          <option value="generic">Generic JSON</option>
        </select>
        <input type="text" id="wh-url" placeholder="https://..." style="flex:1;min-width:220px" />
        <button class="primary" onclick="createWebhook()">Add Webhook</button>
      </div>
      <table>
        <thead><tr><th>Name</th><th>Type</th><th>Events</th></tr></thead>
        <tbody id="wh-rows"><tr><td colspan="3" class="muted">No webhooks configured.</td></tr></tbody>
      </table>
    </div>

    <div class="card">
      <h2>Create New Station</h2>
      <div class="row">
        <input type="text" id="new-name" placeholder="Station Name (e.g. LoFi Radio)" />
        <input type="text" id="new-shortcode" placeholder="Shortcode (e.g. lofi)" />
        <input type="number" id="new-bitrate" value="128" min="32" max="320" style="width:90px" />
        <button class="primary" onclick="createStation()">Create Station</button>
      </div>
    </div>
  </div>

  <script>
    let currentShortcode = 'rustcast';
    let sse = null;

    function toast(msg) { document.getElementById('toast').textContent = msg; }

    function formatDur(secs) {
      if (!secs) return '-';
      const m = Math.floor(secs / 60);
      const s = String(secs % 60).padStart(2, '0');
      return `${m}:${s}`;
    }

    function renderNowPlaying(np) {
      document.getElementById('station-name').textContent = np.station_name;
      document.getElementById('station-mount').textContent = np.mount_path;
      document.getElementById('now-playing').textContent = np.stream_title || np.station_name;
      document.getElementById('listeners').textContent = `${np.listener_count} listener${np.listener_count === 1 ? '' : 's'}`;
      const st = document.getElementById('stream-status');
      st.textContent = np.is_online ? (np.is_live ? 'Live DJ' : 'Online (AutoDJ)') : 'Offline';
      st.className = 'badge ' + (np.is_online ? 'online' : 'offline');
      const player = document.getElementById('player');
      if (player.getAttribute('src') !== np.mount_path) {
        player.setAttribute('src', np.mount_path);
      }
    }

    async function loadHealth() {
      const res = await fetch('/health');
      const data = await res.json();
      document.getElementById('db-badge').textContent = `DB: ${data.database}`;
    }

    async function loadStations() {
      const res = await fetch('/api/stations');
      const list = await res.json();
      const sel = document.getElementById('station-select');
      sel.innerHTML = '';
      list.forEach((item) => {
        const opt = document.createElement('option');
        opt.value = item.station.shortcode;
        opt.textContent = `${item.station.name} (${item.station.mount_path})`;
        sel.appendChild(opt);
      });
      if (list.length > 0) {
        if (!list.some((i) => i.station.shortcode === currentShortcode)) {
          currentShortcode = list[0].station.shortcode;
        }
        sel.value = currentShortcode;
        selectStation(currentShortcode);
      }
    }

    function selectStation(shortcode) {
      currentShortcode = shortcode;
      document.getElementById('liq-script').style.display = 'none';
      if (sse) sse.close();
      sse = new EventSource(`/api/nowplaying/sse?station=${encodeURIComponent(shortcode)}`);
      sse.onmessage = (ev) => {
        try { renderNowPlaying(JSON.parse(ev.data)); } catch (_) {}
      };
      loadMedia();
      loadDjs();
      loadWebhooks();
    }

    async function loadDjs() {
      const res = await fetch(`/api/stations/${currentShortcode}/djs`);
      const list = await res.json();
      const tbody = document.getElementById('dj-rows');
      if (!list.length) {
        tbody.innerHTML = '<tr><td colspan="3" class="muted">No DJ accounts configured.</td></tr>';
        return;
      }
      tbody.innerHTML = list.map((d) =>
        `<tr><td>${d.username}</td><td>${d.display_name}</td><td>${d.is_active ? 'Active' : 'Disabled'}</td></tr>`
      ).join('');
    }

    async function createDj() {
      const username = document.getElementById('dj-user').value.trim();
      const password = document.getElementById('dj-pass').value;
      const display_name = document.getElementById('dj-name').value.trim();
      const res = await fetch(`/api/stations/${currentShortcode}/djs`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, password, display_name }),
      });
      const data = await res.json();
      if (res.ok) {
        toast(`Added DJ "${data.username}"`);
        document.getElementById('dj-user').value = '';
        document.getElementById('dj-pass').value = '';
        document.getElementById('dj-name').value = '';
        loadDjs();
      } else {
        toast(data.error || 'Failed to add DJ');
      }
    }

    async function loadWebhooks() {
      const res = await fetch(`/api/stations/${currentShortcode}/webhooks`);
      const list = await res.json();
      const tbody = document.getElementById('wh-rows');
      if (!list.length) {
        tbody.innerHTML = '<tr><td colspan="3" class="muted">No webhooks configured.</td></tr>';
        return;
      }
      tbody.innerHTML = list.map((w) =>
        `<tr><td>${w.name}</td><td>${w.kind}</td><td class="muted">${(w.events || []).join(', ')}</td></tr>`
      ).join('');
    }

    async function createWebhook() {
      const name = document.getElementById('wh-name').value.trim();
      const kind = document.getElementById('wh-kind').value;
      const url = document.getElementById('wh-url').value.trim();
      const res = await fetch(`/api/stations/${currentShortcode}/webhooks`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name, kind, url }),
      });
      const data = await res.json();
      if (res.ok) {
        toast(`Added webhook "${data.name}"`);
        document.getElementById('wh-name').value = '';
        document.getElementById('wh-url').value = '';
        loadWebhooks();
      } else {
        toast(data.error || 'Failed to add webhook');
      }
    }

    async function loadMedia() {
      const res = await fetch(`/api/stations/${currentShortcode}/media`);
      const tracks = await res.json();
      const tbody = document.getElementById('media-rows');
      if (!tracks.length) {
        tbody.innerHTML = '<tr><td colspan="4" class="muted">No tracks indexed yet.</td></tr>';
        return;
      }
      tbody.innerHTML = tracks.map((t) =>
        `<tr><td>${t.artist}</td><td>${t.title}</td><td>${formatDur(t.duration_secs)}</td><td class="muted">${t.file_path}</td></tr>`
      ).join('');
    }

    async function scanMedia() {
      toast('Scanning media directory...');
      const res = await fetch(`/api/stations/${currentShortcode}/media/scan`, { method: 'POST' });
      const data = await res.json();
      toast(`Scanned ${data.scanned ?? 0} audio files.`);
      loadMedia();
      loadDjs();
      loadWebhooks();
    }

    async function loadDjs() {
      const res = await fetch(`/api/stations/${currentShortcode}/djs`);
      const list = await res.json();
      const tbody = document.getElementById('dj-rows');
      if (!list.length) {
        tbody.innerHTML = '<tr><td colspan="3" class="muted">No DJ accounts configured.</td></tr>';
        return;
      }
      tbody.innerHTML = list.map((d) =>
        `<tr><td>${d.username}</td><td>${d.display_name}</td><td>${d.is_active ? 'Active' : 'Disabled'}</td></tr>`
      ).join('');
    }

    async function createDj() {
      const username = document.getElementById('dj-user').value.trim();
      const password = document.getElementById('dj-pass').value;
      const display_name = document.getElementById('dj-name').value.trim();
      const res = await fetch(`/api/stations/${currentShortcode}/djs`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, password, display_name }),
      });
      const data = await res.json();
      if (res.ok) {
        toast(`Added DJ "${data.username}"`);
        document.getElementById('dj-user').value = '';
        document.getElementById('dj-pass').value = '';
        document.getElementById('dj-name').value = '';
        loadDjs();
      } else {
        toast(data.error || 'Failed to add DJ');
      }
    }

    async function loadWebhooks() {
      const res = await fetch(`/api/stations/${currentShortcode}/webhooks`);
      const list = await res.json();
      const tbody = document.getElementById('wh-rows');
      if (!list.length) {
        tbody.innerHTML = '<tr><td colspan="3" class="muted">No webhooks configured.</td></tr>';
        return;
      }
      tbody.innerHTML = list.map((w) =>
        `<tr><td>${w.name}</td><td>${w.kind}</td><td class="muted">${(w.events || []).join(', ')}</td></tr>`
      ).join('');
    }

    async function createWebhook() {
      const name = document.getElementById('wh-name').value.trim();
      const kind = document.getElementById('wh-kind').value;
      const url = document.getElementById('wh-url').value.trim();
      const res = await fetch(`/api/stations/${currentShortcode}/webhooks`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name, kind, url }),
      });
      const data = await res.json();
      if (res.ok) {
        toast(`Added webhook "${data.name}"`);
        document.getElementById('wh-name').value = '';
        document.getElementById('wh-url').value = '';
        loadWebhooks();
      } else {
        toast(data.error || 'Failed to add webhook');
      }
    }

    async function uploadMedia() {
      const input = document.getElementById('media-file');
      if (!input.files.length) { toast('Select at least one audio file first.'); return; }
      const form = new FormData();
      for (const file of input.files) form.append('file', file);
      toast('Uploading audio...');
      const res = await fetch(`/api/stations/${currentShortcode}/media/upload`, { method: 'POST', body: form });
      const data = await res.json();
      if (res.ok) {
        toast(`Uploaded ${data.length} track(s).`);
        input.value = '';
        loadMedia();
      } else {
        toast(data.error || 'Upload failed');
      }
    }

    async function createStation() {
      const name = document.getElementById('new-name').value.trim();
      const shortcode = document.getElementById('new-shortcode').value.trim();
      const bitrate_kbps = parseInt(document.getElementById('new-bitrate').value, 10) || 128;
      if (!name || !shortcode) { toast('Name and shortcode are required.'); return; }
      const res = await fetch('/api/stations', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name, shortcode, bitrate_kbps }),
      });
      const data = await res.json();
      if (res.ok) {
        toast(`Created station "${data.name}" (${data.mount_path})`);
        document.getElementById('new-name').value = '';
        document.getElementById('new-shortcode').value = '';
        currentShortcode = data.shortcode;
        loadStations();
      } else {
        toast(data.error || 'Failed to create station');
      }
    }

    async function switchEngine(engine) {
      toast(`Switching audio engine to ${engine}...`);
      const res = await fetch(`/api/stations/${currentShortcode}/engine/switch`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ engine }),
      });
      const data = await res.json();
      toast(data.message || JSON.stringify(data));
      document.getElementById('liq-script').style.display = 'none';
    }

    async function controlEngine(action) {
      toast(`Running ${action}...`);
      const res = await fetch(`/api/stations/${currentShortcode}/engine/${action}`, { method: 'POST' });
      const data = await res.json();
      toast(data.message || JSON.stringify(data));
    }

    async function toggleScript() {
      const pre = document.getElementById('liq-script');
      if (pre.style.display === 'block') { pre.style.display = 'none'; return; }
      const res = await fetch(`/api/stations/${currentShortcode}/engine/config`);
      pre.textContent = await res.text();
      pre.style.display = 'block';
    }

    loadHealth();
    loadStations();
  </script>
</body>
</html>
"#;
