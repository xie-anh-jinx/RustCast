//! Spotify-like Public Station UI (matching app-web3radio's neuromorphic fuchsia/violet design),
//! Embeddable Player Widget, Weekly Schedule Page, and M3U/PLS playlist generators.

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

/// Renders the Spotify-like Public Station Page (`/public/:shortcode`) modeled after `app-web3radio`.
pub fn render_public_station_page(station: &StationConfig) -> String {
    let name = escape_html(&station.name);
    let desc = escape_html(&station.description);
    let shortcode = escape_html(&station.shortcode);
    let mount = escape_html(&station.mount_path);
    let bitrate = station.bitrate_kbps;

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{name} — RustCast Radio</title>
  <style>
    :root {{
      --bg-primary: #18181b;
      --bg-secondary: #09090b;
      --surface: #18181b;
      --surface-2: #27272a;
      --shadow-dark: #000000;
      --shadow-light: #27272a;
      --border: rgba(63, 63, 70, 0.45);
      --text: #fafafa;
      --muted: #a1a1aa;
      --dim: #71717a;
      --fuchsia: #c026d3;
      --violet: #7c3aed;
      --emerald: #10b981;
      --red: #ef4444;
    }}
    * {{ box-sizing: border-box; }}
    html, body {{
      margin: 0;
      padding: 0;
      font-family: 'Roboto', system-ui, -apple-system, Segoe UI, sans-serif;
      background: linear-gradient(145deg, var(--bg-primary), var(--bg-secondary));
      color: var(--text);
      min-height: 100vh;
    }}
    /* Neuromorphic surfaces (app-web3radio style) */
    .neu-raised {{
      background: linear-gradient(145deg, var(--bg-primary), var(--bg-secondary));
      box-shadow: 6px 6px 12px var(--shadow-dark), -6px -6px 12px var(--shadow-light);
      border: 1px solid var(--border);
    }}
    .neu-inset {{
      background: linear-gradient(145deg, var(--bg-secondary), var(--bg-primary));
      box-shadow: inset 4px 4px 8px var(--shadow-dark), inset -4px -4px 8px var(--shadow-light);
      border: 1px solid rgba(39, 39, 42, 0.6);
    }}
    .neu-flat {{
      background: linear-gradient(145deg, var(--bg-primary), var(--bg-secondary));
      border: 1px solid var(--border);
    }}
    .grad-accent {{
      background: linear-gradient(45deg, var(--fuchsia), var(--violet));
    }}
    .btn {{
      border: none;
      color: #fff;
      cursor: pointer;
      font-weight: 600;
      border-radius: 10px;
      transition: transform 140ms ease, opacity 140ms ease, background 140ms ease;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 0.45rem;
      text-decoration: none;
      font-size: 0.85rem;
    }}
    .btn:hover {{ transform: translateY(-1px); opacity: 0.94; }}
    .btn:active {{ transform: translateY(1px); }}
    .btn-ghost {{
      background: rgba(39, 39, 42, 0.7);
      border: 1px solid var(--border);
      color: var(--text);
      padding: 0.5rem 0.85rem;
    }}
    .btn-ghost:hover {{ background: #3f3f46; }}

    /* Top Header */
    header.topbar {{
      position: sticky;
      top: 0;
      z-index: 40;
      height: 64px;
      padding: 0 1rem;
      background: rgba(24, 24, 27, 0.94);
      backdrop-filter: blur(18px);
      border-bottom: 1px solid var(--border);
      display: flex;
      align-items: center;
      gap: 1rem;
    }}
    .brand-wrap {{
      display: flex;
      align-items: center;
      gap: 0.65rem;
      width: 196px;
      flex-shrink: 0;
    }}
    .brand-logo {{
      width: 38px;
      height: 38px;
      border-radius: 999px;
      display: grid;
      place-items: center;
      font-weight: 900;
      font-size: 1rem;
      color: #fff;
      box-shadow: 0 6px 18px rgba(192, 38, 211, 0.35);
    }}
    .brand-title {{ font-weight: 800; font-size: 1.05rem; letter-spacing: -0.02em; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}

    /* Global Header Audio Pill */
    .header-player {{
      display: flex;
      align-items: center;
      gap: 0.7rem;
      padding: 5px 14px 5px 6px;
      border-radius: 999px;
    }}
    .play-circle {{
      width: 38px;
      height: 38px;
      border-radius: 999px;
      border: none;
      color: #fff;
      cursor: pointer;
      display: grid;
      place-items: center;
      box-shadow: 0 4px 14px rgba(192, 38, 211, 0.4);
      transition: transform 140ms ease;
    }}
    .play-circle:hover {{ transform: scale(1.05); }}
    .eq-bars {{ display: flex; align-items: flex-end; gap: 3px; height: 12px; margin-top: 2px; }}
    .eq-bar {{
      width: 3px;
      height: 4px;
      border-radius: 999px;
      background: #d946ef;
      opacity: 0.45;
      transition: height 150ms ease;
    }}
    .eq-playing .eq-bar {{
      opacity: 1;
      animation: eqBounce 0.9s infinite ease-in-out;
    }}
    .eq-playing .eq-bar:nth-child(2) {{ animation-delay: 0.15s; animation-duration: 0.75s; }}
    .eq-playing .eq-bar:nth-child(3) {{ animation-delay: 0.3s; animation-duration: 1.05s; }}
    .eq-playing .eq-bar:nth-child(4) {{ animation-delay: 0.45s; animation-duration: 0.8s; }}
    .eq-playing .eq-bar:nth-child(5) {{ animation-delay: 0.6s; animation-duration: 0.95s; }}
    @keyframes eqBounce {{
      0%, 100% {{ height: 3px; }}
      50% {{ height: 12px; }}
    }}
    .search-box {{
      flex: 1;
      max-width: 440px;
      position: relative;
    }}
    .search-box input {{
      width: 100%;
      height: 38px;
      border-radius: 12px;
      padding: 0 2.4rem 0 0.9rem;
      color: var(--text);
      font-size: 0.86rem;
      outline: none;
    }}
    .search-box input:focus {{ border-color: rgba(192, 38, 211, 0.6); }}
    .search-icon {{
      position: absolute;
      right: 12px;
      top: 50%;
      transform: translateY(-50%);
      color: var(--dim);
      font-size: 0.85rem;
      pointer-events: none;
    }}
    .top-right {{
      margin-left: auto;
      display: flex;
      align-items: center;
      gap: 0.75rem;
    }}
    .listener-pill {{
      display: inline-flex;
      align-items: center;
      gap: 0.4rem;
      font-size: 0.78rem;
      color: var(--muted);
      padding: 0.35rem 0.7rem;
      border-radius: 999px;
      background: rgba(39, 39, 42, 0.6);
      border: 1px solid var(--border);
    }}
    .dot {{
      width: 8px; height: 8px; border-radius: 999px; background: var(--dim);
    }}
    .dot.live {{ background: var(--emerald); box-shadow: 0 0 8px var(--emerald); animation: pulse 1.6s infinite; }}
    @keyframes pulse {{ 0%, 100% {{ opacity: 1; }} 50% {{ opacity: 0.4; }} }}

    /* 3-Column App Shell */
    .shell {{
      display: flex;
      min-height: calc(100vh - 64px);
      padding-bottom: 80px;
    }}
    aside.left-nav {{
      width: 210px;
      flex-shrink: 0;
      background: var(--bg-primary);
      border-right: 1px solid var(--border);
      padding: 1rem 0.6rem;
      display: flex;
      flex-direction: column;
      justify-content: space-between;
      position: sticky;
      top: 64px;
      height: calc(100vh - 128px);
    }}
    .nav-list {{ list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.35rem; }}
    .nav-item {{ position: relative; }}
    .nav-item button {{
      width: 100%;
      background: transparent;
      border: none;
      color: var(--dim);
      display: flex;
      align-items: center;
      gap: 0.7rem;
      padding: 0.55rem 0.65rem;
      border-radius: 10px;
      cursor: pointer;
      font-size: 0.87rem;
      font-weight: 500;
      transition: color 140ms ease, background 140ms ease;
    }}
    .nav-item button:hover {{ color: #e4e4e7; background: rgba(39, 39, 42, 0.45); }}
    .nav-item button.active {{ color: #fff; font-weight: 600; }}
    .nav-item button.active::before {{
      content: "";
      position: absolute;
      left: -8px;
      top: 8px;
      bottom: 8px;
      width: 5px;
      border-radius: 999px;
      background: var(--fuchsia);
    }}
    .nav-ico {{
      width: 30px;
      height: 30px;
      border-radius: 8px;
      display: grid;
      place-items: center;
      background: var(--surface-2);
      color: #fff;
      font-size: 0.85rem;
      flex-shrink: 0;
    }}
    .nav-item button.active .nav-ico {{
      background: linear-gradient(45deg, var(--fuchsia), var(--violet));
    }}
    .mode-badge {{
      display: inline-block;
      font-size: 0.68rem;
      font-weight: 700;
      letter-spacing: 0.06em;
      padding: 0.22rem 0.6rem;
      border-radius: 999px;
      background: rgba(192, 38, 211, 0.16);
      color: #e879f9;
      border: 1px solid rgba(192, 38, 211, 0.35);
    }}

    /* Main Content */
    main.content {{
      flex: 1;
      min-width: 0;
      padding: 1.25rem;
    }}
    .tab-pane {{ display: none; }}
    .tab-pane.active {{ display: block; }}

    /* Hero Banner */
    .hero-banner {{
      border-radius: 16px;
      padding: 1.75rem 1.6rem;
      background: linear-gradient(90deg, #701a75 0%, #5b21b6 55%, #4c1d95 100%);
      position: relative;
      overflow: hidden;
      margin-bottom: 1.25rem;
      box-shadow: 0 14px 30px rgba(0, 0, 0, 0.45);
    }}
    .hero-banner::after {{
      content: "";
      position: absolute;
      right: -25px;
      top: -25px;
      width: 170px;
      height: 170px;
      border-radius: 999px;
      border: 8px solid rgba(255,255,255,0.09);
      pointer-events: none;
    }}
    .hero-banner h1 {{ margin: 0; font-size: 1.75rem; font-weight: 900; line-height: 1.15; }}
    .hero-banner p {{ margin: 0.45rem 0 1rem; color: rgba(255,255,255,0.75); font-size: 0.9rem; max-width: 520px; }}

    /* Dashboard Grid */
    .dash-grid {{
      display: grid;
      grid-template-columns: 2fr 1fr;
      gap: 1rem;
      margin-bottom: 1rem;
    }}
    .card {{
      border-radius: 16px;
      padding: 1.25rem;
      margin-bottom: 1rem;
    }}
    .np-hero {{
      position: relative;
      overflow: hidden;
      min-height: 250px;
      display: flex;
      flex-direction: column;
      justify-content: space-between;
      border-radius: 16px;
      padding: 1.4rem;
    }}
    .np-hero-bg {{
      position: absolute;
      inset: 0;
      background-size: cover;
      background-position: center;
      opacity: 0.18;
      filter: blur(2px);
    }}
    .np-hero-overlay {{
      position: absolute;
      inset: 0;
      background: linear-gradient(to top, #09090b 10%, rgba(24,24,27,0.75) 60%, rgba(24,24,27,0.4) 100%);
    }}
    .np-hero-inner {{ position: relative; z-index: 2; }}
    .live-tag {{
      display: inline-flex;
      align-items: center;
      gap: 0.4rem;
      font-size: 0.72rem;
      font-weight: 800;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      color: #f87171;
      margin-bottom: 0.45rem;
    }}
    .np-song-title {{ font-size: 1.85rem; font-weight: 900; margin: 0; line-height: 1.15; }}
    .np-song-artist {{ font-size: 1rem; color: var(--muted); margin: 0.3rem 0 0; font-weight: 500; }}
    .kpi-row {{ display: grid; grid-template-columns: 1fr 1fr; gap: 0.75rem; margin-top: 1.25rem; }}
    .kpi-box {{
      background: rgba(9, 9, 11, 0.68);
      backdrop-filter: blur(10px);
      border: 1px solid var(--border);
      border-radius: 12px;
      padding: 0.85rem 1rem;
    }}
    .kpi-label {{ font-size: 0.72rem; color: var(--dim); font-weight: 700; text-transform: uppercase; }}
    .kpi-value {{ font-size: 1.25rem; font-weight: 800; margin-top: 0.15rem; }}

    /* Right Sidebar */
    aside.right-rail {{
      width: 285px;
      flex-shrink: 0;
      padding: 1.25rem 1rem;
      position: sticky;
      top: 64px;
      height: fit-content;
    }}
    .rail-title {{ font-size: 0.98rem; font-weight: 700; margin: 0 0 0.7rem; }}
    .art-cover {{
      width: 100%;
      height: 180px;
      object-fit: cover;
      border-radius: 12px;
      border: 1px solid var(--border);
      background: var(--bg-secondary);
    }}
    .quick-list {{ list-style: none; padding: 0; margin: 0.6rem 0 0; display: flex; flex-direction: column; gap: 0.5rem; }}
    .quick-list a, .quick-list button {{
      width: 100%;
      justify-content: flex-start;
      padding: 0.65rem 0.85rem;
      border-radius: 12px;
      font-size: 0.84rem;
    }}
    .promo-card {{
      border-radius: 14px;
      padding: 1rem;
      margin-top: 1rem;
      color: #fff;
      box-shadow: 0 10px 24px rgba(124, 58, 237, 0.3);
    }}
    .promo-card h3 {{ margin: 0; font-size: 0.92rem; }}
    .promo-card p {{ margin: 0.35rem 0 0.75rem; font-size: 0.78rem; color: rgba(255,255,255,0.75); }}
    .promo-btn {{
      width: 100%;
      background: #fff;
      color: #18181b;
      padding: 0.55rem;
      border-radius: 10px;
      font-weight: 700;
      border: none;
      cursor: pointer;
    }}

    /* Tables */
    table {{ width: 100%; border-collapse: collapse; font-size: 0.86rem; margin-top: 0.5rem; }}
    th, td {{ text-align: left; padding: 0.65rem 0.5rem; border-bottom: 1px solid rgba(63,63,70,0.35); }}
    th {{ color: var(--dim); font-size: 0.75rem; text-transform: uppercase; letter-spacing: 0.05em; }}
    tr:hover td {{ background: rgba(255,255,255,0.02); }}
    #toast {{
      font-size: 0.84rem;
      color: #e879f9;
      min-height: 1.2rem;
      margin-bottom: 0.6rem;
    }}

    /* Fixed Bottom Spotify-like Player Bar */
    .bottom-bar {{
      position: fixed;
      left: 0;
      right: 0;
      bottom: 0;
      height: 66px;
      z-index: 45;
      background: rgba(24, 24, 27, 0.96);
      backdrop-filter: blur(18px);
      border-top: 1px solid var(--border);
      display: flex;
      align-items: center;
      padding: 0 1.25rem;
      gap: 1rem;
    }}
    .bar-left {{ display: flex; align-items: center; gap: 0.75rem; width: 32%; min-width: 0; }}
    .bar-thumb {{ width: 42px; height: 42px; border-radius: 8px; object-fit: cover; flex-shrink: 0; border: 1px solid var(--border); }}
    .bar-meta {{ min-width: 0; }}
    .bar-title {{ font-size: 0.85rem; font-weight: 700; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .bar-artist {{ font-size: 0.74rem; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .bar-center {{ flex: 1; display: flex; align-items: center; justify-content: center; gap: 0.85rem; }}
    .bar-right {{ width: 32%; display: flex; align-items: center; justify-content: flex-end; gap: 0.65rem; }}
    .vol-slider {{ width: 100px; accent-color: var(--fuchsia); cursor: pointer; }}

    @media (max-width: 1120px) {{
      aside.right-rail {{ display: none; }}
    }}
    @media (max-width: 820px) {{
      aside.left-nav {{ display: none; }}
      .dash-grid {{ grid-template-columns: 1fr; }}
      .search-box {{ display: none; }}
      .bar-right {{ display: none; }}
      .bar-left {{ width: 55%; }}
    }}
  </style>
</head>
<body>
  <audio id="global-audio" preload="none" crossorigin="anonymous" src="{mount}"></audio>

  <header class="topbar">
    <div class="brand-wrap">
      <div class="brand-logo grad-accent">RC</div>
      <div class="brand-title">{name}</div>
    </div>

    <div class="header-player neu-inset">
      <button class="play-circle grad-accent" id="hdr-play-btn" onclick="togglePlay()" title="Play / Pause Live Stream">&#9654;</button>
      <div>
        <div id="hdr-air-label" style="font-size:0.7rem;font-weight:800;letter-spacing:0.08em;color:#e4e4e7">OFFLINE</div>
        <div class="eq-bars" id="hdr-eq">
          <div class="eq-bar"></div><div class="eq-bar"></div><div class="eq-bar"></div><div class="eq-bar"></div><div class="eq-bar"></div>
        </div>
      </div>
    </div>

    <div class="search-box">
      <input type="text" id="global-search" class="neu-inset" placeholder="Search tracks, artists to request..." oninput="onSearchInput()" />
      <span class="search-icon">&#128269;</span>
    </div>

    <div class="top-right">
      <div class="listener-pill">
        <span class="dot" id="hdr-dot"></span>
        <span id="hdr-listeners">0 listeners</span>
      </div>
      <a class="btn grad-accent" style="padding:0.45rem 0.85rem" href="/public/{shortcode}/dj">Go Live (Web DJ)</a>
    </div>
  </header>

  <div class="shell">
    <!-- Left Sidebar -->
    <aside class="left-nav">
      <ul class="nav-list">
        <li class="nav-item"><button class="active" onclick="switchTab('dashboard', this)"><span class="nav-ico">&#9783;</span>Dashboard</button></li>
        <li class="nav-item"><button onclick="switchTab('library', this)"><span class="nav-ico">&#9835;</span>Music Library</button></li>
        <li class="nav-item"><button onclick="switchTab('history', this)"><span class="nav-ico">&#128337;</span>Recently Played</button></li>
        <li class="nav-item"><button onclick="switchTab('schedule', this)"><span class="nav-ico">&#128197;</span>Schedule</button></li>
        <li class="nav-item"><button onclick="switchTab('podcasts', this)"><span class="nav-ico">&#127897;</span>Podcasts</button></li>
        <li class="nav-item"><button onclick="switchTab('tipping', this)"><span class="nav-ico">&#128150;</span>Tip / Sawer</button></li>
        <li class="nav-item"><button onclick="window.location.href='/public/{shortcode}/dj'"><span class="nav-ico">&#127908;</span>Web DJ Studio</button></li>
      </ul>
      <div style="padding:0.5rem">
        <span class="mode-badge">RUSTCAST PUBLIC</span>
        <div style="margin-top:0.6rem;font-size:0.74rem;color:var(--dim)">{bitrate} kbps &bull; {mount}</div>
      </div>
    </aside>

    <!-- Main Center Content -->
    <main class="content">
      <div id="toast"></div>

      <!-- TAB: DASHBOARD -->
      <section id="pane-dashboard" class="tab-pane active">
        <div class="hero-banner">
          <h1 id="hero-heading">Welcome to {name}</h1>
          <p id="hero-sub">{desc}</p>
          <div style="display:flex;gap:0.65rem;flex-wrap:wrap">
            <button class="btn grad-accent" style="padding:0.6rem 1.2rem" onclick="togglePlay()" id="hero-play-btn">&#9654; Listen Live</button>
            <button class="btn btn-ghost" onclick="reactSong('like')">&#128077; Like Track</button>
            <button class="btn btn-ghost" onclick="reactSong('dislike')">&#128078; Dislike</button>
            <button class="btn btn-ghost" onclick="switchTab('tipping')">&#128150; Tip / Sawer</button>
          </div>
        </div>

        <div class="dash-grid">
          <div class="np-hero neu-raised">
            <video class="np-hero-bg" id="hero-art-video" src="/assets/lofi-girl.mp4" autoplay loop muted playsinline style="width:100%;height:100%;object-fit:cover"></video>
            <div class="np-hero-bg" id="hero-art-bg" style="display:none"></div>
            <div class="np-hero-overlay"></div>
            <div class="np-hero-inner">
              <div class="live-tag"><span class="dot" id="np-dot"></span><span id="np-mode-label">SYNCHRONIZING</span></div>
              <h2 class="np-song-title" id="np-title">Loading stream metadata...</h2>
              <p class="np-song-artist" id="np-artist">{name}</p>

              <div class="kpi-row">
                <div class="kpi-box">
                  <div class="kpi-label">Active Listeners</div>
                  <div class="kpi-value" id="kpi-listeners">0</div>
                </div>
                <div class="kpi-box">
                  <div class="kpi-label">Stream Quality</div>
                  <div class="kpi-value">{bitrate} kbps</div>
                </div>
              </div>
            </div>
          </div>

          <div class="card neu-raised" style="margin-bottom:0;display:flex;flex-direction:column;justify-content:space-between">
            <div>
              <h3 style="margin:0 0 0.75rem;font-size:1rem">Listen Externally</h3>
              <div style="display:flex;flex-direction:column;gap:0.55rem">
                <a class="btn btn-ghost" href="/public/{shortcode}/playlist.m3u">Download .M3U Playlist</a>
                <a class="btn btn-ghost" href="/public/{shortcode}/playlist.pls">Download .PLS Playlist</a>
                <a class="btn btn-ghost" href="/hls/{shortcode}/live.m3u8" target="_blank">HLS Stream (.m3u8)</a>
                <a class="btn btn-ghost" href="/api/nowplaying/azura/{shortcode}" target="_blank">NowPlaying JSON API</a>
              </div>
            </div>
            <div style="font-size:0.75rem;color:var(--dim);margin-top:0.85rem">Powered by RustCast &bull; Real-time SSE</div>
          </div>
        </div>

        <div class="card neu-raised">
          <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:0.5rem">
            <h3 style="margin:0;font-size:1.05rem">Request a Song</h3>
            <span style="font-size:0.8rem;color:var(--muted)">Click Request to queue into AutoDJ</span>
          </div>
          <table>
            <thead><tr><th>Artist</th><th>Title</th><th style="width:120px">Action</th></tr></thead>
            <tbody id="req-rows"><tr><td colspan="3" style="color:var(--dim)">Loading catalog...</td></tr></tbody>
          </table>
        </div>
      </section>

      <!-- TAB: MUSIC LIBRARY -->
      <section id="pane-library" class="tab-pane">
        <div class="card neu-raised">
          <h2 style="margin:0 0 0.25rem;font-size:1.25rem">Music Library &amp; Song Requests</h2>
          <p style="margin:0 0 0.9rem;color:var(--muted);font-size:0.85rem">Search and request tracks or play On-Demand</p>
          <table>
            <thead><tr><th>Artist</th><th>Title</th><th>Action</th></tr></thead>
            <tbody id="lib-rows"><tr><td colspan="3" style="color:var(--dim)">Loading library...</td></tr></tbody>
          </table>
        </div>
      </section>

      <!-- TAB: HISTORY -->
      <section id="pane-history" class="tab-pane">
        <div class="card neu-raised">
          <h2 style="margin:0 0 0.75rem;font-size:1.25rem">Recently Played</h2>
          <table>
            <thead><tr><th>Track</th><th>Mode</th></tr></thead>
            <tbody id="hist-rows"><tr><td colspan="2" style="color:var(--dim)">No history yet.</td></tr></tbody>
          </table>
        </div>
      </section>

      <!-- TAB: SCHEDULE -->
      <section id="pane-schedule" class="tab-pane">
        <div class="card neu-raised">
          <h2 style="margin:0 0 0.75rem;font-size:1.25rem">Weekly Broadcast Schedule</h2>
          <table>
            <thead><tr><th>Show / Playlist</th><th>Type</th><th>Hours</th></tr></thead>
            <tbody id="sched-rows"><tr><td colspan="3" style="color:var(--dim)">24/7 AutoDJ Rotation</td></tr></tbody>
          </table>
        </div>
      </section>

      <!-- TAB: PODCASTS -->
      <section id="pane-podcasts" class="tab-pane">
        <div class="card neu-raised">
          <h2 style="margin:0 0 0.75rem;font-size:1.25rem">Station Podcasts &amp; RSS</h2>
          <table>
            <thead><tr><th>Title</th><th>Author</th><th>RSS Feed</th></tr></thead>
            <tbody id="pod-rows"><tr><td colspan="3" style="color:var(--dim)">No podcasts published yet.</td></tr></tbody>
          </table>
        </div>
      </section>

      <!-- TAB: HYBRID TIP / SAWER -->
      <section id="pane-tipping" class="tab-pane">
        <div class="card neu-raised">
          <h2 style="margin:0 0 0.35rem;font-size:1.25rem">Tip / Sawer — Support Host &amp; Indie Artists</h2>
          <p style="margin:0 0 0.9rem;font-size:0.84rem;color:var(--muted)">
            Hybrid payments (Web3 EVM/Solana + QRIS / Saweria). <strong>95%</strong> goes directly to the Host or Independent Artist, <strong>5%</strong> platform fee.
          </p>
          <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(200px,1fr));gap:0.65rem;margin-bottom:0.75rem">
            <select id="tip-target-type" onchange="onTipTargetChange()" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem;border-radius:10px">
              <option value="dj">Tip Penyiar / Host (DJ)</option>
              <option value="artist">Tip Artist / Band Indie (Whitelisted Only)</option>
            </select>
            <select id="tip-recipient-select" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem;border-radius:10px"></select>
            <select id="tip-provider" onchange="updateTipPreview()" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem;border-radius:10px">
              <option value="qris">QRIS (IDR)</option>
              <option value="saweria">Saweria (IDR)</option>
              <option value="web3_evm">Web3 EVM (USDC / ETH)</option>
              <option value="web3_solana">Web3 Solana (SOL)</option>
            </select>
            <input type="number" id="tip-amount" value="25000" min="0.0001" step="any" oninput="updateTipPreview()" placeholder="Amount" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem;border-radius:10px" />
          </div>
          <div style="display:flex;gap:0.65rem;flex-wrap:wrap;margin-bottom:0.75rem">
            <input type="text" id="tip-sender" placeholder="Your Name" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem 0.75rem;border-radius:10px;min-width:170px" />
            <input type="text" id="tip-msg" placeholder="Message for the live broadcast (appears on OBS/YouTube/TikTok!)" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem 0.75rem;border-radius:10px;flex:1;min-width:220px" />
            <input type="text" id="tip-tx" placeholder="TX Hash / QRIS Ref (optional)" style="background:#09090b;color:#fafafa;border:1px solid #3f3f46;padding:0.5rem 0.75rem;border-radius:10px;min-width:190px" />
          </div>
          <div style="display:flex;align-items:center;justify-content:space-between;gap:0.75rem;flex-wrap:wrap">
            <div id="tip-split-preview" style="font-size:0.82rem;color:#c084fc">95% to Recipient · 5% Platform Fee</div>
            <button class="btn grad-accent" style="padding:0.55rem 1.25rem" onclick="sendTip()">Send Tip / Sawer</button>
          </div>
        </div>

        <div class="dash-grid">
          <div class="card neu-raised" style="margin-bottom:0">
            <h3 style="margin:0 0 0.65rem;font-size:1rem">Recent Tips</h3>
            <table>
              <thead><tr><th>From</th><th>To</th><th>Amount</th><th>Message</th></tr></thead>
              <tbody id="pub-tip-rows"><tr><td colspan="4" style="color:var(--dim)">Be the first to send a tip!</td></tr></tbody>
            </table>
          </div>
          <div class="card neu-raised" style="margin-bottom:0">
            <h3 style="margin:0 0 0.65rem;font-size:1rem">Top Supporters</h3>
            <table>
              <thead><tr><th>Supporter</th><th>Tips</th><th>Total</th></tr></thead>
              <tbody id="pub-sup-rows"><tr><td colspan="3" style="color:var(--dim)">No supporters yet.</td></tr></tbody>
            </table>
          </div>
        </div>
      </section>
    </main>

    <!-- Right Sidebar (Spotify-like Now Playing Rail) -->
    <aside class="right-rail">
      <div class="rail-title">Now Playing</div>
      <div class="card neu-raised" style="padding:1rem">
        <video class="art-cover" id="rail-art-video" src="/assets/lofi-girl.mp4" autoplay loop muted playsinline></video>
        <img class="art-cover" id="rail-art" style="display:none" alt="Artwork" />
        <div style="font-weight:700;margin-top:0.75rem;white-space:nowrap;overflow:hidden;text-overflow:ellipsis" id="rail-title">{name}</div>
        <div style="font-size:0.82rem;color:var(--muted);white-space:nowrap;overflow:hidden;text-overflow:ellipsis" id="rail-artist">Live Stream</div>
        <div style="display:flex;align-items:center;gap:0.45rem;margin-top:0.55rem;font-size:0.78rem;color:var(--dim)">
          <span class="dot" id="rail-dot"></span>
          <span id="rail-status">Connecting...</span>
        </div>
      </div>

      <div class="rail-title" style="margin-top:1.1rem">Quick Actions</div>
      <ul class="quick-list">
        <li><button class="btn neu-flat" onclick="switchTab('library')">&#9835; Browse &amp; Request Songs</button></li>
        <li><a class="btn neu-flat" href="/public/{shortcode}/schedule">&#128197; Full Schedule Page</a></li>
        <li><a class="btn neu-flat" href="/public/{shortcode}/embed" target="_blank">&#128250; Open Embed Widget</a></li>
        <li><a class="btn neu-flat" href="/">&#9881; Station Admin Panel</a></li>
      </ul>

      <div class="promo-card grad-accent">
        <h3>Embed This Radio</h3>
        <p>Drop a live Spotify-style RustCast player onto your website or blog in one click.</p>
        <button class="promo-btn" onclick="copyEmbed()">Copy Embed Iframe</button>
      </div>
    </aside>
  </div>

  <!-- Fixed Bottom Spotify-like Player Bar -->
  <div class="bottom-bar">
    <div class="bar-left">
      <video class="bar-thumb" id="bar-art-video" src="/assets/lofi-girl.mp4" autoplay loop muted playsinline></video>
      <img class="bar-thumb" id="bar-art" style="display:none" alt="" />
      <div class="bar-meta">
        <div class="bar-title" id="bar-title">{name}</div>
        <div class="bar-artist" id="bar-artist">Live Radio</div>
      </div>
    </div>

    <div class="bar-center">
      <button class="btn btn-ghost" style="padding:0.35rem 0.6rem" onclick="reactSong('like')" title="Like">&#128077;</button>
      <button class="play-circle grad-accent" id="bar-play-btn" onclick="togglePlay()">&#9654;</button>
      <button class="btn btn-ghost" style="padding:0.35rem 0.6rem" onclick="reactSong('dislike')" title="Dislike">&#128078;</button>
    </div>

    <div class="bar-right">
      <button class="btn btn-ghost" style="padding:0.35rem 0.55rem" id="mute-btn" onclick="toggleMute()">&#128266;</button>
      <input type="range" class="vol-slider" id="vol-slider" min="0" max="1" step="0.02" value="0.7" oninput="setVolume(this.value)" />
    </div>
  </div>

  <script>
    const shortcode = "{shortcode}";
    const mountPath = "{mount}";
    const audio = document.getElementById('global-audio');
    let isPlaying = false;
    let isMuted = false;

    function toast(msg) {{ document.getElementById('toast').textContent = msg; }}

    function switchTab(id, btn) {{
      document.querySelectorAll('.tab-pane').forEach((p) => p.classList.remove('active'));
      document.getElementById('pane-' + id).classList.add('active');
      if (btn) {{
        document.querySelectorAll('.nav-item button').forEach((b) => b.classList.remove('active'));
        btn.classList.add('active');
      }}
      if (id === 'history') loadHistory();
      if (id === 'schedule') loadSchedule();
      if (id === 'podcasts') loadPodcasts();
      if (id === 'tipping') loadTippingPublic();
    }}

    function updatePlayButtons() {{
      const icon = isPlaying ? '&#10074;&#10074;' : '&#9654;';
      document.getElementById('hdr-play-btn').innerHTML = icon;
      document.getElementById('bar-play-btn').innerHTML = icon;
      document.getElementById('hero-play-btn').innerHTML = isPlaying ? '&#10074;&#10074; Pause Stream' : '&#9654; Listen Live';
      document.getElementById('hdr-eq').className = 'eq-bars' + (isPlaying ? ' eq-playing' : '');
    }}

    function togglePlay() {{
      if (isPlaying) {{
        audio.pause();
        audio.removeAttribute('src');
        audio.load();
        isPlaying = false;
        updatePlayButtons();
      }} else {{
        audio.src = `${{mountPath}}?ts=${{Date.now()}}`;
        audio.volume = isMuted ? 0 : parseFloat(document.getElementById('vol-slider').value);
        audio.play().then(() => {{
          isPlaying = true;
          updatePlayButtons();
        }}).catch((e) => toast('Playback failed: ' + e.message));
      }}
    }}

    function setVolume(v) {{
      if (!isMuted) audio.volume = parseFloat(v);
    }}

    function toggleMute() {{
      isMuted = !isMuted;
      audio.volume = isMuted ? 0 : parseFloat(document.getElementById('vol-slider').value);
      document.getElementById('mute-btn').innerHTML = isMuted ? '&#128263;' : '&#128266;';
    }}

    function renderNP(np) {{
      const title = np.title || np.stream_title || np.station_name;
      const artist = np.artist || (np.is_live ? 'Live DJ' : np.station_name);
      const countTxt = `${{np.listener_count}} listener${{np.listener_count === 1 ? '' : 's'}}`;

      document.getElementById('np-title').textContent = title;
      document.getElementById('np-artist').textContent = artist;
      document.getElementById('rail-title').textContent = title;
      document.getElementById('rail-artist').textContent = artist;
      document.getElementById('bar-title').textContent = title;
      document.getElementById('bar-artist').textContent = artist;

      document.getElementById('kpi-listeners').textContent = np.listener_count;
      document.getElementById('hdr-listeners').textContent = countTxt;
      document.getElementById('hdr-air-label').textContent = np.is_online ? (np.is_live ? 'LIVE DJ' : 'ON AIR') : 'OFFLINE';
      document.getElementById('np-mode-label').textContent = np.is_online ? (np.is_live ? 'LIVE DJ SET' : 'ON AIR · AUTODJ') : 'OFFLINE';
      document.getElementById('rail-status').textContent = np.is_online ? countTxt : 'Station offline';
      document.getElementById('hero-heading').textContent = np.is_online ? 'Station is LIVE' : np.station_name;
      document.getElementById('hero-sub').textContent = np.is_online
        ? `Now playing: ${{np.stream_title}} · ${{countTxt}}`
        : '{desc}';

      ['hdr-dot', 'np-dot', 'rail-dot'].forEach((id) => {{
        document.getElementById(id).className = 'dot' + (np.is_online ? ' live' : '');
      }});
    }}

    const es = new EventSource(`/api/nowplaying/sse?station=${{encodeURIComponent(shortcode)}}`);
    es.onmessage = (ev) => {{
      try {{ renderNP(JSON.parse(ev.data)); loadHistory(); }} catch (_) {{}}
    }};

    let tipOptionsCache = null;
    async function loadTippingPublic() {{
      const [opts, tips, board] = await Promise.all([
        fetch(`/api/stations/${{shortcode}}/tips/options`).then((r) => r.json()).catch(() => null),
        fetch(`/api/stations/${{shortcode}}/tips`).then((r) => r.json()).catch(() => []),
        fetch(`/api/stations/${{shortcode}}/tips/leaderboard`).then((r) => r.json()).catch(() => []),
      ]);
      tipOptionsCache = opts;
      onTipTargetChange();
      updateTipPreview();
      document.getElementById('pub-tip-rows').innerHTML = tips.length
        ? tips.slice(0, 12).map((t) => `<tr><td><strong>${{t.sender_name}}</strong></td><td>${{t.recipient_name}}</td><td>${{t.amount_gross}} ${{t.currency}}</td><td style="color:var(--muted)">${{t.message || '—'}}</td></tr>`).join('')
        : '<tr><td colspan="4" style="color:var(--dim)">Be the first to send a tip!</td></tr>';
      document.getElementById('pub-sup-rows').innerHTML = board.length
        ? board.map((s) => `<tr><td><strong>${{s.sender_name}}</strong></td><td>${{s.tip_count}}</td><td>${{s.total_amount}} ${{s.currency}}</td></tr>`).join('')
        : '<tr><td colspan="3" style="color:var(--dim)">No supporters yet.</td></tr>';
    }}
    function onTipTargetChange() {{
      const kind = document.getElementById('tip-target-type').value;
      const sel = document.getElementById('tip-recipient-select');
      if (kind === 'artist') {{
        const list = tipOptionsCache?.indie_tracks || [];
        sel.innerHTML = list.length
          ? list.map((t) => `<option value="${{t.id}}">${{t.artist}} — ${{t.title}} (Indie)</option>`).join('')
          : '<option value="">No whitelisted independent tracks yet</option>';
      }} else {{
        const djs = tipOptionsCache?.djs || [];
        const liveName = tipOptionsCache?.live_dj_name || 'Live Host';
        sel.innerHTML = `<option value="">On-Air Host (${{liveName}})</option>`
          + djs.map((d) => `<option value="${{d.id}}">${{d.display_name}}</option>`).join('');
      }}
    }}
    function updateTipPreview() {{
      const prov = document.getElementById('tip-provider').value;
      const amt = parseFloat(document.getElementById('tip-amount').value) || 0;
      const cur = prov === 'web3_evm' ? 'USDC' : (prov === 'web3_solana' ? 'SOL' : 'IDR');
      const fee = +(amt * 0.05).toFixed(4);
      const net = +(amt - fee).toFixed(4);
      document.getElementById('tip-split-preview').textContent =
        `Split: ${{net}} ${{cur}} (95%) to Recipient · ${{fee}} ${{cur}} (5%) Platform Fee`;
    }}
    async function sendTip() {{
      const kind = document.getElementById('tip-target-type').value;
      const selVal = document.getElementById('tip-recipient-select').value;
      if (kind === 'artist' && !selVal) return toast('No whitelisted independent track selected');
      const prov = document.getElementById('tip-provider').value;
      const cur = prov === 'web3_evm' ? 'USDC' : (prov === 'web3_solana' ? 'SOL' : 'IDR');
      const res = await fetch(`/api/stations/${{shortcode}}/tips`, {{
        method: 'POST',
        headers: {{ 'Content-Type': 'application/json' }},
        body: JSON.stringify({{
          target_type: kind,
          dj_id: kind === 'dj' && selVal ? parseInt(selVal, 10) : null,
          track_id: kind === 'artist' ? parseInt(selVal, 10) : null,
          sender_name: document.getElementById('tip-sender').value.trim() || 'Listener',
          message: document.getElementById('tip-msg').value.trim(),
          provider: prov,
          currency: cur,
          amount_gross: parseFloat(document.getElementById('tip-amount').value) || 0,
          tx_reference: document.getElementById('tip-tx').value.trim() || null,
        }}),
      }});
      const data = await res.json();
      if (res.ok) {{
        toast(`Thank you! Tipped ${{data.amount_gross}} ${{data.currency}} to ${{data.recipient_name}}!`);
        document.getElementById('tip-msg').value = '';
        loadTippingPublic();
      }} else {{
        toast(data.error || 'Tip failed');
      }}
    }}
    const tipEs = new EventSource(`/api/stations/${{encodeURIComponent(shortcode)}}/tips/sse`);
    tipEs.onmessage = (ev) => {{
      try {{
        const t = JSON.parse(ev.data);
        toast(`💖 ${{t.sender_name}} tipped ${{t.amount_gross}} ${{t.currency}} to ${{t.recipient_name}}!`);
      }} catch (_) {{}}
    }};

    function onSearchInput() {{ loadRequests(); }}

    async function loadRequests() {{
      const q = document.getElementById('global-search').value.trim();
      const url = `/api/stations/${{shortcode}}/requests` + (q ? `?q=${{encodeURIComponent(q)}}` : '');
      const tracks = await (await fetch(url)).json();
      const html = tracks.length
        ? tracks.map((t) =>
            `<tr><td>${{t.artist}}</td><td><strong>${{t.title}}</strong></td><td><button class="btn grad-accent" style="padding:0.35rem 0.75rem" onclick="submitRequest(${{t.id}})">Request</button></td></tr>`
          ).join('')
        : '<tr><td colspan="3" style="color:var(--dim)">No requestable songs found.</td></tr>';
      document.getElementById('req-rows').innerHTML = html;
      document.getElementById('lib-rows').innerHTML = html;
    }}

    async function submitRequest(trackId) {{
      toast('Submitting request...');
      const res = await fetch(`/api/stations/${{shortcode}}/requests/${{trackId}}`, {{ method: 'POST' }});
      const data = await res.json();
      toast(data.message || data.error || 'Done');
    }}

    async function reactSong(reaction) {{
      const res = await fetch(`/api/stations/${{shortcode}}/reactions`, {{
        method: 'POST',
        headers: {{ 'Content-Type': 'application/json' }},
        body: JSON.stringify({{ reaction }}),
      }});
      const data = await res.json();
      toast(data.message || data.error || 'Thanks for voting!');
    }}

    async function loadHistory() {{
      const list = await (await fetch(`/api/stations/${{shortcode}}/history?limit=15`)).json();
      document.getElementById('hist-rows').innerHTML = list.length
        ? list.map((h) => `<tr><td>${{h.stream_title}}</td><td style="color:var(--muted)">${{h.is_live ? 'Live DJ' : 'AutoDJ'}}</td></tr>`).join('')
        : '<tr><td colspan="2" style="color:var(--dim)">No history yet.</td></tr>';
    }}

    async function loadSchedule() {{
      const list = await (await fetch(`/api/stations/${{shortcode}}/schedule`)).json();
      document.getElementById('sched-rows').innerHTML = list.length
        ? list.map((p) => `<tr><td><strong>${{p.name}}</strong></td><td>${{p.playlist_type}}</td><td style="color:var(--muted)">${{p.schedule_start_time || '24/7'}} ${{p.schedule_end_time ? '- ' + p.schedule_end_time : ''}}</td></tr>`).join('')
        : '<tr><td colspan="3" style="color:var(--dim)">24/7 AutoDJ Rotation</td></tr>';
    }}

    async function loadPodcasts() {{
      const list = await (await fetch(`/api/stations/${{shortcode}}/podcasts`)).json();
      document.getElementById('pod-rows').innerHTML = list.length
        ? list.map((p) => `<tr><td><strong>${{p.title}}</strong></td><td>${{p.author}}</td><td><a style="color:#e879f9" href="/public/${{shortcode}}/podcasts/${{p.id}}/rss" target="_blank">RSS XML</a></td></tr>`).join('')
        : '<tr><td colspan="3" style="color:var(--dim)">No podcasts published yet.</td></tr>';
    }}

    function copyEmbed() {{
      const code = `<iframe src="${{window.location.origin}}/public/${{shortcode}}/embed" frameborder="0" style="width:100%;height:110px;"></iframe>`;
      navigator.clipboard?.writeText(code);
      toast('Copied embed iframe snippet to clipboard!');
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
      background: #09090b; color: #fafafa; padding: 0.65rem;
    }}
    .box {{
      display: flex; align-items: center; gap: 0.75rem;
      background: linear-gradient(145deg, #18181b, #09090b);
      border: 1px solid rgba(63,63,70,0.5); border-radius: 14px; padding: 0.75rem;
      box-shadow: 4px 4px 10px #000, -3px -3px 8px #27272a;
    }}
    img, video {{ width: 56px; height: 56px; border-radius: 10px; object-fit: cover; }}
    .meta {{ flex: 1; min-width: 0; }}
    .title {{ font-weight: 700; font-size: 0.95rem; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: #e879f9; }}
    .sub {{ font-size: 0.8rem; color: #a1a1aa; }}
    audio {{ width: 100%; height: 34px; margin-top: 0.4rem; }}
  </style>
</head>
<body>
  <div class="box">
    <video src="/assets/lofi-girl.mp4" autoplay loop muted playsinline></video>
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
      background: linear-gradient(145deg, #18181b, #09090b); color: #fafafa; padding: 2rem 1rem; min-height: 100vh;
    }}
    .wrap {{ max-width: 820px; margin: 0 auto; }}
    .card {{
      background: linear-gradient(145deg, #18181b, #09090b);
      border: 1px solid rgba(63,63,70,0.5); border-radius: 16px; padding: 1.4rem;
      box-shadow: 6px 6px 12px #000, -6px -6px 12px #27272a;
    }}
    h1 {{ margin: 0 0 0.4rem; color: #e879f9; font-size: 1.45rem; }}
    .muted {{ color: #a1a1aa; font-size: 0.9rem; }}
    table {{ width: 100%; border-collapse: collapse; margin-top: 1rem; font-size: 0.9rem; }}
    th, td {{ text-align: left; padding: 0.6rem 0.5rem; border-bottom: 1px solid rgba(63,63,70,0.4); }}
    th {{ color: #a1a1aa; }}
    a {{ color: #e879f9; text-decoration: none; }}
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
