# Plan: reproductor flotante + wallpaper de Ciacco para Wallpaper Engine

## Contexto

Ciacco vive en una sola ventana: al minimizarla queda la barra de tareas / bandeja. Se quiere:

1. **Mini-reproductor flotante always-on-top**, persistente, con portada y letra sincronizada.
2. **Fondo de escritorio animado** con lo que suena en Ciacco, integrado **dentro de Wallpaper Engine** (decisión tomada; no se usa la técnica WorkerW, que en Windows 11 build 26300 tiene regresiones reportadas).

El estado de reproducción ya vive en Rust (`PlaybackState`, `get_playback_state` / `get_playback_progress`), así que ambas superficies pueden funcionar aunque la WebView principal esté oculta y suspendida en la bandeja (`set_webview_suspended` en `src-tauri/src/lib.rs`). Eso es lo que hace esto viable sin duplicar el motor.

Nota: el `MiniPlayer.svelte` existente es un **modo de la ventana principal**, no una ventana flotante; no se toca.

## Arquitectura

### A. Reproductor flotante (nativo Tauri)

- Segunda `WebviewWindow` de Tauri, `label = "floating-player"`: frameless, transparente, always-on-top, skip-taskbar, redimensionable, ~360×440 (mín. 280×200).
- `src/main.ts` elige el componente raíz según `getCurrentWindow().label`; `App.svelte` no cambia. En preview web (sin Tauri) siempre monta `App`.
- **Estado**: `src/lib/aux/aux-playback.svelte.ts` — clase con runas que hace polling de `get_playback_progress` (~30 Hz) y `get_playback_state` al cambiar `track_id` o al llegar el evento `playback-state-changed`. No importa `appStore` (evita cargar biblioteca/DB/init en la ventana auxiliar).
- **Controles**: comando Rust `aux_player_control` que reusa `emit_sync_control` (`src-tauri/src/lib.rs`). Ese camino ya despierta la ventana principal suspendida y aplica `toggle` / `next` / `previous` / `seek` sobre la cola real del frontend (`handleSyncControlEvent` en `app.svelte.ts`). No se duplica la lógica de cola.
- **Portada**: `CoverArt.svelte` (no depende del store). **Letra**: `getLyricsCmd(track, allowOnline, false)` con `allowOnline` del ajuste de letras online; línea activa con reloj de interpolación propio (`src/lib/aux/compact-lyrics.ts`, pura y testeable). Si no hay letra, muestra título sin letra.
- **Cierre**: X → comando `close_floating_player` (Rust cierra la ventana y emite `floating-player-closed` con wake). El store principal apaga `floatingPlayerEnabled` y persiste. Posición/tamaño en `localStorage` (mismo origen entre webviews) y clamp al monitor al abrir.
- Coste: un renderer WebView2 extra (~50–100 MB), creado solo al activarlo.
- Sin BloomCanvas ni medidores: fondo = portada difuminada + gradiente + karaoke (CSS). Evita tocar `after_main_window_hidden` y el gating de meters.

### B. Wallpaper (proyecto web para Wallpaper Engine)

- Página web vanilla (sin build, sin dependencias) que corre dentro de Wallpaper Engine.
- **Metadatos, portada y colores** con las APIs de WE: `wallpaperRegisterMediaPropertiesListener`, `wallpaperRegisterMediaThumbnailListener`, `wallpaperRegisterMediaPlaybackListener`, `wallpaperRegisterMediaTimelineListener`. Leen la sesión de medios del sistema; Ciacco ya registra SMTC vía souvlaki (`OsMediaControls`).
- **Reactividad de audio** con `wallpaperRegisterAudioListener` (128 bandas, ~30 Hz; requiere "Audio recording" en WE y `supportsaudioprocessing`, que el editor agrega al guardar).
- **Letra sincronizada y posición fina: puente de archivos.**
  Una tarea Rust (`src-tauri/src/wallpaper_bridge.rs`) escribe, dentro de la carpeta del proyecto WE:
  - `ciacco-live.js` — cada 1 s reproduciendo (3 s en pausa): `playing`, `paused`, `positionMs`, `durationMs`, niveles de audio, `accent` y la ficha completa de la pista (`title`, `artists`, `album`, `genres`, `year`, `trackNumber`, `bitRate`, `sampleRate`, `mimeType`…).
  - `ciacco-lyrics.js` — solo al cambiar de pista: letra y tiempos de línea/palabra, ya resueltos por la misma `Integrations::get_lyrics` que usa la app.

  Se eligieron archivos `.js` (`window.CIACCO_LIVE = …`) y no JSON porque la página los carga con un `<script src="…?t=…">` relativo, que funciona desde `file:///` sin depender de CORS ni de `fetch`. La página los sondea cada segundo; si faltan o quedan viejos (más de 8 s), sigue andando con las APIs de medios de WE (sin letra).
- **Instalación**: comando `install_wallpaper_project(destination)` que escribe archivos embebidos (`include_str!`) en la carpeta elegida y recuerda esa ruta en `app_data_dir/wallpaper-target.txt`. El puente arranca con la app y escribe en la carpeta recordada; si se mueve o reinstala el proyecto, hay que reinstalar desde Ajustes. WE crea el `project.json` (la doc prohíbe escribirlo a mano).

### Reuso clave

| Necesidad | Ya existe |
|---|---|
| Estado de reproducción | `PlaybackState` / `PlaybackProgress` + comandos en `lib.rs` |
| Controles con cola real | `emit_sync_control` + `handleSyncControlEvent` |
| Portada | `CoverArt.svelte`, `resolveArtworkUrl` (`api.ts`) |
| Letra local + karaoke | `parse_lrc`, `lrc_path_for_track`, `read_local_lyrics` |
| Tema en ventana auxiliar | `data-theme` + `--accent-color` (aplicación mínima) |
| Comandos/settings IPC | patrón de 4 capas del repo (`api.ts` ↔ `lib.rs` ↔ `models.rs` ↔ `types.ts`) |

## Cambios por archivo

- `src-tauri/src/aux_windows.rs` (nuevo): `open_floating_player`, `close_floating_player`, `show_main_window`, `aux_player_control`, clamp de bounds, estado de la ventana.
- `src-tauri/src/wallpaper_bridge.rs` (nuevo): tarea tokio que escribe `ciacco-live.js` y `ciacco-lyrics.js`, con caché de letra por pista y ruta recordada.
- `src-tauri/src/wallpaper_project.rs` (nuevo): instalador con `include_str!`; recuerda la carpeta para el puente.
- `src-tauri/src/lib.rs`: registrar comandos, emitir `floating-player-closed` con wake, arrancar/reconciliar el puente según settings, ítem de bandeja opcional.
- `src-tauri/src/models.rs` + `src/lib/types.ts`: `floatingPlayerEnabled: bool` (default `false`), `wallpaperBridgeDir: Option<String>` (default `None`), con `#[serde(default)]`.
- `src/lib/stores/app.svelte.ts`: open/close flotante, listeners `floating-player-closed` / `toggle-floating-player`, auto-open en init.
- `src/lib/api.ts`: wrappers de los comandos nuevos.
- `src/main.ts`: routing por label; `body` transparente para la ventana flotante.
- `src/lib/aux/aux-playback.svelte.ts`, `src/lib/aux/compact-lyrics.ts` + test (nuevos).
- `src/lib/components/FloatingPlayer.svelte` (nuevo).
- `src/lib/views/SettingsView.svelte`: grupo "Pantalla" en la pestaña Apariencia.
- `src-tauri/capabilities/default.json`: agregar `"floating-player"` al array `windows` (start-dragging, close).
- `src-tauri/wallpaper-engine/` (nuevo): `index.html`, `style.css`, `wallpaper.js`, `ciacco-live.js` / `ciacco-lyrics.js` (placeholders que el puente reescribe), `LEEME.txt`.
- `docs/wallpaper-engine.md`: pasos de instalación y uso.

## Fases

Estado al 2026-12-12: fases 1–4 implementadas y verificadas en preview; fase 5 en
curso. La escena se rediseñó como disco de luz (C que gira y se asienta) con el
lenguaje visual de la app: lockup `[C] iacco`, letra con la animación de
`SyncedLyrics`, transporte de `PlaybackBar` y fondo Rorschach sinestésico por banda.
Verificada en preview a 1280×800, 1600×900, 1920×1080, vertical (900×1600), ventana
corta (643×659), estados en vivo y en reposo, click de palabra, seek en la barra y en
el anillo, anterior/siguiente y play/pausa; sin errores de consola y sloplint sin
FAIL. Falta la validación real dentro de Wallpaper Engine.

1. **Base flotante** (hecha): comandos Rust, routing por label, settings, capabilities, listener de cierre.
2. **UI flotante** (hecha): tarjeta con portada, letra, seek y transporte; drag + persistencia de bounds; tema.
3. **Página WE base** (hecha): escena con APIs de medios (portada/título/colores/estado) + audio listener; instalador y pasos en Ajustes. Funciona sin cambios en el backend.
4. **Puente de letra** (hecho): `wallpaper_bridge.rs`, archivos `.js`, ruta recordada al instalar y recuperada en Ajustes, sondeo relativo en la página, canal de control loopback, estados vacíos/desconectados.
5. **Pulido** (pendiente): validación real en Wallpaper Engine (portada/colores/audio, carga relativa, reinicio de Explorer), multi-monitor, rendimiento (fps/GPU) e ítem de bandeja.

## Verificación

- `npm run check`; `npm test` (test nuevo de `compact-lyrics`).
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`; `cargo clippy`; `cargo test` con `CARGO_TARGET_DIR=src-tauri/target/verify` si la sesión dev está corriendo.
- Flotante: abrir/cerrar, mover, reiniciar app (recuerda posición), minimizar principal y operar transporte/seek (debe despertar la ventana principal), cambio de pista con principal suspendida, letra, y que no reabra tras cerrarla.
- Puente: reproducir y ver actualizarse `ciacco-live.js` / `ciacco-lyrics.js`; cambiar de pista y confirmar la letra nueva; pausar (baja la cadencia) y reanudar.
- Wallpaper (spike temprano, antes de pulir): importar en WE Editor, *Apply Wallpaper*, confirmar título/portada/colores y audio reactivo; confirmar la carga relativa de los `.js`; probar toggle de iconos de escritorio y reinicio de Explorer; medir GPU/CPU con y sin reproducción.
- Fallback si WE no ve a Ciacco en la sesión de medios: revisar SMTC (souvlaki) y la opción de media integration de WE.

## Riesgos y límites

- Página WE sobre `file:///`: se usan `<script src>` relativos (no `fetch`), que no dependen de CORS.
- Media integration depende de la sesión de medios de Windows y de la opción de WE; sin ella no hay portada, pero el puente igual entrega ficha y letra.
- Timeline de WE llega en segundos; el puente da `positionMs` exacto (1 Hz + interpolación en la página).
- La ventana flotante y el wallpaper respetan los ajustes de letras de Ciacco: locales y, si está activado, descarga online.
- Si el usuario mueve o re-importa el proyecto WE, la ruta recordada deja de servir: reinstalar desde Ajustes apunta el puente a la carpeta nueva.
- Sin cambios en `after_main_window_hidden`, en el motor de audio ni en la cola.
- Todo desktop-only (`cfg(not(target_os = "android"))`); Android fuera de alcance.
