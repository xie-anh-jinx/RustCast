//! Full AzuraCast-style Sidebar Admin Dashboard (zero-build embedded SPA).

pub const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>RustCast — Self-Hosted Web Radio Suite</title>
  <style>
    :root {
      --bg: #0b1120;
      --sidebar: #0f172a;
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
      display: flex;
      min-height: 100vh;
    }
    aside {
      width: 245px;
      background: var(--sidebar);
      border-right: 1px solid var(--border);
      padding: 1.25rem 0.9rem;
      display: flex;
      flex-direction: column;
      gap: 0.4rem;
      flex-shrink: 0;
    }
    .brand { font-size: 1.4rem; font-weight: 800; color: var(--accent); margin-bottom: 0.25rem; }
    .nav-label {
      font-size: 0.72rem; text-transform: uppercase; letter-spacing: 0.08em;
      color: var(--muted); margin: 0.9rem 0 0.25rem 0.5rem;
    }
    .nav-btn {
      width: 100%; text-align: left; background: transparent; border: none;
      color: var(--text); padding: 0.55rem 0.75rem; border-radius: 8px;
      cursor: pointer; font-size: 0.9rem; font-weight: 500;
    }
    .nav-btn:hover { background: #1e293b; }
    .nav-btn.active { background: rgba(249, 115, 22, 0.16); color: var(--accent); font-weight: 700; }
    main { flex: 1; padding: 1.5rem 1.75rem 3rem; max-width: 1120px; width: 100%; }
    .topbar {
      display: flex; justify-content: space-between; align-items: center;
      flex-wrap: wrap; gap: 0.75rem; margin-bottom: 1.25rem;
      padding-bottom: 1rem; border-bottom: 1px solid var(--border);
    }
    .card {
      background: var(--card); border: 1px solid var(--border);
      border-radius: 12px; padding: 1.25rem; margin-bottom: 1rem;
    }
    .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 0.85rem; margin-bottom: 1rem; }
    .kpi { background: #0f172a; border: 1px solid var(--border); border-radius: 10px; padding: 0.9rem; }
    .kpi-val { font-size: 1.45rem; font-weight: 800; color: var(--accent); }
    .kpi-lbl { font-size: 0.8rem; color: var(--muted); }
    .row { display: flex; gap: 0.6rem; flex-wrap: wrap; align-items: center; }
    .between { justify-content: space-between; }
    .badge {
      display: inline-block; padding: 0.2rem 0.65rem; border-radius: 999px;
      font-size: 0.76rem; font-weight: 600; background: #334155; color: var(--text);
    }
    .badge.online { background: rgba(34, 197, 94, 0.2); color: var(--green); }
    .badge.offline { background: rgba(239, 68, 68, 0.2); color: var(--red); }
    .muted { color: var(--muted); font-size: 0.86rem; }
    h2 { margin: 0 0 0.8rem; font-size: 1.08rem; }
    .now-playing { font-size: 1.3rem; font-weight: 700; margin: 0.5rem 0; color: var(--accent); }
    audio { width: 100%; margin: 0.75rem 0; }
    select, input[type="text"], input[type="password"], input[type="number"] {
      background: #0f172a; color: var(--text); border: 1px solid var(--border);
      padding: 0.45rem 0.7rem; border-radius: 8px; font-size: 0.88rem;
    }
    button {
      background: #334155; color: var(--text); border: 1px solid #475569;
      padding: 0.46rem 0.85rem; border-radius: 8px; cursor: pointer; font-weight: 600; font-size: 0.86rem;
    }
    button:hover { background: #475569; }
    button.primary { background: var(--accent); border-color: var(--accent); color: #0f172a; }
    button.danger { background: rgba(239, 68, 68, 0.18); border-color: var(--red); color: #fca5a5; }
    pre, code {
      background: #020617; border: 1px solid var(--border); border-radius: 8px;
      padding: 0.85rem; overflow-x: auto; font-size: 0.8rem; color: #e2e8f0;
    }
    code { padding: 0.25rem 0.45rem; }
    table { width: 100%; border-collapse: collapse; margin-top: 0.75rem; font-size: 0.86rem; }
    th, td { text-align: left; padding: 0.5rem 0.4rem; border-bottom: 1px solid var(--border); }
    th { color: var(--muted); font-weight: 600; }
    .tab { display: none; }
    .tab.active { display: block; }
    #toast { font-size: 0.85rem; color: var(--accent); min-height: 1.15rem; margin-bottom: 0.75rem; }
    @media (max-width: 780px) {
      body { flex-direction: column; }
      aside { width: 100%; border-right: none; border-bottom: 1px solid var(--border); }
    }
  </style>
</head>
<body>
  <aside>
    <div class="brand">RustCast</div>
    <span class="badge" id="db-badge">DB: checking...</span>

    <div class="nav-label">Station</div>
    <button class="nav-btn active" onclick="showTab('profile', this)">Profile &amp; Player</button>
    <button class="nav-btn" onclick="showTab('media', this)">Media Library</button>
    <button class="nav-btn" onclick="showTab('playlists', this)">Playlists &amp; Scheduler</button>
    <button class="nav-btn" onclick="showTab('mounts', this)">Mounts &amp; Relays</button>
    <button class="nav-btn" onclick="showTab('djs', this)">Streamers / Live DJs</button>
    <button class="nav-btn" onclick="showTab('dsp', this)">Audio DSP &amp; Custom .liq</button>
    <button class="nav-btn" onclick="showTab('podcasts', this)">Podcasts &amp; Recordings</button>
    <button class="nav-btn" onclick="showTab('webhooks', this)">Webhooks</button>
    <button class="nav-btn" onclick="showTab('tipping', this)">Tipping &amp; Indie (5%)</button>
    <button class="nav-btn" onclick="showTab('analytics', this)">Analytics &amp; Reports</button>

    <div class="nav-label">System</div>
    <button class="nav-btn" onclick="showTab('system', this)">Admin, API Keys &amp; Backup</button>
  </aside>

  <main>
    <div class="topbar">
      <div class="row">
        <select id="station-select" onchange="selectStation(this.value)"></select>
        <span id="stream-status" class="badge offline">Offline</span>
        <span id="listeners" class="badge">0 listeners</span>
      </div>
      <div class="row">
        <button onclick="window.open(`/public/${currentShortcode}`, '_blank')">Public Page</button>
        <button onclick="window.open(`/public/${currentShortcode}/embed`, '_blank')">Embed Player</button>
        <button class="primary" onclick="window.open(`/public/${currentShortcode}/dj`, '_blank')">Web DJ Studio</button>
      </div>
    </div>

    <div id="toast"></div>

    <!-- TAB: PROFILE & PLAYER -->
    <section id="tab-profile" class="tab active">
      <div class="card">
        <div class="row between">
          <div>
            <strong id="station-name">Loading station...</strong>
            <div class="muted" id="station-mount">/radio.mp3</div>
          </div>
          <select id="engine-select" onchange="switchEngine(this.value)">
            <option value="liquidsoap">Engine: Liquidsoap</option>
            <option value="native">Engine: Native Rust Passthrough</option>
          </select>
        </div>
        <div class="now-playing" id="now-playing">Waiting for metadata...</div>
        <audio id="player" controls preload="none" src="/radio.mp3"></audio>
        <div class="row">
          <button class="primary" onclick="controlEngine('start')">Start Engine</button>
          <button onclick="controlEngine('stop')">Stop Engine</button>
          <button onclick="controlEngine('skip')">Skip Track</button>
          <button onclick="toggleScript()">View Config / radio.liq</button>
        </div>
        <pre id="liq-script" style="display:none;margin-top:0.85rem"></pre>
      </div>

      <div class="card">
        <h2>Embeddable Player Snippet &amp; HLS</h2>
        <div class="muted" style="margin-bottom:0.5rem">Copy &amp; paste this iframe into any website:</div>
        <pre id="embed-code"></pre>
        <div class="muted" style="margin-top:0.6rem">HLS Stream URL: <code id="hls-url">/hls/rustcast/live.m3u8</code></div>
      </div>
    </section>

    <!-- TAB: MEDIA -->
    <section id="tab-media" class="tab">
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
          <thead><tr><th>ID</th><th>Artist</th><th>Title</th><th>Duration</th><th>File</th></tr></thead>
          <tbody id="media-rows"><tr><td colspan="5" class="muted">No tracks indexed.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: PLAYLISTS -->
    <section id="tab-playlists" class="tab">
      <div class="card">
        <h2>Create Scheduled / Jingle / Rotation Playlist</h2>
        <div class="row">
          <input type="text" id="pl-name" placeholder="Playlist Name" />
          <select id="pl-type">
            <option value="default">Default Rotation</option>
            <option value="scheduled">Scheduled (Days &amp; Hours)</option>
            <option value="once_per_x_songs">Once per X Songs (Jingle)</option>
            <option value="once_per_hour">Once per Hour</option>
          </select>
          <input type="number" id="pl-weight" value="3" min="1" max="25" style="width:80px" title="Weight" />
          <input type="text" id="pl-start" placeholder="Start HH:MM" style="width:110px" />
          <input type="text" id="pl-end" placeholder="End HH:MM" style="width:110px" />
          <input type="number" id="pl-per-songs" value="5" min="1" style="width:85px" title="Every N songs" />
          <button class="primary" onclick="createPlaylist()">Create Playlist</button>
        </div>
        <table>
          <thead><tr><th>Name</th><th>Type</th><th>Weight</th><th>Schedule</th><th>Action</th></tr></thead>
          <tbody id="pl-rows"><tr><td colspan="5" class="muted">No playlists yet.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: MOUNTS & RELAYS -->
    <section id="tab-mounts" class="tab">
      <div class="card">
        <h2>Multi-Mount Points (MP3 / AAC / OGG / Opus)</h2>
        <div class="row">
          <input type="text" id="mnt-name" placeholder="Name (e.g. Mobile AAC)" />
          <input type="text" id="mnt-path" placeholder="/radio-64.aac" />
          <select id="mnt-fmt">
            <option value="mp3">MP3</option>
            <option value="aac">AAC</option>
            <option value="ogg">OGG</option>
            <option value="opus">Opus</option>
          </select>
          <input type="number" id="mnt-br" value="64" min="32" max="320" style="width:85px" />
          <button class="primary" onclick="createMount()">Add Mount</button>
        </div>
        <table>
          <thead><tr><th>Name</th><th>Path</th><th>Format</th><th>Bitrate</th></tr></thead>
          <tbody id="mnt-rows"><tr><td colspan="4" class="muted">No extra mounts configured.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Remote Relays (Icecast / SHOUTcast)</h2>
        <div class="row">
          <input type="text" id="rel-name" placeholder="Relay Name" />
          <select id="rel-proto"><option value="icecast">Icecast</option><option value="shoutcast">SHOUTcast</option></select>
          <input type="text" id="rel-host" placeholder="relay.example.com" />
          <input type="number" id="rel-port" value="8000" style="width:85px" />
          <input type="text" id="rel-mount" value="/stream" style="width:110px" />
          <input type="password" id="rel-pass" placeholder="Password" />
          <button class="primary" onclick="createRelay()">Add Relay</button>
        </div>
        <table>
          <thead><tr><th>Name</th><th>Protocol</th><th>Target</th><th>Format</th></tr></thead>
          <tbody id="rel-rows"><tr><td colspan="4" class="muted">No remote relays configured.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Video Live RTMP Targets (YouTube / TikTok / Twitch)</h2>
        <div class="row">
          <input type="text" id="rtmp-name" placeholder="Target Name (e.g. YouTube Main)" />
          <select id="rtmp-platform" onchange="applyRtmpPreset()">
            <option value="youtube">YouTube Live</option>
            <option value="tiktok">TikTok Live</option>
            <option value="twitch">Twitch</option>
            <option value="facebook">Facebook Live</option>
            <option value="custom">Custom RTMP</option>
          </select>
          <input type="text" id="rtmp-url" value="rtmps://a.rtmps.youtube.com/live2" placeholder="RTMP Server URL" style="min-width:240px" />
          <input type="password" id="rtmp-key" placeholder="Stream Key" />
          <select id="rtmp-orient">
            <option value="landscape">16:9 Landscape</option>
            <option value="portrait">9:16 Portrait (TikTok)</option>
            <option value="source">Source</option>
          </select>
          <input type="number" id="rtmp-bitrate" value="2500" style="width:90px" title="Video bitrate (kbps)" />
          <button class="primary" onclick="createRtmpTarget()">Add RTMP Target</button>
        </div>
        <table>
          <thead><tr><th>Name</th><th>Platform</th><th>Server URL</th><th>Key</th><th>Profile</th><th>Actions</th></tr></thead>
          <tbody id="rtmp-rows"><tr><td colspan="6" class="muted">No video RTMP targets configured.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>24/7 Visual AutoDJ (&ldquo;Lofi Girl&rdquo; Mode)</h2>
        <div class="muted" style="margin-bottom:0.65rem">
          Stream your AutoDJ 24/7 to YouTube, TikTok &amp; Web HLS with a looped video/image background, real-time audio waveform visualizer, and auto-updating Now Playing ticker.
        </div>
        <div class="row" style="margin-bottom:0.65rem">
          <input type="file" id="vis-bg-file" accept="video/mp4,video/webm,image/gif,image/png,image/jpeg,image/webp" />
          <button onclick="uploadVisualBg()">Upload Loop Background</button>
          <span id="vis-bg-label" class="muted">Default dark neon canvas</span>
        </div>
        <div class="row">
          <label><input type="checkbox" id="vis-wave" checked /> Audio Visualizer</label>
          <label><input type="checkbox" id="vis-np" checked /> Now Playing Bar</label>
          <label><input type="checkbox" id="vis-rtmp" checked /> Push RTMP Targets</label>
          <label><input type="checkbox" id="vis-hls" checked /> Publish Video HLS</label>
          <button class="primary" onclick="startVisualAutoDj()">Start 24/7 Visual Stream</button>
          <button class="danger" onclick="stopVisualAutoDj()">Stop Visual Stream</button>
        </div>
        <div id="vis-status" class="muted" style="margin-top:0.65rem">Status: Stopped</div>
      </div>

      <div class="card">
        <h2>OBS / External RTMP Ingest (OBS Studio · Larix · PRISM Live)</h2>
        <div class="muted" style="margin-bottom:0.65rem">
          Stream from OBS Studio or mobile RTMP apps directly into RustCast, and auto-relay simultaneously to Radio Audio + YouTube/TikTok + Web HLS.
        </div>
        <div class="row" style="margin-bottom:0.65rem">
          <input type="number" id="obs-port" value="1935" style="width:95px" title="RTMP Listen Port" />
          <input type="text" id="obs-key" placeholder="Custom Stream Key (optional)" style="min-width:220px" />
          <label><input type="checkbox" id="obs-rtmp" checked /> Restream to RTMP Targets</label>
          <label><input type="checkbox" id="obs-hls" checked /> Publish Video HLS</label>
          <label><input type="checkbox" id="obs-rearm" checked /> Auto Re-Arm</label>
        </div>
        <div class="row">
          <button class="primary" onclick="startRtmpIngest()">Arm OBS RTMP Ingest</button>
          <button class="danger" onclick="stopRtmpIngest()">Stop RTMP Ingest</button>
        </div>
        <div id="obs-status" class="muted" style="margin-top:0.65rem">Status: Stopped</div>
      </div>
    </section>

    <!-- TAB: DJS -->
    <section id="tab-djs" class="tab">
      <div class="card">
        <h2>Live DJ Harbor Accounts</h2>
        <div class="row">
          <input type="text" id="dj-user" placeholder="DJ Username" />
          <input type="password" id="dj-pass" placeholder="Password (min 6 chars)" />
          <input type="text" id="dj-name" placeholder="Display Name" />
          <button class="primary" onclick="createDj()">Add DJ</button>
        </div>
        <table>
          <thead><tr><th>Username</th><th>Display Name</th><th>Status</th></tr></thead>
          <tbody id="dj-rows"><tr><td colspan="3" class="muted">No DJ accounts configured.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: TIPPING & INDIE WHITELIST (PHASE 18A) -->
    <section id="tab-tipping" class="tab">
      <div class="card">
        <h2>Live Tip Alert Overlay &amp; Saweria Webhook (5% Platform Fee)</h2>
        <div class="muted" style="margin-bottom:0.65rem">
          Hybrid tipping supports <strong>Web3 (EVM/Solana)</strong> + <strong>QRIS / Saweria</strong>. Every confirmed tip splits <strong>95% to Host/Indie Artist</strong> and <strong>5% platform fee</strong>.
        </div>
        <div id="tip-urls-box" class="muted" style="line-height:1.8"></div>
      </div>

      <div class="card">
        <h2>Indie Artist Track Whitelist (Only Independent Songs Can Be Tipped)</h2>
        <div class="row">
          <select id="indie-track-id" style="min-width:240px"></select>
          <label><input type="checkbox" id="indie-flag" checked /> Independent Artist</label>
          <label><input type="checkbox" id="indie-tip-on" checked /> Enable Artist Tips</label>
          <input type="text" id="indie-wallet" placeholder="Artist Web3 Wallet (0x... / Sol)" style="min-width:220px" />
          <input type="text" id="indie-payout" placeholder="QRIS / Bank / Saweria Info" style="min-width:200px" />
          <button class="primary" onclick="saveIndieTrack()">Save Indie Whitelist</button>
        </div>
        <table>
          <thead><tr><th>ID</th><th>Track &amp; Artist</th><th>Indie</th><th>Wallet / Payout</th></tr></thead>
          <tbody id="indie-rows"><tr><td colspan="4" class="muted">No tracks marked as independent yet.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>DJ / Host Payout Settings</h2>
        <div class="row">
          <select id="tip-dj-id" style="min-width:180px"></select>
          <label><input type="checkbox" id="tip-dj-on" checked /> Tipping Enabled</label>
          <input type="text" id="tip-dj-wallet" placeholder="DJ Web3 Wallet (0x... / Sol)" style="min-width:220px" />
          <input type="text" id="tip-dj-payout" placeholder="DJ QRIS / Bank / Saweria" style="min-width:200px" />
          <button class="primary" onclick="saveDjTipping()">Save DJ Payout</button>
        </div>
      </div>

      <div class="card">
        <div class="row" style="justify-content:space-between">
          <h2>Earnings Ledger (95% Recipient / 5% Platform Fee)</h2>
          <a id="tip-csv-link" class="primary" href="/api/stations/rustcast/tips/ledger.csv" style="text-decoration:none;padding:0.4rem 0.85rem;border-radius:8px;font-size:0.82rem;background:#6366f1;color:#fff;font-weight:600">Export Ledger CSV</a>
        </div>
        <table>
          <thead><tr><th>Type</th><th>Recipient</th><th>Currency</th><th>Tips</th><th>Gross</th><th>5% Fee</th><th>95% Net</th></tr></thead>
          <tbody id="tip-ledger-rows"><tr><td colspan="7" class="muted">No confirmed tips yet.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Pending Payout Settlement Queue (Unsettled 95% Balances)</h2>
        <table>
          <thead><tr><th>Type</th><th>Recipient</th><th>Wallet / Payout</th><th>Tips</th><th>Net Owed (95%)</th><th>Action</th></tr></thead>
          <tbody id="tip-pending-payout-rows"><tr><td colspan="6" class="muted">All confirmed tips have been settled.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Settled Payout Receipts</h2>
        <table>
          <thead><tr><th>Recipient</th><th>Type</th><th>Tips</th><th>95% Net Paid</th><th>Transfer Ref</th><th>Settled At</th></tr></thead>
          <tbody id="tip-batch-rows"><tr><td colspan="6" class="muted">No payout settlements recorded yet.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Recent Tips &amp; Payout Settlement</h2>
        <table>
          <thead><tr><th>Sender</th><th>Recipient</th><th>Provider</th><th>Gross / Net</th><th>Message</th><th>Status</th></tr></thead>
          <tbody id="tip-recent-rows"><tr><td colspan="6" class="muted">No tips recorded yet.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: DSP & CUSTOM LIQUIDSOAP -->
    <section id="tab-dsp" class="tab">
      <div class="card">
        <h2>Audio DSP, Recording &amp; Custom Liquidsoap</h2>
        <div class="row" style="margin-bottom:0.8rem">
          <label><input type="checkbox" id="dsp-rg" checked /> ReplayGain Normalization</label>
          <label><input type="checkbox" id="dsp-mm" /> Broadcast Limiter (master_me)</label>
          <label><input type="checkbox" id="dsp-rec" /> Auto-Record Live DJ</label>
          <label><input type="checkbox" id="dsp-od" checked /> Enable On-Demand</label>
        </div>
        <div class="muted" style="margin-bottom:0.3rem">Custom Liquidsoap (Top):</div>
        <textarea id="dsp-top" rows="4" style="width:100%;background:#020617;color:#e2e8f0;border:1px solid var(--border);border-radius:8px;padding:0.6rem;font-family:monospace"></textarea>
        <div class="muted" style="margin:0.6rem 0 0.3rem">Custom Liquidsoap (Bottom):</div>
        <textarea id="dsp-bot" rows="4" style="width:100%;background:#020617;color:#e2e8f0;border:1px solid var(--border);border-radius:8px;padding:0.6rem;font-family:monospace"></textarea>
        <div class="row" style="margin-top:0.75rem">
          <button class="primary" onclick="saveDspSettings()">Save DSP &amp; Custom .liq</button>
        </div>
      </div>
    </section>

    <!-- TAB: PODCASTS -->
    <section id="tab-podcasts" class="tab">
      <div class="card">
        <h2>Podcasts &amp; RSS Feeds (Apple Podcasts / Spotify)</h2>
        <div class="row">
          <input type="text" id="pod-title" placeholder="Podcast Title" />
          <input type="text" id="pod-author" placeholder="Author" />
          <input type="text" id="pod-cat" value="Music" style="width:120px" />
          <button class="primary" onclick="createPodcast()">Create Podcast</button>
        </div>
        <table>
          <thead><tr><th>Title</th><th>Author</th><th>RSS Feed</th></tr></thead>
          <tbody id="pod-rows"><tr><td colspan="3" class="muted">No podcasts yet.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Live Broadcast Recordings Archive</h2>
        <table>
          <thead><tr><th>Title</th><th>DJ</th><th>Download</th></tr></thead>
          <tbody id="rec-rows"><tr><td colspan="3" class="muted">No live recordings archived yet.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: WEBHOOKS -->
    <section id="tab-webhooks" class="tab">
      <div class="card">
        <h2>Outbound Webhooks (Discord / Slack / Generic JSON)</h2>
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
    </section>

    <!-- TAB: ANALYTICS -->
    <section id="tab-analytics" class="tab">
      <div class="grid">
        <div class="kpi"><div class="kpi-val" id="kpi-active">0</div><div class="kpi-lbl">Active Listeners</div></div>
        <div class="kpi"><div class="kpi-val" id="kpi-sessions">0</div><div class="kpi-lbl">Sessions (7d)</div></div>
        <div class="kpi"><div class="kpi-val" id="kpi-unique">0</div><div class="kpi-lbl">Unique IPs (7d)</div></div>
        <div class="kpi"><div class="kpi-val" id="kpi-avg">0s</div><div class="kpi-lbl">Avg Session</div></div>
      </div>

      <div class="card">
        <h2>Top Played Songs (30 Days)</h2>
        <table>
          <thead><tr><th>Track</th><th>Plays</th><th>Avg Listeners</th></tr></thead>
          <tbody id="top-songs-rows"><tr><td colspan="3" class="muted">No playback stats yet.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Best &amp; Worst Performing Songs (Listener Reactions)</h2>
        <table>
          <thead><tr><th>Track</th><th>&#128077; Likes</th><th>&#128078; Dislikes</th><th>Score</th></tr></thead>
          <tbody id="react-rows"><tr><td colspan="4" class="muted">No listener reactions yet.</td></tr></tbody>
        </table>
      </div>
    </section>

    <!-- TAB: SYSTEM ADMIN -->
    <section id="tab-system" class="tab">
      <div class="card">
        <h2>Admin Authentication (JWT Bearer)</h2>
        <div class="muted" id="auth-status" style="margin-bottom:0.6rem">Not logged in</div>
        <div class="row">
          <input type="text" id="login-user" placeholder="Username" />
          <input type="password" id="login-pass" placeholder="Password" />
          <button class="primary" onclick="loginAdmin()">Login</button>
          <button onclick="logoutAdmin()">Logout</button>
        </div>
      </div>

      <div class="card">
        <h2>API Keys (X-API-Key Header)</h2>
        <div class="row">
          <input type="text" id="key-name" placeholder="Key Label (e.g. CI Bot)" />
          <button class="primary" onclick="createApiKey()">Generate API Key</button>
          <button onclick="downloadBackup()">Download Backup (.json)</button>
          <input type="file" id="restore-file" accept=".json" style="max-width:200px" />
          <button onclick="restoreBackup()">Restore Backup</button>
        </div>
        <pre id="new-key-box" style="display:none;margin-top:0.75rem"></pre>
        <table>
          <thead><tr><th>Name</th><th>Prefix</th><th>Role</th></tr></thead>
          <tbody id="key-rows"><tr><td colspan="3" class="muted">No API keys created.</td></tr></tbody>
        </table>
      </div>

      <div class="card">
        <h2>Create New Radio Station</h2>
        <div class="row">
          <input type="text" id="new-name" placeholder="Station Name" />
          <input type="text" id="new-shortcode" placeholder="Shortcode (e.g. lofi)" />
          <input type="number" id="new-bitrate" value="128" min="32" max="320" style="width:90px" />
          <button class="primary" onclick="createStation()">Create Station</button>
        </div>
      </div>

      <div class="card">
        <h2>System Audit Logs</h2>
        <table>
          <thead><tr><th>Actor</th><th>Action</th><th>Target</th><th>Details</th></tr></thead>
          <tbody id="audit-rows"><tr><td colspan="4" class="muted">No audit logs yet.</td></tr></tbody>
        </table>
      </div>
    </section>
  </main>

  <script>
    let currentShortcode = 'rustcast';
    let sse = null;

    function toast(msg) { document.getElementById('toast').textContent = msg; }
    function authHeaders(extra = {}) {
      const token = localStorage.getItem('rustcast_jwt');
      return token ? { ...extra, Authorization: `Bearer ${token}` } : extra;
    }

    function showTab(id, btn) {
      document.querySelectorAll('.tab').forEach((el) => el.classList.remove('active'));
      document.querySelectorAll('.nav-btn').forEach((el) => el.classList.remove('active'));
      document.getElementById('tab-' + id).classList.add('active');
      if (btn) btn.classList.add('active');
      if (id === 'analytics') loadAnalytics();
      if (id === 'system') { loadApiKeys(); loadAuditLogs(); }
    }

    function refreshAuthLabel() {
      const token = localStorage.getItem('rustcast_jwt');
      document.getElementById('auth-status').textContent = token
        ? 'Authenticated (JWT Bearer active)'
        : 'Not logged in (optional unless RUSTCAST_REQUIRE_AUTH=true)';
    }

    async function loginAdmin() {
      const username = document.getElementById('login-user').value.trim();
      const password = document.getElementById('login-pass').value;
      const res = await fetch('/api/auth/login', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, password }),
      });
      const data = await res.json();
      if (res.ok && data.token) {
        localStorage.setItem('rustcast_jwt', data.token);
        document.getElementById('login-pass').value = '';
        refreshAuthLabel();
        toast(`Logged in as ${data.user.username}`);
        loadApiKeys();
      } else toast(data.error || 'Login failed');
    }

    function logoutAdmin() { localStorage.removeItem('rustcast_jwt'); refreshAuthLabel(); toast('Logged out'); }

    function formatDur(secs) {
      if (!secs) return '-';
      return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, '0')}`;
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
      if (player.getAttribute('src') !== np.mount_path) player.setAttribute('src', np.mount_path);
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
        if (!list.some((i) => i.station.shortcode === currentShortcode)) currentShortcode = list[0].station.shortcode;
        sel.value = currentShortcode;
        selectStation(currentShortcode);
      }
    }

    function selectStation(sc) {
      currentShortcode = sc;
      document.getElementById('liq-script').style.display = 'none';
      const origin = window.location.origin;
      document.getElementById('embed-code').textContent =
        `<iframe src="${origin}/public/${sc}/embed" frameborder="0" style="width:100%;height:110px;"></iframe>`;
      document.getElementById('hls-url').textContent = `${origin}/hls/${sc}/live.m3u8`;
      if (sse) sse.close();
      sse = new EventSource(`/api/nowplaying/sse?station=${encodeURIComponent(sc)}`);
      sse.onmessage = (ev) => { try { renderNowPlaying(JSON.parse(ev.data)); } catch (_) {} };
      loadMedia(); loadPlaylists(); loadMounts(); loadRelays(); loadRtmpTargets(); loadVisualAutoDjStatus(); loadRtmpIngestStatus(); loadDjs(); loadPodcasts(); loadRecordings(); loadWebhooks(); loadTippingAdmin();
    }

    async function saveDspSettings() {
      const payload = {
        enable_replaygain: document.getElementById('dsp-rg').checked,
        enable_master_me: document.getElementById('dsp-mm').checked,
        enable_live_recording: document.getElementById('dsp-rec').checked,
        enable_on_demand: document.getElementById('dsp-od').checked,
        custom_liquidsoap_top: document.getElementById('dsp-top').value,
        custom_liquidsoap_bottom: document.getElementById('dsp-bot').value,
      };
      const res = await fetch(`/api/stations/${currentShortcode}/settings/dsp`, {
        method: 'PUT', headers: authHeaders({ 'Content-Type': 'application/json' }), body: JSON.stringify(payload),
      });
      const data = await res.json();
      toast(res.ok ? 'Saved DSP & Custom Liquidsoap settings' : (data.error || 'Failed to save DSP'));
    }

    async function loadRecordings() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/recordings`)).json();
      document.getElementById('rec-rows').innerHTML = list.length
        ? list.map((r) => `<tr><td>${r.title}</td><td>${r.dj_username}</td><td><a style="color:var(--accent)" href="/public/${currentShortcode}/recordings/${r.id}/download">Download</a></td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No live recordings archived yet.</td></tr>';
    }

    async function loadMedia() {
      const tracks = await (await fetch(`/api/stations/${currentShortcode}/media`)).json();
      document.getElementById('media-rows').innerHTML = tracks.length
        ? tracks.map((t) => `<tr><td>${t.id}</td><td>${t.artist}</td><td>${t.title}</td><td>${formatDur(t.duration_secs)}</td><td class="muted">${t.file_path}</td></tr>`).join('')
        : '<tr><td colspan="5" class="muted">No tracks indexed.</td></tr>';
    }
    async function scanMedia() {
      const data = await (await fetch(`/api/stations/${currentShortcode}/media/scan`, { method: 'POST', headers: authHeaders() })).json();
      toast(`Scanned ${data.scanned ?? 0} audio files.`); loadMedia();
    }
    async function uploadMedia() {
      const input = document.getElementById('media-file');
      if (!input.files.length) return toast('Select audio file(s) first.');
      const form = new FormData();
      for (const f of input.files) form.append('file', f);
      const res = await fetch(`/api/stations/${currentShortcode}/media/upload`, { method: 'POST', headers: authHeaders(), body: form });
      const data = await res.json();
      toast(res.ok ? `Uploaded ${data.length} track(s).` : (data.error || 'Upload failed'));
      input.value = ''; loadMedia();
    }

    async function loadPlaylists() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/playlists`)).json();
      document.getElementById('pl-rows').innerHTML = list.length
        ? list.map((p) => `<tr><td>${p.name}</td><td>${p.playlist_type}</td><td>${p.weight}</td><td class="muted">${p.schedule_start_time || '-'} - ${p.schedule_end_time || '-'}</td><td><button onclick="exportM3u(${p.id})">Export .m3u</button></td></tr>`).join('')
        : '<tr><td colspan="5" class="muted">No playlists yet.</td></tr>';
    }
    async function createPlaylist() {
      const payload = {
        name: document.getElementById('pl-name').value.trim(),
        playlist_type: document.getElementById('pl-type').value,
        weight: parseInt(document.getElementById('pl-weight').value, 10) || 3,
        schedule_start_time: document.getElementById('pl-start').value.trim() || null,
        schedule_end_time: document.getElementById('pl-end').value.trim() || null,
        play_per_songs: parseInt(document.getElementById('pl-per-songs').value, 10) || 0,
      };
      const res = await fetch(`/api/stations/${currentShortcode}/playlists`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }), body: JSON.stringify(payload),
      });
      const data = await res.json();
      toast(res.ok ? `Created playlist "${data.name}"` : (data.error || 'Failed'));
      loadPlaylists();
    }
    async function exportM3u(id) {
      const data = await (await fetch(`/api/stations/${currentShortcode}/playlists/${id}/export`, { method: 'POST', headers: authHeaders() })).json();
      toast(data.path ? `Exported ${data.track_count} tracks to ${data.path}` : (data.error || 'Export failed'));
    }

    async function loadMounts() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/mounts`)).json();
      document.getElementById('mnt-rows').innerHTML = list.length
        ? list.map((m) => `<tr><td>${m.name}</td><td><code>${m.mount_path}</code></td><td>${m.format}</td><td>${m.bitrate_kbps} kbps</td></tr>`).join('')
        : '<tr><td colspan="4" class="muted">No extra mounts configured.</td></tr>';
    }
    async function createMount() {
      const res = await fetch(`/api/stations/${currentShortcode}/mounts`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          name: document.getElementById('mnt-name').value.trim(),
          mount_path: document.getElementById('mnt-path').value.trim(),
          format: document.getElementById('mnt-fmt').value,
          bitrate_kbps: parseInt(document.getElementById('mnt-br').value, 10) || 64,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Added mount ${data.mount_path}` : (data.error || 'Failed')); loadMounts();
    }

    async function loadRelays() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/relays`)).json();
      document.getElementById('rel-rows').innerHTML = list.length
        ? list.map((r) => `<tr><td>${r.name}</td><td>${r.protocol}</td><td>${r.host}:${r.port}${r.mount}</td><td>${r.format} @ ${r.bitrate_kbps}k</td></tr>`).join('')
        : '<tr><td colspan="4" class="muted">No remote relays configured.</td></tr>';
    }
    async function createRelay() {
      const res = await fetch(`/api/stations/${currentShortcode}/relays`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          name: document.getElementById('rel-name').value.trim(),
          protocol: document.getElementById('rel-proto').value,
          host: document.getElementById('rel-host').value.trim(),
          port: parseInt(document.getElementById('rel-port').value, 10) || 8000,
          mount: document.getElementById('rel-mount').value.trim(),
          password: document.getElementById('rel-pass').value,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Added relay "${data.name}"` : (data.error || 'Failed')); loadRelays();
    }

    function applyRtmpPreset() {
      const p = document.getElementById('rtmp-platform').value;
      const u = document.getElementById('rtmp-url');
      const o = document.getElementById('rtmp-orient');
      if (p === 'youtube') { u.value = 'rtmps://a.rtmps.youtube.com/live2'; o.value = 'landscape'; }
      else if (p === 'tiktok') { u.value = 'rtmp://push-rtmp-l11-sg01.tiktokcdn.com/game'; o.value = 'portrait'; }
      else if (p === 'twitch') { u.value = 'rtmp://live.twitch.tv/app'; o.value = 'landscape'; }
      else if (p === 'facebook') { u.value = 'rtmps://live-api-s.facebook.com:443/rtmp'; o.value = 'landscape'; }
      else { u.value = ''; }
    }
    async function loadRtmpTargets() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/rtmp-targets`)).json();
      document.getElementById('rtmp-rows').innerHTML = list.length
        ? list.map((t) => `<tr>
            <td>${t.name}</td>
            <td>${t.platform}</td>
            <td class="muted">${t.rtmp_url}</td>
            <td><code>${t.stream_key_masked}</code></td>
            <td>${t.orientation} @ ${t.video_bitrate_kbps}k</td>
            <td>
              <button onclick="toggleRtmpTarget(${t.id}, ${!t.is_enabled})">${t.is_enabled ? 'Disable' : 'Enable'}</button>
              <button class="danger" onclick="deleteRtmpTarget(${t.id})">Delete</button>
            </td>
          </tr>`).join('')
        : '<tr><td colspan="6" class="muted">No video RTMP targets configured.</td></tr>';
    }
    async function createRtmpTarget() {
      const res = await fetch(`/api/stations/${currentShortcode}/rtmp-targets`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          name: document.getElementById('rtmp-name').value.trim(),
          platform: document.getElementById('rtmp-platform').value,
          rtmp_url: document.getElementById('rtmp-url').value.trim(),
          stream_key: document.getElementById('rtmp-key').value.trim(),
          orientation: document.getElementById('rtmp-orient').value,
          video_bitrate_kbps: parseInt(document.getElementById('rtmp-bitrate').value, 10) || 2500,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Added RTMP target "${data.name}"` : (data.error || 'Failed'));
      if (res.ok) document.getElementById('rtmp-key').value = '';
      loadRtmpTargets();
    }
    async function toggleRtmpTarget(id, enabled) {
      const res = await fetch(`/api/stations/${currentShortcode}/rtmp-targets/${id}/toggle`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ is_enabled: enabled }),
      });
      toast(res.ok ? (enabled ? 'RTMP target enabled' : 'RTMP target disabled') : 'Failed to toggle');
      loadRtmpTargets();
    }
    async function deleteRtmpTarget(id) {
      const res = await fetch(`/api/stations/${currentShortcode}/rtmp-targets/${id}`, {
        method: 'DELETE', headers: authHeaders(),
      });
      toast(res.ok ? 'Deleted RTMP target' : 'Failed to delete');
      loadRtmpTargets();
    }

    async function loadVisualAutoDjStatus() {
      const st = await (await fetch(`/api/stations/${currentShortcode}/visual-autodj/status`)).json();
      document.getElementById('vis-bg-label').textContent = st.background_file
        ? `Background: ${st.background_file.split('/').pop()}`
        : 'Default dark neon canvas';
      const el = document.getElementById('vis-status');
      if (st.running) {
        const targets = (st.rtmp_targets || []).join(', ') || 'HLS only';
        el.innerHTML = `Status: <strong style="color:#34d399">RUNNING (PID ${st.pid || '-'})</strong> · Targets: ${targets}`
          + (st.hls_url ? ` · <a href="${st.hls_url}" target="_blank">Video HLS</a>` : '');
      } else {
        el.textContent = 'Status: Stopped';
      }
    }
    async function uploadVisualBg() {
      const input = document.getElementById('vis-bg-file');
      if (!input.files.length) return toast('Select a video or image background first');
      const fd = new FormData();
      fd.append('file', input.files[0]);
      const res = await fetch(`/api/stations/${currentShortcode}/visual-autodj/background`, {
        method: 'POST', headers: authHeaders(), body: fd,
      });
      const data = await res.json();
      toast(res.ok ? `Uploaded background: ${data.filename}` : (data.error || 'Upload failed'));
      loadVisualAutoDjStatus();
    }
    async function startVisualAutoDj() {
      const res = await fetch(`/api/stations/${currentShortcode}/visual-autodj/start`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          show_visualizer: document.getElementById('vis-wave').checked,
          show_nowplaying: document.getElementById('vis-np').checked,
          enable_rtmp: document.getElementById('vis-rtmp').checked,
          enable_hls: document.getElementById('vis-hls').checked,
        }),
      });
      const data = await res.json();
      toast(res.ok ? '24/7 Visual AutoDJ started!' : (data.error || 'Failed to start'));
      loadVisualAutoDjStatus();
    }
    async function stopVisualAutoDj() {
      const res = await fetch(`/api/stations/${currentShortcode}/visual-autodj/stop`, {
        method: 'POST', headers: authHeaders(),
      });
      const data = await res.json();
      toast(data.message || 'Stopped');
      loadVisualAutoDjStatus();
    }

    async function loadRtmpIngestStatus() {
      const st = await (await fetch(`/api/stations/${currentShortcode}/rtmp-ingest/status`)).json();
      const el = document.getElementById('obs-status');
      const host = location.hostname || '127.0.0.1';
      const serverUrl = `rtmp://${host}:${st.port}/${st.app_path}`;
      if (st.listening) {
        const stateBadge = st.live
          ? '<strong style="color:#ef4444">LIVE BROADCASTING</strong>'
          : '<strong style="color:#34d399">ARMED / WAITING FOR OBS</strong>';
        const targets = (st.rtmp_targets || []).join(', ') || 'Radio + HLS only';
        el.innerHTML = `Status: ${stateBadge} · OBS Server: <code>${serverUrl}</code> · Key: <code>${st.stream_key_masked}</code> · Targets: ${targets}`
          + (st.hls_url ? ` · <a href="${st.hls_url}" target="_blank">Video HLS</a>` : '');
      } else {
        el.innerHTML = `Status: Stopped · OBS Server URL when armed: <code>${serverUrl}</code>`;
      }
    }
    async function startRtmpIngest() {
      const customKey = document.getElementById('obs-key').value.trim();
      const res = await fetch(`/api/stations/${currentShortcode}/rtmp-ingest/start`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          port: parseInt(document.getElementById('obs-port').value, 10) || 1935,
          stream_key: customKey || null,
          enable_rtmp: document.getElementById('obs-rtmp').checked,
          enable_hls: document.getElementById('obs-hls').checked,
          auto_rearm: document.getElementById('obs-rearm').checked,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `OBS RTMP Ingest armed on port ${data.port}` : (data.error || 'Failed to start'));
      loadRtmpIngestStatus();
    }
    async function stopRtmpIngest() {
      const res = await fetch(`/api/stations/${currentShortcode}/rtmp-ingest/stop`, {
        method: 'POST', headers: authHeaders(),
      });
      const data = await res.json();
      toast(data.message || 'Stopped');
      loadRtmpIngestStatus();
    }

    async function loadTippingAdmin() {
      const origin = location.origin;
      document.getElementById('tip-urls-box').innerHTML =
        `OBS Alert Overlay: <a href="/public/${currentShortcode}/alerts" target="_blank"><code>${origin}/public/${currentShortcode}/alerts</code></a><br/>`
        + `Saweria Webhook URL: <code>${origin}/api/stations/${currentShortcode}/tips/webhook/saweria</code><br/>`
        + `Midtrans QRIS Webhook URL: <code>${origin}/api/stations/${currentShortcode}/tips/webhook/midtrans</code>`;
      const csvLink = document.getElementById('tip-csv-link');
      if (csvLink) csvLink.href = `/api/stations/${currentShortcode}/tips/ledger.csv`;

      const [tracks, djs, ledger, tips, pendingPayouts, batches] = await Promise.all([
        fetch(`/api/stations/${currentShortcode}/media`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${currentShortcode}/djs`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${currentShortcode}/tips/ledger`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${currentShortcode}/tips`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${currentShortcode}/tips/payouts/pending`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${currentShortcode}/tips/payouts`).then((r) => r.json()).catch(() => []),
      ]);

      const tSel = document.getElementById('indie-track-id');
      tSel.innerHTML = tracks.length
        ? tracks.map((t) => `<option value="${t.id}">#${t.id} ${t.artist} - ${t.title}</option>`).join('')
        : '<option value="">No tracks uploaded yet</option>';

      const indieOnly = tracks.filter((t) => t.is_independent);
      document.getElementById('indie-rows').innerHTML = indieOnly.length
        ? indieOnly.map((t) => `<tr><td>${t.id}</td><td>${t.artist} — ${t.title}</td><td>${t.artist_tipping_enabled ? 'Tipping ON' : 'Disabled'}</td><td class="muted">${t.artist_wallet_address || t.artist_payout_info || '—'}</td></tr>`).join('')
        : '<tr><td colspan="4" class="muted">No tracks marked as independent yet.</td></tr>';

      const dSel = document.getElementById('tip-dj-id');
      dSel.innerHTML = djs.length
        ? djs.map((d) => `<option value="${d.id}">${d.display_name} (${d.username})</option>`).join('')
        : '<option value="">No DJs configured</option>';

      document.getElementById('tip-ledger-rows').innerHTML = ledger.length
        ? ledger.map((l) => `<tr><td>${l.target_type}</td><td>${l.recipient_name}</td><td>${l.currency}</td><td>${l.tip_count}</td><td>${l.gross_total}</td><td>${l.platform_fee_total}</td><td><strong>${l.net_total}</strong></td></tr>`).join('')
        : '<tr><td colspan="7" class="muted">No confirmed tips yet.</td></tr>';

      document.getElementById('tip-pending-payout-rows').innerHTML = pendingPayouts.length
        ? pendingPayouts.map((p) => `<tr>
            <td>${p.target_type}</td>
            <td><strong>${p.recipient_name}</strong></td>
            <td class="muted">${p.recipient_wallet || '—'}</td>
            <td>${p.tip_count}</td>
            <td><strong>${p.net_payout_total} ${p.currency}</strong></td>
            <td><button class="primary" onclick="settlePayoutBatch('${p.target_type}', '${p.recipient_name.replace(/'/g, "\\'")}', '${p.currency}')">Settle Payout</button></td>
          </tr>`).join('')
        : '<tr><td colspan="6" class="muted">All confirmed tips have been settled.</td></tr>';

      document.getElementById('tip-batch-rows').innerHTML = batches.length
        ? batches.map((b) => `<tr>
            <td><strong>${b.recipient_name}</strong></td>
            <td>${b.target_type}</td>
            <td>${b.tip_count}</td>
            <td><strong>${b.net_payout_total} ${b.currency}</strong></td>
            <td class="muted">${b.payout_tx_ref || '—'}</td>
            <td class="muted">${new Date(b.settled_at).toLocaleString()}</td>
          </tr>`).join('')
        : '<tr><td colspan="6" class="muted">No payout settlements recorded yet.</td></tr>';

      document.getElementById('tip-recent-rows').innerHTML = tips.length
        ? tips.map((t) => `<tr>
            <td>${t.sender_name}</td>
            <td>${t.recipient_name} (${t.target_type})</td>
            <td>${t.provider}</td>
            <td>${t.amount_gross} ${t.currency} <span class="muted">(net ${t.recipient_net_amount})</span></td>
            <td class="muted">${t.message || '—'}</td>
            <td>${t.status} ${t.status === 'confirmed' ? `<button onclick="settleTip(${t.id})">Mark Settled</button>` : ''}</td>
          </tr>`).join('')
        : '<tr><td colspan="6" class="muted">No tips recorded yet.</td></tr>';
    }
    async function saveIndieTrack() {
      const id = document.getElementById('indie-track-id').value;
      if (!id) return toast('Upload a track first');
      const res = await fetch(`/api/stations/${currentShortcode}/media/${id}/indie`, {
        method: 'PUT', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          is_independent: document.getElementById('indie-flag').checked,
          artist_tipping_enabled: document.getElementById('indie-tip-on').checked,
          artist_wallet_address: document.getElementById('indie-wallet').value.trim() || null,
          artist_payout_info: document.getElementById('indie-payout').value.trim() || null,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Updated indie status for "${data.title}"` : (data.error || 'Failed'));
      loadTippingAdmin();
    }
    async function saveDjTipping() {
      const id = document.getElementById('tip-dj-id').value;
      if (!id) return toast('Create a DJ account first');
      const res = await fetch(`/api/stations/${currentShortcode}/djs/${id}/tipping`, {
        method: 'PUT', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          tipping_enabled: document.getElementById('tip-dj-on').checked,
          wallet_address: document.getElementById('tip-dj-wallet').value.trim() || null,
          payout_info: document.getElementById('tip-dj-payout').value.trim() || null,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Updated payout for DJ ${data.display_name}` : (data.error || 'Failed'));
      loadTippingAdmin();
    }
    async function settleTip(id) {
      const res = await fetch(`/api/stations/${currentShortcode}/tips/${id}/status`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ status: 'settled' }),
      });
      toast(res.ok ? `Tip #${id} marked as settled` : 'Failed to settle tip');
      loadTippingAdmin();
    }
    async function settlePayoutBatch(targetType, recipientName, currency) {
      const txRef = prompt(`Transfer reference / TX Hash for ${recipientName} (${currency}) — optional:`) || '';
      const res = await fetch(`/api/stations/${currentShortcode}/tips/payouts/settle`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          target_type: targetType,
          recipient_name: recipientName,
          currency,
          payout_tx_ref: txRef.trim() || null,
          notes: 'Settled from RustCast Admin',
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Settled ${data.net_payout_total} ${data.currency} (${data.tip_count} tips) for ${data.recipient_name}` : (data.error || 'Settlement failed'));
      loadTippingAdmin();
    }

    async function loadDjs() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/djs`)).json();
      document.getElementById('dj-rows').innerHTML = list.length
        ? list.map((d) => `<tr><td>${d.username}</td><td>${d.display_name}</td><td>${d.is_active ? 'Active' : 'Disabled'}</td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No DJ accounts configured.</td></tr>';
    }
    async function createDj() {
      const res = await fetch(`/api/stations/${currentShortcode}/djs`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          username: document.getElementById('dj-user').value.trim(),
          password: document.getElementById('dj-pass').value,
          display_name: document.getElementById('dj-name').value.trim(),
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Added DJ "${data.username}"` : (data.error || 'Failed')); loadDjs();
    }

    async function loadPodcasts() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/podcasts`)).json();
      document.getElementById('pod-rows').innerHTML = list.length
        ? list.map((p) => `<tr><td>${p.title}</td><td>${p.author}</td><td><a style="color:var(--accent)" href="/public/${currentShortcode}/podcasts/${p.id}/rss" target="_blank">RSS XML</a></td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No podcasts yet.</td></tr>';
    }
    async function createPodcast() {
      const res = await fetch(`/api/stations/${currentShortcode}/podcasts`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          title: document.getElementById('pod-title').value.trim(),
          author: document.getElementById('pod-author').value.trim(),
          category: document.getElementById('pod-cat').value.trim(),
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Created podcast "${data.title}"` : (data.error || 'Failed')); loadPodcasts();
    }

    async function loadWebhooks() {
      const list = await (await fetch(`/api/stations/${currentShortcode}/webhooks`)).json();
      document.getElementById('wh-rows').innerHTML = list.length
        ? list.map((w) => `<tr><td>${w.name}</td><td>${w.kind}</td><td class="muted">${(w.events || []).join(', ')}</td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No webhooks configured.</td></tr>';
    }
    async function createWebhook() {
      const res = await fetch(`/api/stations/${currentShortcode}/webhooks`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          name: document.getElementById('wh-name').value.trim(),
          kind: document.getElementById('wh-kind').value,
          url: document.getElementById('wh-url').value.trim(),
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Added webhook "${data.name}"` : (data.error || 'Failed')); loadWebhooks();
    }

    async function loadAnalytics() {
      const sum = await (await fetch(`/api/stations/${currentShortcode}/analytics/summary?days=7`)).json();
      document.getElementById('kpi-active').textContent = sum.active_listeners ?? 0;
      document.getElementById('kpi-sessions').textContent = sum.total_sessions ?? 0;
      document.getElementById('kpi-unique').textContent = sum.unique_ips ?? 0;
      document.getElementById('kpi-avg').textContent = `${sum.avg_session_secs ?? 0}s`;
      const top = await (await fetch(`/api/stations/${currentShortcode}/analytics/top-songs?days=30`)).json();
      document.getElementById('top-songs-rows').innerHTML = top.length
        ? top.map((t) => `<tr><td>${t.stream_title}</td><td>${t.play_count}</td><td>${Number(t.avg_listeners).toFixed(1)}</td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No playback stats yet.</td></tr>';
      const reacts = await (await fetch(`/api/stations/${currentShortcode}/analytics/reactions`)).json();
      document.getElementById('react-rows').innerHTML = reacts.length
        ? reacts.map((r) => `<tr><td>${r.stream_title}</td><td>${r.likes}</td><td>${r.dislikes}</td><td><strong>${r.score}</strong></td></tr>`).join('')
        : '<tr><td colspan="4" class="muted">No listener reactions yet.</td></tr>';
    }

    async function loadApiKeys() {
      const res = await fetch('/api/auth/keys', { headers: authHeaders() });
      if (!res.ok) return;
      const list = await res.json();
      document.getElementById('key-rows').innerHTML = list.length
        ? list.map((k) => `<tr><td>${k.name}</td><td><code>${k.key_prefix}...</code></td><td>${k.role}</td></tr>`).join('')
        : '<tr><td colspan="3" class="muted">No API keys created.</td></tr>';
    }
    async function createApiKey() {
      const name = document.getElementById('key-name').value.trim();
      const res = await fetch('/api/auth/keys', {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ name }),
      });
      const data = await res.json();
      if (res.ok && data.secret) {
        const box = document.getElementById('new-key-box');
        box.textContent = `Save this API Key now (shown once):\nX-API-Key: ${data.secret}`;
        box.style.display = 'block';
        loadApiKeys();
      } else toast(data.error || 'Failed to create API key');
    }
    async function downloadBackup() {
      const res = await fetch('/api/system/backup', { headers: authHeaders() });
      if (!res.ok) return toast('Unauthorized or backup failed');
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a'); a.href = url; a.download = 'rustcast-backup.json'; a.click();
    }
    async function restoreBackup() {
      const input = document.getElementById('restore-file');
      if (!input.files.length) return toast('Select a rustcast-backup.json file first.');
      const text = await input.files[0].text();
      const res = await fetch('/api/system/restore', {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }), body: text,
      });
      const data = await res.json();
      toast(res.ok ? `Restored ${data.stations_restored} station(s), ${data.playlists_restored} playlist(s).` : (data.error || 'Restore failed'));
      if (res.ok) loadStations();
    }
    async function loadAuditLogs() {
      const list = await (await fetch('/api/system/audit-logs?limit=25')).json();
      document.getElementById('audit-rows').innerHTML = list.length
        ? list.map((l) => `<tr><td>${l.actor}</td><td><code>${l.action}</code></td><td>${l.target}</td><td class="muted">${l.details}</td></tr>`).join('')
        : '<tr><td colspan="4" class="muted">No audit logs yet.</td></tr>';
    }

    async function createStation() {
      const res = await fetch('/api/stations', {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          name: document.getElementById('new-name').value.trim(),
          shortcode: document.getElementById('new-shortcode').value.trim(),
          bitrate_kbps: parseInt(document.getElementById('new-bitrate').value, 10) || 128,
        }),
      });
      const data = await res.json();
      toast(res.ok ? `Created station "${data.name}"` : (data.error || 'Failed'));
      if (res.ok) { currentShortcode = data.shortcode; loadStations(); }
    }

    async function switchEngine(engine) {
      const data = await (await fetch(`/api/stations/${currentShortcode}/engine/switch`, {
        method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }), body: JSON.stringify({ engine }),
      })).json();
      toast(data.message || JSON.stringify(data));
      document.getElementById('liq-script').style.display = 'none';
    }
    async function controlEngine(action) {
      const data = await (await fetch(`/api/stations/${currentShortcode}/engine/${action}`, { method: 'POST', headers: authHeaders() })).json();
      toast(data.message || JSON.stringify(data));
    }
    async function toggleScript() {
      const pre = document.getElementById('liq-script');
      if (pre.style.display === 'block') { pre.style.display = 'none'; return; }
      pre.textContent = await (await fetch(`/api/stations/${currentShortcode}/engine/config`)).text();
      pre.style.display = 'block';
    }

    refreshAuthLabel();
    loadHealth();
    loadStations();
  </script>
</body>
</html>
"#;
