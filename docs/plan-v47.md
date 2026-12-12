# Alcance propuesto — v4.7.0

**Estado:** propuesta de alcance (12 dic 2026), basada en una auditoría de código de los cuatro frentes activos. No es un plan de release cerrado.
**Punto de partida:** el plan original de 4.6.0 era «rediseño móvil + beta del CLI agéntico». El árbol creció a siete frentes y a varias capacidades que el ROADMAP había descartado. Este documento fija qué existe ya, qué falta y qué conviene enviar en cada versión.

> 4.6.0 ya está fijado en `package.json`, `src-tauri/Cargo.toml` y `src-tauri/tauri.conf.json`; todo el trabajo está sin commitear. La propuesta es publicar 4.6.0 con lo que hoy está en el árbol y reservar 4.7.0 para completar la capa agéntica, el cómputo remoto y el pulido de las superficies nuevas.

---

## 1. Lo que creció respecto del plan

| Se planeaba | Se terminó planteando |
|---|---|
| Rediseño móvil y beta del CLI | Siete frentes en paralelo: móvil, reproductor flotante, wallpaper, API agéntica/CLI/MCP, DSP, sync LAN/WAN + Android en segundo plano, docs/web |
| Sync LAN de solo lectura PC→móvil | Pairing por QR y mDNS, gateway WAN por UPnP/NAT-PMP/PCP, control remoto del PC desde el móvil, sync iniciada desde el móvil y reanudación en Android |
| Wallpaper con portada y título | Wallpaper con letra sincronizada, visual reactivo y controles interactivos por HTTP loopback |
| CLI que opera la app | API loopback de ~19 endpoints, 17 tools MCP, jobs, análisis DSP y playlists por similitud |
| «Radio de biblioteca» descartada | Similitud por features y, a futuro, embeddings texto-audio |

La deuda principal no es de código sino de gobernanza: el ROADMAP sigue describiendo un servidor «solo LAN y solo lectura», el control remoto figuraba como descartado y `docs/plan-agentico.md` sigue marcado como propuesta aunque buena parte ya está implementada.

---

## 2. Mapa de frentes

| Frente | Estado verificado en el árbol | Falta para cerrarlo |
|---|---|---|
| **Sync LAN/WAN + Android** | Pairing, descubrimiento, servidor v4, gateway WAN, control remoto, sync desde el móvil, foreground service y reanudación | Validación end-to-end de WAN y fondo; auto-sync en desktop; rotación de token; TLS |
| **Reproductor flotante** | Ventana nativa, routing por label, transporte, letra karaoke, bounds persistentes | Fase 5 (multi-monitor, DPI mixto), ítem de bandeja, medición de consumo |
| **Wallpaper Engine** | Escena, cinco APIs de WE, puente de archivos, instalador, controles loopback, ruta de instalación persistida, docs y LEEME al día | Prueba real en WE, fase 5 (multi-monitor, DPI mixto, reinicio de Explorer, fps/GPU) |
| **Capa agéntica + DSP** | Fases 0a, 0b y 2: AudioHash, letras app-private, API, CLI, MCP, DSP, TrackAnalysis, similar; CLI publicado en npm `ciacco@0.1.0` | Fase 1 (compute peer), fase 3 completa, fase 4 (embeddings), tests MCP, UI de análisis |
| **Móvil** | Barra de 4 tabs, master/detail, hojas, empty states, 44 px, safe areas, gating de batería | Verificación en Android real, pulido 641–768 px, pills de 40 px, docs y capturas |
| **Docs/web** | README 4.6 con los cinco frentes y caveats | ROADMAP y planes desincronizados; capturas v4.5; falta `docs/mobile.md` |

---

## 3. Frente por frente

### 3.1 Sync LAN/WAN y Android

**Implementado y cableado**
- QR `ciacco-sync://host:port?v=4&token=…`, parser tolerante, pairing persistido y escaneo desde el móvil.
- Servidor HTTP/1.1 v4 con manifest TTL 3 s, `/file` con Range, `/now-playing`, `/control` y `/sync-request`; perfil Compact con Opus y caché.
- Descubrimiento mDNS `_ciacco-sync._tcp.local.` con MulticastLock en Android.
- Gateway WAN con portmapper (UPnP/PCP/NAT-PMP), reintento cada 60 s y descarte de CGNAT/direcciones privadas.
- Control remoto del PC desde el móvil y pill «reproduciendo en PC»; `play-track` desde el menú de pista.
- Sync iniciada desde el móvil y reanudación silenciosa al arrancar si `pending_sync` está activo.
- Integridad: confinamiento de rutas, índice `.ciacco-sync-index.json`, temporales con Range, rename atómico y stats con merge MAX.
- 26 tests del frente, incluido e2e localhost.

**Pendiente**
- Auto-sync al abrir o volver a primer plano (hoy solo Android reanuda un pending).
- TLS: el servidor es HTTP plano; el token viaja en query y en el TXT de mDNS.
- Tokens por dispositivo, revocación y rotación.
- Validación real de WAN y del foreground service; el gateway solo tiene test del filtro de IP.
- Reanudación tras el tope `dataSync` de Android 15+: `onTimeout` cancela y borra el pending.
- Perfiles Compact dependen de `ffmpeg` en PATH; no se empaqueta.
- La UI vive en Ajustes; la ruta «sync» del menú sigue siendo la vista de Letras.
- La carpeta espejo no se puede elegir desde la UI.
- Si falla el arranque del servidor, `sync_enabled` queda en true en la DB.
- Sin tests Rust en CI.

**Riesgos**
- Token de larga vida en URL y mDNS: quien lo lea descarga la biblioteca y controla la reproducción.
- Exposición WAN sin TLS, sin límite de conexiones ni throttling.
- mDNS confía en cualquier anuncio; un peer falso puede inyectar archivos y playlists.
- Hash parcial de 64 KiB + tamaño: no detecta ediciones en el medio del archivo.
- El espejo Android vive en app-private: otros reproductores no lo ven.

### 3.2 Reproductor flotante + Wallpaper Engine

**Implementado**
- Fase 1: `WebviewWindow` flotante, frameless/transparente/always-on-top, routing por label, bounds con clamp, cierre con wake de la ventana principal.
- Fase 2: portada, título, seek, transporte, letra karaoke con reloj interpolado, tema y accent; 17 tests puros de letra y bounds.
- Fase 3: escena estática sin build, cinco APIs de WE, portada de fallback, ficha y visual reactivo; instalador embebido que no escribe `project.json`.
- Fase 4: puente `ciacco-live.js` / `ciacco-lyrics.js` cada 1 s sonando y 3 s en pausa; la página sondea con `<script src>` relativo y descarta datos viejos.
- Extra no planeado: controles interactivos del wallpaper por HTTP loopback con token por lanzamiento (play/pausa, anterior/siguiente, seek, volumen, click en letra).
- `installed_wallpaper_target` devuelve la ruta persistida; Ajustes la recupera al reiniciar.
- Docs y LEEME reescritos para la escena nueva; documentan que WE solo entrega click izquierdo y que los controles son de puntero, y que flotante y wallpaper respetan el ajuste de letras online.
- `npm run check` 0/0; `cargo test` 232/232 (5 propios del wallpaper); `cargo fmt --check` en 0.

**Pendiente**
- Fase 5: multi-monitor y DPI mixto; reinicio de Explorer; límite/medición de fps y GPU.
- Verificación real en Wallpaper Engine: importar, aplicar, audio recording, carga de los `.js`, fetch a loopback desde `file:///`.

**Riesgos**
- Portada y colores dependen de SMTC/WE; sin media integration se usa portada generada.
- `fetch` a `127.0.0.1` desde `file:///` puede fallar en silencio (catch vacío).
- Escrituras no atómicas de `ciacco-live.js` mientras la página lo recarga.
- Un WebView2 extra más polling a 30 Hz; consumo sin medir.

### 3.3 Capa agéntica + DSP

**Implementado**
- Fase 0a: migración 16 con `Track.AudioHash` (SHA-256 parcial) y backfill; tabla `Lyrics` app-private con resolución app-private → sidecar → tags → LRCLIB; playlists app-private en Android; `JobManager` con cancelación cooperativa.
- Fase 0b: listener loopback `127.0.0.1:0`, `agent.json` atómico, Bearer en tiempo constante, Host loopback, GET/HEAD/POST, body 4 MB; ~19 endpoints; CLI `ciacco` que relanza la app con `--tray`; `ciacco mcp` con 17 tools.
- CLI publicado en npm como `ciacco@0.1.0` (Windows x64): binario prebuilt, lanzador Node y `prepack` que compila y copia; verificado con instalación limpia desde el registry (`--version`, códigos de salida, `status --json`, MCP con 17 tools, auto-arranque y cierre de pipes). No va como sidecar (`externalBin` ausente): app y paquete se versionan por separado.
- Fase 2: DSP en desktop y Android (RMS, centroide, rolloff, flux, ZCR, tempo 60–200, tonalidad Krumhansl, arousal/valence), muestreo de 3×20 s en Android; migración 17 con `TrackAnalysis`; `similar` por 6 features + metadata + uso; badge de mood en Now Playing.
- `rustfft` pasó a dependencia común; helpers HTTP compartidos entre sync y agentes.
- Plugin de Claude Code (`.claude-plugin/marketplace.json`, `plugins/ciacco/` con skill y `.mcp.json`) y reglas normativas para agentes en `docs/reglas-uso-agentico.md`.
- LyricsStudio en la UI: edición manual de tiempos, guardado con `save_lyrics_timing` (respalda `.bak`) y cancelación de la descarga del alineador local.

**Pendiente**
- **Fase 1 (compute peer) completa:** downsample WAV en cliente, protocolo `/v1/info|jobs|audio|result`, notebook Colab, pairing `ciacco-pair://`, `compute-peers.json`, jobs atados al foreground service. Hoy `/v1/compute/pair` y `align` remoto responden 501.
- **Fase 3 de punta a punta:** el `align` con texto plano se rechaza con 422 (exige timestamps); faltan prompts/contratos y la prueba «corregir una letra real y re-alinear sin pisar la anterior».
- **Fase 4 (embeddings):** sin `embed`, sin BLOB, sin CLAP/MERT.
- Tests MCP automatizados en el repo: la verificación de las 17 tools fue manual sobre el paquete publicado.
- UI de análisis de biblioteca y de similares; `analyzeLibrary` y `findSimilarTracks` existen en la API TS pero ninguna vista las usa.
- Jobs sin cola persistente; reiniciar la app los pierde y el index no se puede cancelar.
- Decisiones abiertas: ToS de Colab, licencias CLAP/MERT, cap real de Cloudflare (90 MB), tope `dataSync` en Android 15+.

**Riesgos**
- Seguridad loopback: en Windows no hay ACL explícita para `agent.json`; el body se lee antes de validar Host/token; no hay rate limit.
- La huella cambia al editar tags y huerfana el análisis.
- `similar` carga toda la biblioteca y todas las analyses por request.
- Android queda fuera de la API agéntica v1; el usuario sin PC depende de la fase 1 inexistente.
- `GET /v1/compute/peers` devuelve `[]` aunque el emparejamiento no exista: un agente no distingue «sin peers» de «función ausente».

### 3.4 Móvil

**Implementado**
- Barra de 4 tabs (Inicio, Álbumes, Artistas, Géneros) solo ≤768 px; secciones secundarias desde Inicio; el tab activo ejecuta «atrás».
- Master/detail con back nativo de Android; hoja de Álbumes con vuelo de portada; panes con `dp-view-enter` en el resto.
- Hojas de Now Playing, cola y menú contextual; empty states top-aligned con título serif y CTA de 48 px.
- 44 px en toda la superficie nueva, safe areas y mini player de 64 px.
- Gating de batería: meter y polling apagados al ocultar, poll solo con playing+visible, Bloom a 24/15 fps en Android, ola y letras congeladas fuera de vista, Ecosystem Pill sin poll si no está pareado/visible.
- README 4.6 reescrito con los cinco frentes y caveats.

**Pendiente**
- Verificación en Android real (back, safe areas, hojas, dock, gating, rotación); el CI solo compila y firma.
- Crumbs de Folders no se pueden ejercitar en `npm run dev` (sin backend).
- Pills de Ajustes a 40 px contra el claim de ≥44 px.
- Sync y Onboarding rompen en 640/600 px pero comparten shell de 768: la franja 641–768 recibe tipografía no móvil.
- Solo Álbumes entra como hoja; el resto es pane reveal (decisión a unificar o documentar).
- Capturas v4.5, sin móvil; no hay `docs/mobile.md`.

**Riesgos**
- El preview Chromium no prueba WebView real, ramas Android ni safe areas.
- El store y `lib.rs` concentran móvil, flotante, wallpaper y agente: ediciones concurrentes sin commits.
- El README anuncia como «nuevo 4.6» features sin tag ni validación end-to-end.

---

## 4. Propuesta de reparto

| Capacidad | 4.6.0 (árbol actual) | 4.7.0 |
|---|---|---|
| Sync LAN/WAN, QR/mDNS, control remoto, sync desde móvil, FGS Android | Sí, con validación pendiente | TLS, tokens por dispositivo/revocación, auto-sync desktop |
| Reproductor flotante | Sí (fases 1–2) | Fase 5, bandeja, medición |
| Wallpaper Engine | Sí (fases 3–4 + controles), sin validar en WE | Validación real, fps/GPU, fase 5 |
| API agéntica + CLI/MCP | Beta (0b + fase 2); CLI publicado en npm | Tests MCP, UI de análisis |
| DSP / análisis | Sí (desktop y Android) | Análisis por lotes con progreso, vista de biblioteca |
| Rediseño móvil | Sí | Verificación real y pulido 641–768 / 40 px |
| **Compute remoto (Colab/RunPod/PC)** | No | **Fase 1 completa** |
| **Reparación de letras con LLM** | Parcial (endpoint) | **Fase 3 completa** |
| **Embeddings / playlists semánticas** | No | **Fase 4** |

**Lectura:** 4.6.0 es un release de superficies (móvil, sync, flotante, wallpaper, DSP, CLI beta). 4.7.0 es el release de la promesa agéntica completa: que un usuario sin PC pueda completar su biblioteca y que un agente pueda reparar letras y armar playlists por similitud.

---

## 5. Criterios de terminado de 4.7.0

1. Un Android sin PC: abre el notebook, empareja con `ciacco-pair://`, alinea una pista con audio real, la letra queda persistida y el upload no supera 90 MB; al cerrar la sesión la letra sigue y el peer aparece offline.
2. Un agente corrige una letra real y la re-alinea sin pisar la anterior hasta validar; `overwrite` deja `.bak`.
3. `similar` con embeddings supera al metadata-only en una muestra real de «suena parecido».
4. Wallpaper verificado dentro de WE: portada, título, colores, audio reactivo, letra y controles.
5. Móvil verificado en un teléfono real: back, safe areas, hojas, dock y gating de batería.
6. `cargo test` corre en CI, no solo builds.
7. ROADMAP, `plan-agentico.md`, guía de wallpaper y capturas al día con el código.

---

## 6. Fuera de alcance de 4.7.0

- LLM embebido en la app: el cerebro sigue siendo externo (agente o peer).
- iOS, backend propio 24/7, hosting de biblioteca, streaming remoto.
- Import/export SAF de playlists y sync de análisis/embeddings PC↔móvil (protocolo v5).
- Playlists que se regeneran solas o radio en la UI. El **modo infinito** (continuar por similitud, con deriva gradual) queda diseñado en [modo-infinito.md](modo-infinito.md) para después de 4.7.0.

---

## 7. Decisiones abiertas

1. Colab: ¿alcanza el aviso y los tres adapters, o RunPod es el recomendado por defecto para usuarios sin PC?
2. Licencias de CLAP/MERT: si MERT es no comercial, queda solo en el peer.
3. Cap real de Cloudflare con un PUT de 90 MB; si corta antes, bajar el cap o partir la subida.
4. Tope `dataSync` de Android 15+: cómo distinguir cancelación del usuario de corte del OS para reanudar entre sesiones.
5. Estrategia de token/TLS del sync: rotación, tokens por dispositivo y si el WAN sale de beta sin TLS.
6. Unificar el breakpoint móvil: hoy el shell es 768, Sync 640 y Onboarding 600.

---

## 8. Riesgos transversales

- **Árbol compartido sin commits:** varias sesiones editan `lib.rs`, `app.svelte.ts`, `SettingsView` y `main.ts`; el diff no se puede aislar por frente. Commitear por frente antes de seguir.
- **Docs por delante del release:** README y planes describen features sin tag; el ROADMAP contradice el código.
- **Sin tests en CI:** sync, agent API y wallpaper dependen de correr Rust localmente.
- **Scope creep:** cada frente nuevo multiplica la superficie de revisión y el costo de release.

---

## 9. Referencias

- [Modo infinito (idea posterior)](modo-infinito.md)
- [Plan de la capa agéntica y cómputo remoto](plan-agentico.md)
- [Plan del reproductor flotante y Wallpaper Engine](plan-wallpaper-engine.md)
- [Guía de instalación del wallpaper](wallpaper-engine.md)
- [README](../README.md)
