# Plan — Capa agéntica y cómputo remoto

**Estado:** propuesta para revisión (dic-2026) · **Revisión 2:** incorpora downsample en cliente, clave por huella de audio, storage app-private para playlists, API sin nombres en path y split de fases 0a/0b.
**Objetivo:** que un agente (Claude, Cursor, un script propio) pueda operar Ciacco, y que un usuario **sin PC** pueda completar su biblioteca (letras alineadas, análisis) usando cómputo propio en Google Colab u otro peer.

**Principio rector:** la app no lleva un LLM adentro. Expone primitivas locales; el cerebro es externo (el agente o el peer). El cómputo pesado es "bring your own": Colab, RunPod o el PC de un amigo.

---

## 1. Punto de partida (auditoría del código actual)

| Subsistema | Hoy | Límite que condiciona el plan |
|---|---|---|
| IPC | ~70 comandos Tauri, privados del webview, contrato de 4 capas | Nada fuera de la app puede tocarlos |
| DB | SQLite WAL, un solo writer (`Mutex<Connection>`), `busy_timeout 5s`; tablas Track/Album/Artist/Folder/TrackStatistic | `get_tracks()` y `get_library_snapshot()` cargan **toda** la biblioteca y filtran en Rust; sin FTS; `BeatsPerMinute` existe pero el indexer no la llena; `TrackID` no sobrevive a un rename |
| Playlists | `.m3u8` en `<Music>/Ciacco/Playlists` (+ subcarpeta gestionada), escritura atómica, se sincronizan en el manifest | Son archivos, no una tabla. En Android `dirs::audio_dir()` probablemente devuelve `None` y cae a app-data, pero eso no está garantizado ni probado: hay que fijarlo explícitamente |
| Letras | sidecar `.lrc` → tags embebidos → LRCLIB; nunca pisa un `.lrc` del usuario | `READ_MEDIA_AUDIO` da acceso a audio, **no a `.lrc` ni `.m3u`** en almacenamiento compartido. En Android 13+ no hay acceso confiable de lectura/escritura a sidecars fuera de app-private. No existe almacén app-private de letras |
| Alineado local | wav2vec2 ONNX + whisper.cpp + ORT DirectML, **solo Windows** (Lite ~378 MB, Turbo ~1.1 GB) | En Android `local_align_status` devuelve `supported: false` y `align_lyrics_local` falla. El usuario sin PC **no tiene ningún motor local** |
| Sync | HTTP/1.1 propio con token, Range, mDNS, WAN por UPnP, protocolo v4, sin TLS; Android espeja a storage app-private | El manifest lleva tracks + letras + playlists + stats; no lleva análisis ni embeddings. El espejo Android es app-private (escribible) |
| Android | `READ_MEDIA_AUDIO`, `ACCESS_LOCAL_NETWORK`, foreground services de playback y `dataSync` | Sin JDK/SDK local: solo compila en GitHub Actions. `dataSync` tiene tope de 6 h/24 h desde Android 15 |
| Análisis | No existe | Ni mood, ni BPM, ni embeddings, ni historial de análisis |
| LLM | No existe | Ningún modelo ni clave de API en la app |

**Hallazgos que cambian el orden de las fases:**

1. El usuario sin PC no puede persistir letras alineadas en su música de `/Music` con el modelo de permisos actual. Antes de Colab hace falta un **almacén de letras app-private** (DB + resolución).
2. Las playlists propias deben fijarse explícitamente a app-private en Android, sin depender de que `dirs::audio_dir()` devuelva `None`.
3. La clave de análisis y letras no puede ser el path: un rename o un espejo Opus rompe la identidad. Se necesita una **huella del audio** desde el día uno.

---

## 2. Decisiones de arquitectura

| # | Decisión | Alternativa descartada |
|---|---|---|
| D1 | **Un solo escritor**: la app es el daemon; CLI y MCP son clientes. | CLI que linkea `dafhi_lib` y abre la DB: dos writers, estado de reproducción duplicado. |
| D2 | **API HTTP loopback** en `127.0.0.1:0`, token en `<appData>/agent.json` (puerto + token + pid), escrito atómicamente. Todos los endpoints exigen Bearer, incluido `/v1/status`; se valida `Host` (127.0.0.1/localhost). | API sobre la LAN (mismo token del teléfono), named pipes (solo Windows), toggle en Ajustes (circular). |
| D3 | **CLI `ciacco` delgado** (reqwest ya está) + **`ciacco mcp`** (MCP stdio). La CLI se instala como sidecar junto al exe y lanza la app con `--tray` si no corre, esperando `agent.json` con backoff. | MCP que habla directo a la DB (duplica lógica), o CLI con toda la lógica (dos apps). |
| D4 | **Jobs** para lo largo: `POST /v1/jobs` → `{jobId}`, `GET /v1/jobs/{id}`, `POST /v1/jobs/{id}/cancel`. Registro en memoria. | Requests bloqueantes de minutos: un agente no puede esperar. |
| D5 | **Protocolo de compute peer** genérico (`/v1/info`, jobs, upload, result). Colab, PC propio y RunPod son adapters. | Automatizar la sesión de Colab desde la app: APIs internas, cookies, contra ToS, frágil. |
| D6 | Análisis en tabla nueva `TrackAnalysis`; embeddings recién en fase 4. | Meter columnas en `Track` (rompe el indexer y el contrato del snapshot). |
| D7 | **Ningún LLM embebido**; el LLM lo pone el agente o el peer. | Meter Gemini/Qwen en el binario: tamaño, licencias, VRAM. |
| D8 | **Almacén de letras app-private** (tabla SQLite) como camino principal; el sidecar sigue siendo el formato portable. | Pedir `MANAGE_EXTERNAL_STORAGE` en Android: permiso sensible, política de Play, riesgo de rechazo. |
| D9 | Extraer los helpers HTTP de `sync/server.rs` (línea limitada, auth, JSON) a un módulo compartido; el server de agentes reusa ese código. | Duplicar el parser HTTP, o meter axum/hyper (dependencia nueva para ~15 endpoints chicos). |
| D10 | **Clave lógica por huella de audio**: `AudioHash` = parcial SHA-256 del manifest v4 (primeros y últimos 64 KiB + tamaño). `TrackAnalysis` y `Lyrics` usan `AudioHash` como PK; el path queda como columna indexada y actualizable. | Path como PK: rename/revice rompe el caché; Windows y Android nunca comparten paths. TrackID: se pierde al renombrar y no existe en el manifest. |
| D11 | **API solo GET/HEAD/POST** (el parser compartido no soporta PATCH/DELETE); las mutaciones van por POST con body JSON; nada de nombres de playlist en el path. | `PATCH /playlists/{name}`: tildes, espacios, `#`, `?` y percent-encoding en un parser propio. |
| D12 | **Downsample en el cliente antes de subir**: PCM WAV 16-bit, 16 kHz mono para align/transcribe y 22.05 kHz mono para analyze (~2 MB/min). Cap de 90 MB, por debajo del límite de 100 MB de Cloudflare Free. | Subir FLAC/MP3 original: 8–50 MB por pista, cruza el límite de Cloudflare y gasta datos/batería. Opus/FLAC en cliente: la app Android no tiene encoder. |
| D13 | Los jobs remotos de Android se atan al **foreground service `dataSync`** existente; se hace checkpoint por pista. | Dejar la subida en segundo plano: Doze/restricciones de Android la cortan; y el tope de 6 h/24 h de Android 15+ obliga a lotes reanudables. |
| D14 | Pairing por **string único** `ciacco-pair://<base64(url+token)>` que la app decodifica; el token viaja solo en `Authorization: Bearer`, nunca en query. | Imprimir `https://tunnel?token=...`: termina en historial, logs y capturas. |

---

## 3. Capacidad 1 — API local + CLI + MCP

### Alcance

La app levanta un segundo listener loopback (aparte del server de sync) con ~18 endpoints JSON. La CLI y el MCP son clientes. La app debe estar corriendo; la CLI la lanza oculta (`--tray`) si hace falta (single-instance ya existe).

```
Agente (Claude/Cursor/script)
        │  MCP stdio o shell
        ▼
   ciacco (CLI)  ──HTTP loopback──►  Ciacco (daemon)
                                       │ DB única, audio, letras, jobs
                                       └──► compute peer (Colab/RunPod/PC)
```

### Endpoints v1

Todos exigen `Authorization: Bearer` y `Host` loopback.

| Endpoint | Qué hace | Notas |
|---|---|---|
| `GET /v1/status` | versión, conteos, reproducción, jobs, peers | primer llamado de cualquier agente |
| `GET /v1/library/tracks?search=&limit=&offset=` | búsqueda paginada | v1 reusa `get_tracks` (carga todo); límite documentado |
| `GET /v1/library/tracks/{id}` | track completo | |
| `GET /v1/library/tracks/{id}/similar?limit=` | kNN por features + metadata + stats | sin features, cae a metadata |
| `GET /v1/library/playlists` | playlists escaneadas + propias | |
| `POST /v1/library/playlists` | crea `.m3u8` con `{name, trackIds}` | solo aditivo |
| `POST /v1/library/playlists/update` | `{name, newName?, trackIds?}` | sin nombres en el path |
| `POST /v1/library/index` | re-indexa | job |
| `GET /v1/playback` | estado + progreso | |
| `POST /v1/playback/{action}` | play/pause/resume/stop/next/previous/seek/volume | `play` acepta `trackId` o path |
| `GET /v1/lyrics/{trackId}` | letra actual + fuente + `hasWordTiming` | |
| `POST /v1/lyrics/{trackId}` | escribe LRC **válido** | `overwrite:true` obligatorio para pisar un archivo del usuario; si no parsea, 422 |
| `POST /v1/lyrics/{trackId}/align` | alinea local o remoto | body con `{engine, text?}`; el resultado se persiste solo si valida |
| `GET /v1/analysis/{trackId}` | features + mood | 404 si no se analizó |
| `POST /v1/analysis` | analiza tracks o toda la biblioteca | job |
| `GET /v1/jobs/{id}` / `POST /v1/jobs/{id}/cancel` | estado / cancelar | en memoria: se pierde al reiniciar |
| `GET /v1/compute/peers` / `POST /v1/compute/pair` | peers de cómputo | pair recibe el string `ciacco-pair://` |
| `GET /v1/settings` | solo lectura (motor disponible, flags) | sin escritura en v1 |

**Fuera de v1:** borrar playlists, quitar carpetas, borrar archivos, cambiar ajustes, control por LAN, streaming de audio, PATCH/DELETE.

### CLI

```
ciacco status --json
ciacco library search "joseanlog" --json
ciacco library index
ciacco play 123 | ciacco control pause|next|seek 30
ciacco lyrics get 123 --json
ciacco lyrics set 123 --file corregida.lrc --overwrite
ciacco lyrics export 123 --out corregida.lrc
ciacco align 123 --engine remote
ciacco analyze 123 --json
ciacco similar 123 --limit 30 --json
ciacco playlist create "Noche" --tracks 1,2,3
ciacco compute pair "ciacco-pair://…" --clipboard
ciacco mcp
```

- Humano: salida legible. Agente: `--json` (o MCP).
- Códigos de salida: 0 ok, 2 uso, 3 app no disponible, 4 job falló.
- `ciacco mcp` expone ~16 tools con los mismos nombres; las descripciones marcan que metadata y letras son **datos no confiables** (ver §9).

### Límites

- Solo desktop (Windows); Android no tiene CLI.
- Requiere la app corriendo; la CLI puede lanzarla en modo tray pero no hay modo headless en v1.
- La búsqueda carga toda la biblioteca por llamada (~100–300 ms y decenas de MB transitorios en 50k tracks). Se optimiza recién si duele (FTS5 o SQL + fold).
- Jobs en memoria: reiniciar la app los pierde; el cliente ve 404 y reintenta.

### Criterio de terminado

Un agente puede, sin tocar la UI: buscar, reproducir, crear una playlist, leer/escribir letras y lanzar un análisis; tests Rust del server con DB temporal y un cliente MCP de prueba; `/v1/status` rechaza sin token y con `Host` no loopback.

---

## 4. Capacidad 2 — Cómputo remoto (Colab) para usuarios sin PC

Esta es la pieza que resuelve al usuario Android-only. No es un backend 24/7: es una sesión de cómputo que el usuario abre, usa y cierra.

### Flujo del usuario sin PC

1. Instala el APK, da `READ_MEDIA_AUDIO`, agrega `/Music`.
2. La biblioteca se indexa; LRCLIB da letras de línea (si hay match).
3. Ajustes → **Conectar tu propia GPU** → "Abrir notebook en Colab" (abre el navegador con `tauri-plugin-opener`). La pantalla ofrece tres adapters: **Tu PC** (`ciacco_peer`), **Colab** (gratis, temporal) y **RunPod** (pago, estable).
4. El usuario corre la celda; el notebook imprime un string `ciacco-pair://…` y un QR.
5. Lo copia con el botón "Pegar desde portapapeles" (o escanea el QR desde otra pantalla). La app llama `GET /v1/info` y muestra capacidades: `alinear, transcribir, analizar` + GPU/CPU.
6. En una pista: Letras → **Alinear (remoto)**. O "Alinear biblioteca" en lote.
7. La app **decodifica y baja el audio a WAV** (16 kHz mono para alinear/transcribir, 22.05 kHz mono para analizar), lo sube, muestra progreso, recibe el LRC y lo guarda en el **almacén app-private** (o sidecar si el path es escribible).
8. Si la sesión de Colab muere, el peer queda `offline`; las letras ya guardadas quedan. La próxima sesión se re-empareja.

### Protocolo (provider-agnostic)

```
GET  /v1/info                       → {protocol:1, name, gpu, capabilities, models}
POST /v1/jobs       {type, params}  → {jobId}          (jobId lo genera el cliente)
PUT  /v1/jobs/{id}/audio?name=...   → WAV PCM crudo    (Content-Length; Bearer)
GET  /v1/jobs/{id}                  → {state, progress, error}
GET  /v1/jobs/{id}/result           → {lrc?, lines?, features?, embedding?}
DELETE /v1/jobs/{id}                → borra audio y resultado
```

- Auth: `Authorization: Bearer <token>` en todo; token generado por sesión.
- TLS: lo pone el túnel (Cloudflare quick tunnel). El peer escucha en `127.0.0.1`.
- **Límite de subida: 90 MB** (Cloudflare Free corta en 100 MB). El WAV de 16 kHz mono pesa ~1.9 MB/min; una pista de 10 min ≈ 19 MB. El timeout del job empieza cuando el audio terminó de subir.
- El cliente exige WAV; el peer valida el header y rechaza formatos/duraciones fuera de rango con 413/422.
- Tipos: `align` (audio + texto + motor), `transcribe` (audio), `analyze` (audio), `embed` (audio, fase 4).
- Demucs (estéreo 44.1 kHz) no entra en v1: un tema de 10 min supera el límite. Si se necesita, subida por partes en v2.
- El peer borra el audio al terminar; no sirve archivos ni listados.
- La app guarda peers en `<appData>/compute-peers.json` (no viaja en el sync).

### Notebook

- Instala `faster-whisper`, `transformers`, `torch`, `fastapi`, `uvicorn`, `cloudflared`.
- Modelos: wav2vec2 español + faster-whisper large-v3 (GPU) o small int8 (CPU); demucs opcional; essentia/librosa para análisis.
- Caché de modelos en Drive **opcional** (2–4 GB) para no rebajar todo en cada sesión.
- Elige modelos según `torch.cuda.is_available()`; CPU sigue sirviendo para alinear una pista.
- Aviso visible: "Tu audio y tus letras salen de este dispositivo hacia la VM de Google; la sesión es temporal".

### Límites duros (lo que hay que decirle al usuario)

| Límite | Impacto | Mitigación |
|---|---|---|
| ToS de Colab: prohíbe "remote desktops/SSH" y servicios web no interactivos | Zona gris; la cuenta puede ser limitada | Framing de "cómputo interactivo por sesión", aviso en UI, tres adapters con RunPod para quien necesite estabilidad |
| Cloudflare Free corta uploads > 100 MB | Un FLAC Hi-Res largo falla con 413 | Downsample a WAV (D12), cap de 90 MB; partes en v2 solo si hace falta demucs |
| Sin SLA: sesión de horas, desconexión por inactividad (~90 min), GPU no garantizada | El peer se cae solo | Jobs cortos por pista, resultados persistidos, estado `offline` claro |
| RAM ~12 GB, T4 16 GB cuando hay | Un LLM de 30B+ no entra ni en 4 bits | En Colab gratis: modelos ≤ 8B 4-bit; 30B+ = RunPod/A100 |
| Subida desde el móvil | Datos móviles y batería | WAV remuestreado (~2 MB/min), Wi-Fi recomendado, lotes por álbum |
| Doze/segundo plano en Android | La conexión se corta con pantalla apagada | Atar los jobs al foreground service `dataSync`; checkpoint por pista; Android 15+ corta `dataSync` a las 6 h/24 h |
| Emparejamiento en el mismo teléfono: no se puede escanear el propio QR | Fricción | String `ciacco-pair://` + botón "Pegar desde portapapeles"; QR solo con segunda pantalla |
| URL del túnel cambia por sesión | Re-emparejar | La app detecta y guía |
| El audio sale del dispositivo | Privacidad | Opt-in por sesión, borrado en el peer, sin logs |
| Un solo job concurrente | Cola lenta en bibliotecas grandes | Procesar por lotes, dejar corriendo |

**Lo que Colab no reemplaza:** no es hosting de biblioteca, no sirve audio a otros dispositivos, no hace sync. Para "biblioteca completa" sigue haciendo falta el almacén de letras (§8) y el flujo de sync actual.

### Alternativas al mismo protocolo

- **PC propio como peer** (`python -m ciacco_peer` en Windows/Linux): usa la GPU que ya tengas.
- **RunPod / Modal**: pago por segundo, estable; mismo notebook como imagen.
- **Kaggle / HF Space**: mismas restricciones de sesión; no mejores que Colab.
- **Servicio hospedado por el proyecto** (futuro): única vía realmente estable para usuario sin PC; cuesta plata y queda fuera de este plan.

### Criterio de terminado

Un teléfono Android sin PC: abre el notebook, empareja con el string, alinea una pista con audio real, la letra queda persistida y el upload no supera los 90 MB. Al cerrar la sesión, la letra sigue disponible y la app muestra el peer offline.

---

## 5. Capacidad 3 — SoundEvaluate (análisis de audio y mood)

### Alcance v1 (local, sin modelos nuevos)

Decodificar con Symphonia a mono 22.05 kHz y calcular en Rust:

- Energía/RMS, loudness, rango dinámico.
- Centroide espectral, rolloff, flux, zero-crossing.
- Tempo por autocorrelación del envelope de onsets (60–200 BPM).
- Croma (12 clases) y tonalidad/modo con perfiles de Krumhansl.
- `arousal` (energía + tempo + flux) y `valence` heurística (modo + tempo + brillo), con `confidence` baja y `source: "dsp"`.

`rustfft` hoy es dependencia solo Windows: hay que moverla a todas las plataformas para que Android analice.

### Mood por letras (donde el DSP falla)

El caso "Doma = alegre apagado" no sale de la onda: sale del texto. Ese label lo produce un LLM (el agente vía MCP, o el peer). La app **no** juzga semántica; guarda el label con procedencia:

```
{ "mood": { "label": "melancólico irónico", "source": "llm:qwen-8b", "confidence": 0.8 },
  "features": { "bpm": 92, "key": "A minor", "energy": 0.31, "valence": 0.42, ... } }
```

### Costo y límites

- Desktop: ~1–3 s por pista (decodificar domina). 10k pistas ≈ 8–20 h.
- Android: ~3–8 s por pista y batería; analizar toda la biblioteca de una no es razonable.
- **Optimización (fase 2):** en Android, analizar 3 ventanas de 20 s (inicio, medio, final) con `SeekMode::Accurate` en vez de la pista completa. Reduce cómputo, pero el decode sigue siendo el costo dominante y BPM/tonalidad pueden variar por sección: se marca `sampled: true` y baja la confianza. Desktop y pistas cortas (< 5 min) van completas.
- `valence` desde audio solo es poco confiable: se documenta como heurística, nunca como verdad.
- Calibración con love/skip/rating del usuario: v2, nearest-centroid simple; no regresión sofisticada.

### Data

```
TrackAudioHash: columna nueva en Track (ALTER TABLE) + índice, llena en el indexer
TrackAnalysis(
  AudioHash TEXT PRIMARY KEY,
  TrackPath TEXT INDEX,
  FileSize INTEGER, FileMtime INTEGER,
  Bpm REAL, KeyRoot TEXT, Mode TEXT,
  Energy REAL, Arousal REAL, Valence REAL,
  MoodLabel TEXT, MoodSource TEXT, MoodConfidence REAL,
  FeaturesJson TEXT, Sampled INTEGER,
  AnalyzerVersion INTEGER, AnalyzedAt INTEGER
)
```

- `AudioHash` = parcial SHA-256 de `sync::manifest` (primeros/últimos 64 KiB + tamaño). Es la misma huella que ya usa el sync; en v5 el móvil usa el hash **source** del manifest, no el del archivo Opus servido.
- **Caveat:** editar tags cambia la huella (los tags viven en la cabecera) y huerfana el análisis. Se acepta y se documenta; un hash de audio decodificado sería caro. Re-analizar es barato comparado con re-alinear.
- `Bpm`: `TrackAnalysis` es la fuente de verdad. `Track.BeatsPerMinute` queda legacy/sin uso hasta que una vista lo necesite; no se duplica.
- Se recalcula si cambia `AnalyzerVersion`, `AudioHash`, `FileSize` o `FileMtime`.

---

## 6. Capacidad 4 — Playlists automáticas

### v1 (sin embeddings)

`GET /v1/library/tracks/{id}/similar` combina:

- Distancia de features normalizadas (si hay análisis).
- Metadata: artista, género, año, álbum.
- Señales de uso: love suma, skip resta, play_count pondera.
- Fallback sin features: metadata + artista + género.

El agente compone: `search` → `similar` (o `analyze` en lote) → `playlist create`. La playlist resultante es un `.m3u8` estático, igual que las que crea el usuario.

### v2 (embeddings)

El peer calcula embeddings (512 dims, f16, ~1 KB/pista); la app guarda BLOB y hace coseno en Rust. 50k pistas ≈ 50 MB. Sin vector DB.

**CLAP primero, MERT opcional.** CLAP es texto-a-audio: permite "guitarras atmosféricas melancólicas" sin tags ni letras, que es exactamente la palanca de un agente que arma playlists desde lenguaje natural. MERT suele ser mejor para similitud audio-a-audio pura. Verificar licencias antes de empaquetar: MERT puede ser no comercial; CLAP (LAION) suele ser más permisiva.

### Límites y reconciliación con el roadmap

- El roadmap descartó "radio de biblioteca" y "listas inteligentes auto-generadas" por bloat. Esto **no** las revive: no hay reglas que se re-ejecutan ni radio en la UI. Hay una playlist **generada una vez** que el usuario guarda o descarta. Si se quiere re-generar, la vuelve a pedir al agente.
- Sin embeddings, "similar" es bueno para energía/época/artista, flojo para "suena parecido" tímbrico.
- Mood labels subjetivos: la playlist es una sugerencia, no una promesa.

---

## 7. Capacidad 5 — Reparación de letras

### Reuso

El pipeline actual ya hace: alinear letra existente (wav2vec2), escribir letra si falta (Whisper Turbo/Studio) y reparar timings (`local_lyrics_repair`). Todo **Windows-only** hoy.

### Flujo agéntico

1. `GET /v1/lyrics/{id}` → letra actual, fuente, `hasWordTiming`.
2. El agente (LLM) corrige el texto: errores de transcripción, estrofas mal cortadas, idioma mezclado.
3. **Si conserva los timestamps**, `POST /v1/lyrics/{id}` con un LRC válido y `overwrite` explícito (la app valida con `parse_lrc`; si no parsea, 422; si pisa un archivo del usuario, deja `.bak`).
4. **Si devuelve texto plano** (o quiere re-timear), `POST /v1/lyrics/{id}/align` con `{text, engine}`. La app/peer alinea y **solo persiste el LRC resultante si valida**. Si el peer se cayó, la letra anterior queda intacta.
5. Para reparar sin tocar el archivo del usuario hasta el final: el `align` con `text` es el camino seguro; el `POST` directo es para cuando el LLM ya devolvió LRC válido.

### Límites

- Sin audio no hay word timings nuevos: reparar texto y re-alinear es el único camino correcto.
- Un `.lrc` del usuario no se pisa por defecto; `overwrite:true` es una decisión explícita y siempre deja `.bak`.
- Android necesita el almacén app-private (§8) para persistir el resultado.
- El LLM puede cambiar el significado; el contrato es "corregir sin reescribir". La app no lo puede verificar: lo revisa el usuario o el agente muestra el diff.

---

## 8. Datos nuevos y migraciones

1. **`agent.json`** en `<appData>`: `{port, token, pid}`. Token 32 bytes hex; escritura atómica (temp + rename) al arrancar.
2. **`Track.AudioHash`** (ALTER TABLE + índice): parcial SHA-256 del manifest, calculado en el indexer. Migración con backfill para filas existentes (lazy al primer uso o job de indexado).
3. **`TrackAnalysis`** (migración SQLite, `user_version + 1`): PK `AudioHash`, `TrackPath` indexado, features y mood con procedencia.
4. **`Lyrics`** app-private: `(AudioHash PK, TrackPath, Lrc, Source, UpdatedAt)`. Orden de resolución: app-private → sidecar legible → tags embebidos → LRCLIB. Al guardar: intentar sidecar; si no es escribible (Android), DB. `has_lyrics` se actualiza en ambos casos, y el indexer deja de depender solo de `has_adjacent_lrc` en plataformas donde el sidecar no se puede leer.
5. **Playlists app-private en Android**: `default_playlists_dir()` debe resolver a `<appData>/Playlists` con un `cfg(target_os = "android")` explícito, no confiar en que `dirs::audio_dir()` devuelva `None`. Export/import `.m3u8` vía SAF queda como opción posterior. En desktop sigue `<Music>/Ciacco/Playlists`.
6. **`compute-peers.json`**: peers emparejados (`url`, `token`, `name`, `lastSeen`, `capabilities`). Nunca se sincroniza con el teléfono.
7. Sin cambios en el protocolo de sync v4 en este plan. El análisis no viaja PC↔móvil; se regenera o se pide al peer. La clave independiente de path se deja lista para v5.

---

## 9. Seguridad y privacidad

- **Loopback only** (`127.0.0.1`), token Bearer en cada request (incluido `/v1/status`), validación de `Host` loopback, archivo `agent.json` con escritura atómica. Sin CORS (no hay navegador). Esto también cubre DNS rebinding: sin CORS, un sitio no puede mandar el header `Authorization` en un request cross-origin.
- **Sin operaciones destructivas en v1**: borrar playlists, quitar carpetas y borrar archivos quedan en la UI.
- **Prompt injection**: metadata y letras son texto de terceros. Las tools MCP deben declararlo; la app nunca interpreta texto como instrucciones. Un agente que lee una letra maliciosa no debe ejecutar acciones por ella.
- **Colab**: token por sesión, pairing string (no URL con token), límites de tamaño, borrado de uploads, sin logs de contenido, aviso de privacidad. El túnel es público: el token es la única barrera.
- **Claves de LLM**: v1 no las guarda. Si se agrega Gemini directo, va a Credential Manager/Keystore, no a `settings.json` plano (decisión abierta).
- **Doble escritor**: descartado por diseño (D1). SQLite WAL + `busy_timeout` ya está.

---

## 10. Fases, esfuerzo y criterios

Esfuerzo aproximado para una persona; con Claude Code, bastante menos. La fase 0a es el cimiento compartido; 0b y 1 pueden correr en paralelo.

| Fase | Entregable | Depende de | Esfuerzo | Criterio de terminado |
|---|---|---|---|---|
| **0a. Cimiento** | `JobManager` (cola, estados, progreso, cancelación) + `Track.AudioHash` con backfill + `Lyrics` app-private + playlists app-private en Android | — | 4–6 días | Tests de jobs; un rename de carpeta conserva letra/análisis; en Android las playlists se crean en app-data |
| **0b. Base agéntica (desktop)** | Listener loopback + `agent.json`, ~15–18 endpoints, CLI `ciacco`, `ciacco mcp`, lanzamiento `--tray`, tests | 0a | 1–1.5 sem | Claude/Cursor operan la app: buscar, reproducir, playlist, letras, análisis; auth/Host verificados |
| **1. Usuario sin PC** | Downsample WAV en cliente, cliente de compute peer, protocolo `/v1`, notebook Colab con pairing string, pairing en Ajustes, jobs atados al FGS `dataSync`, alineado remoto en Android | 0a | 2–3 sem | Flujo completo del §4 en un Android real, sin PC, con upload < 90 MB y reanudación tras pantalla apagada |
| **2. Percepción** | DSP local (desktop + Android), `TrackAnalysis`, `analyze` job, `similar`, UI mínima de mood | 0a | 2–3 sem | Analizar 100 pistas y obtener features estables; `similar` devuelve resultados sensatos |
| **3. Flujos LLM** | Reparación de letras con `text` en align, `overwrite`+`.bak`, prompts/contratos, generación de playlists vía MCP | 0b + 2 | 1–2 sem | Un agente corrige una letra real y re-alinea sin pisar la anterior hasta validar; crea una playlist sin tocar la UI |
| **4. Embeddings** | CLAP (texto-audio) en peer, BLOB, coseno, `similar` v2; MERT opcional | 1 + 2 | 2–3 sem | "Suena parecido" y búsqueda por lenguaje natural superan al metadata-only en una muestra real |
| **5. Opcional** | Adapters RunPod/PC propio, servicio hospedado, import/export SAF | 1 | 1–2 sem c/u | Peer alternativo funciona sin cambios en la app |

**Camino crítico:** 0a → 1 desbloquea al usuario sin PC; 0a → 0b → 3 desbloquea al agente de escritorio; 0a → 2 desbloquea SoundEvaluate. 0b y 1 se pueden hacer en paralelo después de 0a.

---

## 11. Fuera de alcance (explícito)

- Un agente autónomo **dentro** de la app: no hay LLM local corriendo solo. La app es proveedora de herramientas.
- iOS, backend en la nube propio, hosting de biblioteca, streaming remoto.
- Descarga/DRM de streaming (ya descartado en el roadmap).
- Escritura de tags embebidos (riesgo de corromper FLAC, ya descartado).
- Playlists inteligentes que se regeneran solas; radio de biblioteca en la UI.
- Control remoto por LAN de la app (el agente es loopback; el control del teléfono ya existe con `POST /control`).
- TLS y tokens por dispositivo para sync (roadmap aparte).
- Sincronizar análisis/embeddings entre PC y móvil en v1.
- Auto-arranque headless de la app.

---

## 12. Decisiones propuestas y preguntas abiertas

**Propuestas en esta revisión (a confirmar):**

1. **Colab**: se acepta como cómputo interactivo con aviso, pero la UI se llama "Conectar tu propia GPU" y ofrece PC / Colab / RunPod en igualdad. El producto no depende narrativamente de Colab.
2. **Gemini**: solo vía agente/MCP en v1; cero API keys dentro de la app.
3. **Almacén de letras**: tabla SQLite con PK por `AudioHash`; export manual por CLI.
4. **Análisis PC↔móvil**: protocolo v4 congelado; clave independiente de path desde hoy; sync en v5.
5. **Embeddings**: CLAP primero por texto-audio; MERT solo si la similitud audio-audio lo justifica; licencias como gate.
6. **Pairing de un solo teléfono**: string `ciacco-pair://` + portapapeles; sin rendezvous en v1.
7. **Storage Android**: app-private es el camino principal para letras y playlists; probar en dispositivo en 0a y no depender de `dirs::audio_dir()`.

**Preguntas abiertas:**

1. **ToS de Colab**: ¿alcanza el aviso y los tres adapters, o querés que RunPod sea el recomendado por defecto para usuarios sin PC?
2. **Licencias de embeddings**: confirmar CLAP (LAION) y MERT antes de la fase 4; si MERT es no comercial, queda fuera del binario y solo vive en el peer.
3. **Límite real de Cloudflare**: verificar con un PUT de 90 MB en la fase 1; si el quick tunnel corta antes, bajar el cap o partir el upload.
4. **Tope de `dataSync`**: confirmar el comportamiento en Android 15+ con lotes largos y definir la UX de reanudación entre sesiones.
