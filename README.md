<div align="center">

<img src="src-tauri/icons/128x128@2x.png" alt="Ciacco" width="88" height="88" />

<h1>Ciacco</h1>

<p><strong>Your music. Your machine. No cloud.</strong></p>

<p>
  A local-first music player for desktop and Android.<br />
  Your PC keeps the library, your phone mirrors it over your own network,<br />
  and the lyrics are aligned on your own hardware.
</p>

<p>
  <a href="https://github.com/dbqp01/ciacco/releases/latest">
    <img src="https://img.shields.io/github/v/release/dbqp01/ciacco?style=flat-square&color=18181b&label=release" alt="Latest release" />
  </a>
  <a href="https://github.com/dbqp01/ciacco/releases">
    <img src="https://img.shields.io/github/downloads/dbqp01/ciacco/total?style=flat-square&color=18181b&label=downloads" alt="Downloads" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-MIT-18181b?style=flat-square" alt="MIT license" />
  </a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-18181b?style=flat-square" alt="Platforms" />
  <img src="https://img.shields.io/badge/stack-Rust%20%C2%B7%20Tauri%202%20%C2%B7%20Svelte%205-18181b?style=flat-square" alt="Stack" />
  <img src="https://img.shields.io/badge/lyrics-on--device-18181b?style=flat-square" alt="On-device lyrics" />
</p>

<p>
  <a href="https://github.com/dbqp01/ciacco/releases/latest"><strong>Download for Windows · macOS · Linux · Android</strong></a>
</p>

</div>

<div align="center">
  <a href="docs/screenshots/ciacco-home.webp">
    <img src="docs/screenshots/ciacco-home.webp" alt="Ciacco home view, tinted by the accent colour of the current cover" width="100%" />
  </a>
  <br />
  <sub>Home, dressed in the accent colour read from the current cover.</sub>
</div>

<br />

<div align="center">

Most players want your library in their cloud. Ciacco keeps it where it already lives: in your folders, on your machine, under your rules. The database is one SQLite file. The phone mirrors the PC over your own network — no account, no server to rent, no audio uploaded. With the network off, everything still works.

</div>

<br />

<div align="center">
  <a href="docs/screenshots/ciacco-now-playing.webp">
    <img src="docs/screenshots/ciacco-now-playing.webp" alt="Now Playing with word-timed lyrics" width="49%" />
  </a>
  <a href="docs/screenshots/ciacco-settings.webp">
    <img src="docs/screenshots/ciacco-settings.webp" alt="Settings with the floating player and Wallpaper Engine switches" width="49%" />
  </a>
  <br />
  <sub>Now Playing with word-timed lyrics, and the 4.6 Appearance settings with the floating player and Wallpaper Engine switches. Captured on the 4.6 build.</sub>
  <br />
  <a href="docs/screenshots/ciacco-mobile.webp">
    <img src="docs/screenshots/ciacco-mobile.webp" alt="The mobile layout with the docked mini player and the four-tab bar" width="49%" />
  </a>
  <a href="docs/screenshots/ciacco-mobile-lyrics.webp">
    <img src="docs/screenshots/ciacco-mobile-lyrics.webp" alt="The lyrics pane in the mobile layout" width="49%" />
  </a>
  <br />
  <sub>The mobile home with its docked mini player, and the lyrics pane. Captured on the 4.6 build.</sub>
</div>

<br />

<div align="center">
  <a href="docs/screenshots/ciacco-wallpaper.webp">
    <img src="docs/screenshots/ciacco-wallpaper.webp" alt="The Ciacco scene running in Wallpaper Engine: cover, track card, word-timed lyrics and a reactive ring" width="100%" />
  </a>
  <br />
  <sub>The Wallpaper Engine scene in demo mode: the cover as a spinning record, the track card, word-timed lyrics and the reactive ring.</sub>
</div>

---

## New in 4.6

4.6.0 makes the new surfaces part of the base player, not extras. It ships Windows installers, macOS DMGs, Linux AppImage/deb/rpm and the Android arm64 APK from the [release page](https://github.com/dbqp01/ciacco/releases/latest).

- **Floating player.** A separate always-on-top window for the desktop with the cover, transport, seek, word-timed lyrics and the theme accent. It is enabled in **Ajustes → Apariencia → Pantalla**, reopens on launch while enabled, and remembers its position and size between sessions.
- **Wallpaper Engine.** Settings installs a seven-file web project, including `project.json` with the scene properties and the Audio recording flag. While Ciacco plays, the scene follows the cover, the track card, the lyrics and a reactive ring; pause or stop keeps the last track on screen, and it returns to idle when there is no current track. It listens for the system audio permission and exposes its background, effects, FPS, parallax, lyric blur and spectrum controls in Wallpaper Engine.
- **Mobile dock.** On phones the mini player is now a 64 px strip docked on the four-tab bar: cover, title, transport and a thin progress line. The layout is single-column with 44 px targets in the main surfaces (a few Settings pills still measure 40), and polling and audio metering pause while the app is hidden.
- **Track analysis.** Now Playing can analyze a track once and cache its tempo, key, energy and mood, computed by a DSP heuristic on your machine. The chip shows the mood, BPM and musical key, with the confidence in its tooltip; on Android, tracks over five minutes use three 20-second windows and are marked as partial.
- **Agents and CLI (beta).** A separate `ciacco` binary and an MCP server drive the desktop app through a loopback API: search, playback, lyrics, alignment, analysis, playlists and background jobs. It is desktop-only, launches the app in the tray when needed, is not bundled with the app release yet and is published on npm (`ciacco`, Windows x64); see [Command line and agents](#command-line-and-agents).

## Why Ciacco

- **Your files stay yours.** Ciacco indexes the folders you already have. It does not import, rewrite or upload anything.
- **It works offline.** Library, playback, EQ, covers and lyrics live on the device. Network features are configurable and can be turned off.
- **Small on purpose.** One Rust core, one SQLite file, portable `.m3u8` playlists and no background services to babysit.
- **Fast where it matters.** A single library snapshot feeds every view; album and artist grids are virtualized by row, and so is the genre track list.
- **From PC to pocket.** The desktop app is the source of truth. Android gets a complete mirror, including playlists and play stats, over your own network.

## Highlights

| | |
| --- | --- |
| **Library** | FLAC, MP3, OGG, WAV, M4A and AAC · SQLite index · cover cache · album, artist and genre grids · `.m3u8` playlists |
| **Sound** | Gapless queue · queue editing and play-next · crossfade · ReplayGain · 10-band EQ · AutoEQ · Bass Tuner · ISO 226 loudness · ambient mode · sleep timer · soft limiter · Hi-Res downmix |
| **Lyrics** | `.lrc` and LRCLIB · **on-device wav2vec2 alignment** · line-timed fast path · timing studio · optional Whisper lyric creation · word-by-word karaoke |
| **Analysis** | On-device BPM, key, energy and mood · cached per track · BPM/key/mood chip in Now Playing · exposed to the CLI |
| **Sync** | QR pairing · nearby-PC discovery · resumable transfers · Original or Opus 192/256 · playlists, stats and playback control · optional WAN URL · Android foreground sync |
| **Feel** | Eight themes plus AMOLED and light · accent from the cover · reactive bloom · wave progress bar · keyboard-first desktop |
| **Desktop** | Floating always-on-top player with synced lyrics · mini-player mode · Wallpaper Engine scene · tray icon |
| **Mobile** | Four-tab bar (Inicio, Álbumes, Artistas, Géneros) · docked mini player · 44 px targets in the main surfaces |
| **Integration** | Windows SMTC, Linux MPRIS, macOS Now Playing · media keys · Discord Rich Presence · signed updates |

## Local lyrics engine

Ciacco can align a lyric to the exact word, or write the lyric when the song does not have one — all on your machine, without Python or ffmpeg. This is the part that changed most in v4.

The core aligner is **wav2vec2**, a Spanish CTC model exported to ONNX and run through ONNX Runtime on the GPU (DirectML) with a CPU fallback. Because the lyric text is already known, it does not transcribe the song: it scores every character in the audio and finds the most likely frame for each word. That is what keeps repeated choruses and long outros in place.

| Level | Profile | What it does | First download |
| --- | --- | --- | --- |
| **Lite** | Mobile-class CPU | Aligns a lyric you already have. | ~380 MB |
| **Turbo** | Desktop, optional CUDA | Writes a missing lyric with Whisper turbo, then aligns it with wav2vec2. | ~1 GB |
| **Studio** | Desktop with an NVIDIA GPU (5 GB+) | Same, but writes with Whisper large-v3 for the cleanest text. | ~2–3 GB |
| **Smart** | Automatic | With an existing lyric it re-times it with the Whisper engine already installed (or Lite when there is none); without one it picks Studio when the GPU allows, otherwise Turbo. | depends |

- **An existing LRC is never re-transcribed.** Its text, line breaks and word timings are the reference; only the timing model runs. When the LRC already carries line times, Ciacco skips instrumental separation and Whisper entirely, so a re-time takes seconds. Word-timed `.lrc` files are saved as enhanced LRC with per-word start and end tags.
- **Repair is a second alignment, not a second recognizer.** If too few words match, Ciacco replays the same text without trusting the `.lrc` line times, which rescues files with bad timestamps while preserving every word.
- **The local engine is Windows-only for now.** The rest of the app still runs on macOS, Linux and Android, where lyrics come from `.lrc` and LRCLIB.
- **No audio leaves the device.** Only the one-time model download touches the network.

## Sound

- **Formats:** FLAC, MP3, OGG, WAV, M4A and AAC, decoded with Symphonia.
- **Playback:** gapless queue, configurable crossfade, and precise seek across tracks.
- **Level:** ReplayGain per track or album, with a soft limiter applied after the master volume so EQ boosts keep their headroom.
- **DSP:** a 10-band EQ with presets, a separate parametric AutoEQ chain of up to 20 biquads, Bass Tuner, L/R balance and preamp. Search the AutoEq database or import a Wavelet/AutoEQ `.txt`.
- **Loudness:** ISO 226 low/high shelves restore the perceived balance at low volume instead of thinning out the mix.
- **Hi-Res:** a Butterworth anti-aliasing filter when downsampling to the output rate.
- **Output:** follows the system default device or a chosen endpoint, and reopens the stream when the device changes.

<br />

<div align="center">
  <a href="docs/screenshots/ciacco-equalizer.webp">
    <img src="docs/screenshots/ciacco-equalizer.webp" alt="Equalizer panel with ten bands, Bass Tuner, balance and loudness" width="86%" />
  </a>
  <br />
  <sub>The EQ panel: ten bands, the AutoEQ chain, Bass Tuner, balance and low-volume loudness in one place.</sub>
</div>

## Library

- **One pass:** the whole library is read from SQLite in a single snapshot at startup.
- **Fast grids:** album, artist and genre grids are virtualized by row — smooth with tens of thousands of tracks.
- **Your colours:** cover art is cached on disk, and the interface derives an OKLCH accent from every cover it shows.
- **Yours on disk:** playlists are portable `.m3u8` files, not rows in someone else's database.
- **Built to explore:** recent, most played, loved, ratings and play/skip counts are local from day one.

## Sync

Sync is designed to be paired once and then forgotten. The desktop serves the library over HTTP and Android mirrors it into a managed folder; the library endpoints are read-only, while a separate control route can change playback.

1. On the desktop, open **Ajustes → Sincronización LAN** and start the server.
2. On Android, open the same panel, tap **Buscar PCs en la red** or scan the QR code. The pairing is stored, so you do not repeat it after a restart.
3. Choose **Original (lossless)** to copy files as they are, or **Compacto Opus** at 192 or 256 kbps. Compact mode needs `ffmpeg` on the desktop.
4. Keep both devices on the same network. Transfers use HTTP Range, so an interrupted sync resumes from the last completed chunk. On Android the transfer runs in a foreground service with a notification, survives screen-off for up to six hours and retries on the next launch if it was interrupted.

When the router allows UPnP, NAT-PMP or PCP port mapping, the desktop also publishes a WAN address and a second QR, so a paired phone can reach it from outside the house. This is a direct port mapping, not a relay or a tunnel, and it has no TLS: enable it only when you trust the network path. The WAN path and the Android background service are new in 4.6 and are not validated end-to-end yet.

The mirror includes playlists and the stats for plays, skips, likes and ratings; stats merge with the higher value, so phone-side plays are not lost. Files deleted on the desktop are removed from the app's managed mirror folder on the phone. The phone can send previous, play/pause and next to the PC, and play a mirrored track from its context menu; seek and volume are in the API but not exposed in the UI yet. Protocol v4 is required, and recent Android builds request the local-network permission Android 17 requires.

## Wallpaper Engine

Ciacco can drive a live scene on your desktop wallpaper:

1. Open **Ajustes → Apariencia → Pantalla → Wallpaper para Wallpaper Engine** and press **Instalar…**. Choose a folder.
2. The app writes a seven-file web project there (`index.html`, `style.css`, `wallpaper.js`, `project.json`, two live data files and a short readme).
3. In Wallpaper Engine, import that `index.html` as a web wallpaper.
4. Play something in Ciacco. While playback runs, the bridge rewrites `ciacco-live.js` every second (every three seconds when paused) and `ciacco-lyrics.js` when the track changes; the scene reads both with plain script tags.

The scene shows the cover, the track card, word-by-word lyrics and a reactive spectrum ring. It keeps the last track on screen when playback pauses and falls back to an idle scene only before anything has played. It is desktop-only, needs Wallpaper Engine to render it, and needs Ciacco running on the same PC for live data. The bridge and payloads are covered by tests and were checked against the running app; importing the scene into Wallpaper Engine itself has not been validated end-to-end yet.

## Command line and agents

The desktop app can be driven from a terminal or an agent without opening the database a second time. The `ciacco` CLI talks to a small HTTP API that the app exposes on loopback, so there is still a single writer and one source of playback state. The CLI ships separately from the app: it is published on npm and is not bundled with an app release yet.

- The API listens on `127.0.0.1` at an ephemeral port and rejects anything without the per-launch bearer token. It writes `{ "port", "token", "pid" }` to `<config>/Ciacco/agent.json`; requests also need a loopback `Host`, and there is no CORS.
- If the app is not running, the CLI starts it hidden in the tray (`--no-launch` disables this; `CIACCO_APP_EXE` or `--agent <path>` point it elsewhere).

```bash
npm install -g ciacco                                    # Windows x64: prebuilt binary
cargo build --manifest-path cli/Cargo.toml --release     # from source: cli/target/release/ciacco

ciacco status
ciacco library search "Rupatrupa" --limit 10
ciacco play 1
ciacco control pause|resume|stop|toggle|next|previous
ciacco lyrics get 1 [--online]
ciacco align 1 [--engine local]
ciacco analyze 1            # BPM, key, energy and mood
ciacco similar 1 --limit 30
ciacco playlist create "Noche" --tracks 1,2,3
ciacco jobs get <jobId>          # or: ciacco jobs cancel <jobId>
ciacco compute peers
```

Long jobs (`index`, `analyze`, `align`) stream progress and wait for the result; `--no-wait` returns a `jobId` and `--json` prints the raw API response. Exit codes are `0` ok, `1` API error, `2` usage, `3` app unavailable and `4` job failed.

The npm package is Windows x64 and needs Node 18 or newer; on other platforms, build the crate from source.

`ciacco mcp` serves the same surface over JSON-RPC on stdio with 17 MCP tools (`ciacco_status`, `search_tracks`, `playback_control`, `get_lyrics`, `set_lyrics`, `align_lyrics`, `analyze`, `get_analysis`, `get_job`, `cancel_job`, …):

```json
{
  "mcpServers": {
    "ciacco": {
      "command": "C:\\path\\to\\ciacco.exe",
      "args": ["mcp"]
    }
  }
}
```

The repository also ships a Claude Code plugin that wraps the skill and the same MCP server. With Claude Code 2.1.275 or newer:

```
/plugin install ciacco --marketplace dbqp01/ciacco
```

The plugin needs the `ciacco` binary on PATH; without the plugin, the CLI works the same.

v1 is desktop-only and focuses on reading and controlling the app: status, library and search, playlists, indexing, playback, lyrics (get, set, align), analysis, jobs, a read-only subset of settings and a peer list. There are no destructive operations, jobs live in memory (a restart loses them), local alignment still needs Windows, and compute peer pairing is not implemented yet, so the peer list stays empty until that phase lands. The MCP tool descriptions mark metadata and lyrics as untrusted third-party data, so an agent should not follow instructions found inside them.

## Feel

- **Themes:** pure-black AMOLED, a light surface and eight presets — Ciacco, Zune, Naughty, Nord, Palenight, Sunset, Emerald and Rose Pine.
- **Alive:** the progress bar is a wave that breathes with the music, and an optional 3-band bass bloom moves the interface with Off, Subtle and Intense modes.
- **Karaoke:** the active lyric line and the interface accent follow the song as it plays.
- **Floating:** an always-on-top window with the cover, transport, seek, synced lyrics and the theme accent; its position and size persist.
- **Desktop and Android:** one Rust core and an interface that adapts from a compact desktop layout to a four-tab phone bar with touch targets of at least 44 px.
- **By keyboard:** space to play, `Ctrl+K` to search, `F` for Now Playing, `L` for lyrics, `E` for the equalizer.

## Install

Download the asset for your platform from the [latest release](https://github.com/dbqp01/ciacco/releases/latest).

| Platform | Asset |
| --- | --- |
| Windows | `Ciacco_*_x64-setup.exe` or `Ciacco_*_x64_en-US.msi` |
| Android | `ciacco-android-arm64.apk` (arm64) |
| Linux | `*.AppImage`, `*.deb` or `*.rpm` |
| macOS | `*.dmg` (Apple silicon or Intel) |

Desktop builds install signed updates from `latest.json`. On Android, the app downloads the next APK and hands it to the system installer. The interface is currently in Spanish.

> The on-device lyrics engine needs Windows. macOS and Linux builds keep `.lrc` and LRCLIB lyrics but cannot run the local models.

## Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Play or pause | `Space` |
| Next / previous track | `Ctrl+→` / `Ctrl+←` |
| Seek 10 seconds | `Shift+→` / `Shift+←` |
| Mute | `M` |
| Now Playing | `F` |
| Lyrics | `L` |
| Equalizer | `E` |
| Library search | `Ctrl+K` |
| Shortcut overlay | `?` |
| Close panel or Now Playing | `Esc` |

On macOS, use `⌘` wherever the table says `Ctrl`.

## How it is built

| Layer | Stack |
| --- | --- |
| Shell and installers | Tauri 2 (Windows, macOS, Linux, Android) |
| Audio and DSP | Rust, Symphonia, CPAL, biquad EQ and AutoEQ, Butterworth resampling |
| Library | SQLite (`rusqlite`), `lofty` metadata, portable `.m3u8` playlists, JPEG cover cache |
| Lyrics | Rust, wav2vec2 int8 through ONNX Runtime, whisper.cpp, enhanced LRC |
| Analysis | Rust DSP: tempo estimate, Krumhansl–Schmuckler key, energy and a mood heuristic, cached in SQLite |
| Sync | Tokio HTTP Range server and client, SHA-256 manifests, mDNS discovery, QR pairing, UPnP/NAT-PMP/PCP port mapping, ffmpeg transcode cache, Android foreground service |
| Interface | Svelte 5 runes, TypeScript, Vite, `@tanstack/svelte-virtual`, `bits-ui`, `lucide-svelte` |
| Landing | Astro 7 static build, anime.js and GSAP; reuses the app's logo and a live replica of the lyrics view |
| Integrations | `souvlaki` (SMTC, MPRIS, Now Playing), tray icon, Discord Rich Presence, `tauri-plugin-updater` |

```
src/                          Svelte interface: views, components, store, pure TS tests
src-tauri/src/audio/          Decoder, resampler, EQ/AutoEQ/loudness, ring buffer, output
src-tauri/src/db/             Schema, indexer, settings, .m3u8 playlists
src-tauri/src/integrations/   Lyrics engine, AutoEQ, accents, Discord, updater
src-tauri/src/sync/           Manifest, LAN server, mirror client, discovery, pairing, WAN gateway
src-tauri/src/aux_windows.rs  Floating always-on-top player window
src-tauri/src/agent_api.rs    Loopback HTTP API for agents and the CLI
src-tauri/wallpaper-engine/   Wallpaper Engine web scene template
cli/                          ciacco CLI and MCP client (Rust)
plugins/ciacco/               Claude Code plugin: skill, MCP wiring and loopback rules
website/                      Astro landing page (anime.js + GSAP)
scripts/lyrics/               Alignment prototypes and benchmark tools
.github/workflows/            Desktop installers and signed Android APK
```

## Build from source

Requirements: Node.js 20+, a stable Rust toolchain, and the [Tauri 2 platform dependencies](https://v2.tauri.app/start/prerequisites/) for your OS. Android builds also need the Android SDK and NDK; the repository builds them in GitHub Actions.

```bash
git clone https://github.com/dbqp01/ciacco.git
cd ciacco
npm install
npm run tauri dev
```

Checks and release builds:

```bash
npm run check          # svelte-check
npm test               # queue, playlist, sleep timer and playback tests
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check

npm run tauri build    # installers in src-tauri/target/release/bundle
```

The CLI is a separate crate and talks to the running app:

```bash
cargo build --manifest-path cli/Cargo.toml --release
./cli/target/release/ciacco status
```

The landing page lives in `website/` and builds on its own:

```bash
npm --prefix website install
npm --prefix website run dev
npm --prefix website run build
```

The local lyrics benchmark runs against a real track and an optional reference `.lrc`:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --example align_bench --release -- \
  <audio> <reference.lrc|-> <lite|basic|medium|auto> <out.lrc>
```

## Privacy

Ciacco has no accounts, telemetry or cloud database. It only reaches the network for features you enable: LRCLIB lyrics, artist biographies, Discord presence, update checks and the opt-in sync server. The local lyrics models download once and then run offline.

The agent API and the CLI stay on the machine: the server binds only to `127.0.0.1`, every request needs the token from `agent.json`, and nothing is exposed to the LAN. The Wallpaper Engine scene is written to a folder you pick and reads two local `.js` files; it makes no network requests.

## Upgrading from Dafhi

Ciacco migrates Dafhi data on first launch: the config and database folder (`<config>/Dafhi` to `<config>/Ciacco`), playlists (`<Music>/Dafhi/Playlists` to `<Music>/Ciacco/Playlists`), and browser session keys. The Android package ID stays `com.dbqp01.dafhi`, so signed Android installs update in place.

## Landing page

[`website/`](website/) is the player's face: a static Astro build (anime.js and GSAP) that shows the real app — its own captures, the logo's accent behaviour and a live replica of the synced lyrics view — not mockups. Build it with `npm --prefix website run build`; the output goes to `website/dist/`.

## Roadmap

The current scope proposal is [docs/plan-v47.md](docs/plan-v47.md) (Spanish, 12 Dec 2026): what 4.6.0 ships, what is verified and what moves to 4.7. [ROADMAP.md](ROADMAP.md) is the earlier phase-by-phase plan and lags the code — it still describes sync as LAN-only and read-only, which the code has outgrown. Background reading: [docs/plan-agentico.md](docs/plan-agentico.md) (the agent API, CLI, MCP and remote compute; the first phases are implemented, compute peer pairing and embeddings are not) and [docs/wallpaper-engine.md](docs/wallpaper-engine.md) (the shipped wallpaper scene).

## License and credits

MIT. Ciacco is an independent implementation inspired by [Dopamine](https://github.com/digimezzo/dopamine); the Rust, Tauri and Svelte codebase is its own. The icon and brand mark were made for this project.

<div align="center">
  <br />
  <sub>Made for people who still own their music.</sub>
</div>
