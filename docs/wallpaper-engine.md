# Wallpaper para Wallpaper Engine

Escena web (HTML/CSS/JS, sin servidor ni build) que muestra lo que suena en Ciacco:
la C de la marca convertida en un disco de luz hecho con la portada, el lockup
`[C] iacco` de la app, la letra con la animación de `SyncedLyrics` y los botones de
`PlaybackBar`, sobre un fondo Rorschach sinestésico que sigue al audio. Se importa
desde el editor de Wallpaper Engine como wallpaper web.

## Instalar

1. Ciacco → Ajustes → Pantalla → **Wallpaper para Wallpaper Engine** → **Instalar…**
2. Elegí una carpeta. Se crea `CiaccoWallpaper/` con `index.html`, `style.css`,
   `wallpaper.js`, `ciacco-live.js`, `ciacco-lyrics.js` y `LEEME.txt`.
3. Wallpaper Engine → Editor → **Crear wallpaper** → **Web** → elegí
   `CiaccoWallpaper/index.html` → guardá y aplicá.
4. Al aplicar, aceptá **Audio recording** para que el aura, el fondo y la onda usen el
   audio del escritorio. La integración de medios de WE (Ajustes → General) aporta
   portada y colores; sin ella Ciacco igual entrega la ficha y la escena dibuja una
   portada generada.

El instalador escribe solo esos seis archivos y guarda la ruta elegida en
`app_data_dir/wallpaper-target.txt`. Ajustes la vuelve a leer al abrir, así que la
ruta sigue visible después de reiniciar. `project.json` lo crea y administra
Wallpaper Engine al guardar el proyecto; no debe escribirse a mano.

## La escena

- La C es una cinta hecha con el centro de la portada, recortado y envuelto como un
  disco: gira mientras suena, acelera con los bajos y al cambiar de pista, y se
  endereza sola al pausar. Una C interior fina gira al revés, como el logo.
- La portada ocupa el centro de la C (el punto del logo). Un click la usa para
  play/pause.
- El encabezado y el sobre en reposo usan el lockup de la app: la C de `BrandMark`
  (arcos que se dibujan, giro al reproducir, asentamiento al pausar y vaivén en
  reposo) como inicial de `iacco`.
- Detrás, un Rorschach sinestésico: una silueta bilateral trazada por armónicos, con
  cuerpo oscuro, lóbulos, venas, anillos y esporas espejadas. Cada lóbulo y espora
  responde a su banda del espectro, los colores salen de la portada con desvíos de
  tono por banda, el golpe lanza anillos de tinta y el puntero inclina apenas el
  conjunto. El aura dibuja el espectro alrededor de la C.
- La letra porta `SyncedLyrics`: dos copias por palabra (base + tinta), borde
  enmascarado que avanza, resorte por letra al iluminarse y estados activa/cerca/
  pasada. Click en una palabra salta a su tiempo.
- El transporte porta `PlaybackBar`/`PlayGlyph`: botón central con halo que crece con
  la energía y anillo en cada golpe, anterior/siguiente redondos y cruce animado
  play/pausa.
- La barra ondulada cambia de altura con los bajos. Click o arrastre para buscar; el
  anillo de la C también es un seek (click o arrastre sobre la banda).
- Wallpaper Engine solo entrega click izquierdo sobre el escritorio: no hay rueda,
  teclado, click derecho ni modificadores. Por eso todos los controles son de puntero.
- Con `prefers-reduced-motion`, la escena queda quieta: sin resortes, sin anillo de
  golpe y con la palabra en curso iluminada sin barrido.

## Datos en vivo

`wallpaper_bridge.rs` corre con la app (solo escritorio) y escribe en la carpeta
instalada:

- `ciacco-live.js` — `window.CIACCO_LIVE = {…}` cada 1 s reproduciendo (3 s en pausa):
  estado, posición, duración, niveles, `accent`, ficha completa de la pista y
  `remote: { port, token }` cuando el canal de control está activo.
- `ciacco-lyrics.js` — `window.CIACCO_LYRICS = {…}` solo al cambiar de pista, con la
  letra ya resuelta por `Integrations::get_lyrics` (la misma que usa la app; respeta
  los ajustes de letras locales/online y `.lrc`).

La escena los sondea cada segundo con `<script src="…?t=…">` relativo, que funciona
desde `file:///` sin depender de CORS. Si los archivos faltan o tienen más de 8 s, usa
las APIs de medios de WE y, si tampoco hay, queda en reposo.

### Controles

La escena manda las acciones a `http://127.0.0.1:<port>/wallpaper` con un POST JSON
`{ token, action, positionMs?, volume? }`. El listener escucha solo en loopback, valida
un token nuevo en cada arranque y reusa `emit_sync_control` (la misma cola de la app).
Acciones: `toggle`, `play`, `pause`, `next`, `previous`, `seek`, `volume`.

## Desarrollo

- Archivos fuente: `src-tauri/wallpaper-engine/`.
- Preview sin Wallpaper Engine: `python -m http.server 8787 --directory src-tauri/wallpaper-engine`
  y abrir `http://localhost:8787/?demo` (demo con portada generada, letra y controles).
- Sin `?demo` y sin las APIs de WE ni el puente, la escena queda en reposo.
- El servidor de Python cachea los archivos; recargá con un `?t=` nuevo en la URL.
- Al cambiar `style.css` o `wallpaper.js`, subí su `?v=` en `index.html`: la WebView
  de Wallpaper Engine también cachea por URL.

## Contrato con Wallpaper Engine

| API | Uso |
| --- | --- |
| `wallpaperRegisterMediaPropertiesListener` | título, artista, álbum, géneros |
| `wallpaperRegisterMediaThumbnailListener` | portada en data URL + colores primario/secundario/terciario |
| `wallpaperRegisterMediaPlaybackListener` | estado 0/1/2 (detenido/reproduciendo/pausa) |
| `wallpaperRegisterMediaTimelineListener` | posición y duración en segundos; se interpola con `performance.now()` |
| `wallpaperRegisterAudioListener` | 128 bandas (0–63 izquierda, 64–127 derecha) para el aura, el fondo, el giro de la C, el pulso y la onda de la barra |

Los listeners se registran al final del `<body>`, apenas se evalúa el script.
