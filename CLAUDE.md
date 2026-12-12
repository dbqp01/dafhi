# Ciacco (Tauri 2 + Svelte 5 + Rust)

## Comandos (Windows, Git Bash)

- `npm run check` — svelte-check (línea base: 0 errores, 0 warnings).
- `cargo check|test|clippy --manifest-path src-tauri/Cargo.toml`.
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` (sin rustfmt.toml; defaults).
- `npm run tauri ...` — CLI local 2.13.0. No usar `cargo tauri` (global 2.12.6, desactualizado).
- Android: solo compila en GitHub Actions (`.github/workflows/android-apk.yml`, tags `v*`); localmente no hay JDK/SDK/NDK.

## Contrato IPC (4 capas a mano)

Cada comando existe en: `#[tauri::command]` + `generate_handler!` (`src-tauri/src/lib.rs`), wrapper `invoke` (`src/lib/api.ts`) y tipos en `src/lib/types.ts` / `src-tauri/src/models.rs`. Cambiar las 4 a la vez: un rename compila en ambos lados y falla en runtime. Args Rust snake_case ↔ claves camelCase en JS. En el preview web (`npm run dev`) no hay backend Tauri: guardar con `isTauriRuntime()`.

## Svelte 5

Solo runas y eventos modernos (`onclick`, nunca `on:click` ni `export let`). Listas grandes de librería con `$state.raw` + reasignación. Filtros con `$derived.by`; `$effect` solo para DOM/tema. Limpiar listeners y timers al desmontar. `src/lib/stores/app.svelte.ts` es el singleton de estado: no duplicar estado en componentes.

## CLI agéntica

- `cli/` — binario `ciacco` y `ciacco mcp`; habla con la API loopback de la app (token en `agent.json`, nunca commitearlo). Uso y límites en `cli/README.md`.
- Reglas para agentes: `docs/reglas-uso-agentico.md`.
- Plugin/skill de Claude Code: `.claude-plugin/marketplace.json` y `plugins/ciacco/`.

## Release

Usar la skill `release`. La versión vive en 3 archivos (`package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`). El remoto de publicación es `v2` (dbqp01/ciacco); pasar siempre `-R dbqp01/ciacco` a `gh release` / `gh run`.

## Archivos locales (no commitear)

`.claude/settings.local.json`, `.serena/project.local.yml`, `.serena/cache/`.
