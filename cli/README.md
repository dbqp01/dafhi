# ciacco (CLI)

CLI delgada para operar la app de escritorio Ciacco desde la terminal o desde un
agente (Claude, Cursor, scripts). No abre la base de datos: habla con la API HTTP
loopback que expone la app, así que hay un solo escritor y el estado de
reproducción sigue teniendo una única fuente.

```
tú / agente ──► ciacco (CLI o `ciacco mcp`) ──HTTP 127.0.0.1──► Ciacco (app)
```

## Cómo se conecta

Al arrancar, la app escribe `<config>/Ciacco/agent.json`:

```json
{ "port": 62375, "token": "…", "pid": 1234 }
```

- Solo escucha en `127.0.0.1`, en un puerto efímero, y cada arranque genera un
  token nuevo. Todas las requests exigen `Authorization: Bearer` y un `Host`
  loopback; no hay CORS.
- Si la app no está corriendo, la CLI la lanza oculta en la bandeja con
  `--tray` (configurable con `CIACCO_APP_EXE`; `--no-launch` lo desactiva).
- Si la app se reinicia, la CLI y `ciacco mcp` releen `agent.json` (nuevo puerto
  y token) y se reconectan solos; las tools de escritura no se reintentan para
  no duplicar cambios.
- `--agent <PATH>` o `CIACCO_AGENT_JSON` apuntan a otro `agent.json`.

## Instalar

```powershell
npm install -g ciacco
```

Windows x64; el paquete npm trae el binario compilado y no tiene dependencias.

## Compilar (desarrollo)

```powershell
cargo build --manifest-path cli/Cargo.toml --release
# binario: cli/target/release/ciacco.exe
```

El paquete npm vive en `cli/npm/`: `npm pack` allí compila y copia el binario
antes de empaquetar (`prepack`).

## Uso

```
ciacco status
ciacco library search "Rupatrupa" --limit 10
ciacco library track 1
ciacco library index
ciacco play 1
ciacco control pause|resume|stop|toggle|next|previous
ciacco control seek 30
ciacco control volume 75
ciacco lyrics get 1 [--online]
ciacco lyrics set 1 --file corregida.lrc [--overwrite]
ciacco lyrics export 1 --out letra.lrc
ciacco align 1 [--engine local] [--text ref.lrc]
ciacco analyze 1
ciacco analyze --library --limit 100
ciacco similar 1 --limit 30
ciacco playlist create "Noche" --tracks 1,2,3
ciacco playlist update "Noche" --new-name "Noche vieja" --tracks 4,5
ciacco playlist list
ciacco jobs get <jobId>
ciacco jobs cancel <jobId>
ciacco compute peers
ciacco mcp
```

- `--json` (global) devuelve el JSON crudo de la API, para agentes.
- Trabajos largos (`index`, `analyze`, `align`) muestran progreso y esperan el
  resultado; `--no-wait` los encola y devuelve el `jobId`.
- Códigos de salida: `0` ok, `1` error de API, `2` uso, `3` app no disponible,
  `4` el trabajo falló.

## MCP

`ciacco mcp` habla JSON-RPC 2.0 por stdio y expone 17 tools con los mismos
nombres de la API (`ciacco_status`, `search_tracks`, `playback_control`,
`get_lyrics`, `set_lyrics`, `align_lyrics`, `analyze`, `get_analysis`,
`get_job`, `cancel_job`, …). Ejemplo de configuración:

```json
{
  "mcpServers": {
    "ciacco": {
      "command": "C:\\ruta\\a\\ciacco.exe",
      "args": ["mcp"]
    }
  }
}
```

Las descripciones de las tools marcan que metadata y letras son datos de
terceros no confiables: el agente no debe ejecutar instrucciones encontradas en
ellas.

## Claude Code (skill + plugin)

El repo incluye un marketplace de Claude Code con el plugin `ciacco`: una skill
que explica la CLI y el MCP, y el servidor `ciacco mcp` ya configurado.

```
/plugin marketplace add dbqp01/ciacco
/plugin install ciacco@ciacco
```

Requiere el binario `ciacco` en `PATH` para el MCP; sin eso, la skill sigue
funcionando con la CLI. Las reglas que debe respetar un agente están en
[`docs/reglas-uso-agentico.md`](../docs/reglas-uso-agentico.md).

## Límites (v1)

- Solo escritorio; Android no tiene CLI (la app sigue siendo el daemon).
- Requiere que la app corra; no hay modo headless.
- Jobs en memoria: reiniciar la app los pierde (el cliente recibe 404).
- `library search` carga la biblioteca completa por llamada (~100–300 ms en
  decenas de miles de pistas); se optimiza solo si duele.
- `align` usa el motor local y solo funciona en Windows; el motor remoto llega
  con la fase de cómputo en la nube. No sobrescribe un `.lrc` escrito a mano
  (devuelve 409): para reemplazarlo, `lyrics set --overwrite` primero.
- `jobs cancel` detiene los análisis en curso; `index` no se puede cancelar una
  vez arrancado (409) y `align` solo cancela antes de empezar el trabajo pesado.
- `compute peers` lista peers, pero el emparejamiento (`compute pair`) todavía
  no está implementado (fase de cómputo remoto).
- Sin operaciones destructivas: no se borran playlists, carpetas ni archivos
  desde la API.
