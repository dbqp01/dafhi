<script lang="ts">
    import { onDestroy, onMount } from 'svelte';
    import { AlertTriangle, Check, Download, RefreshCw, Trash2, Zap } from 'lucide-svelte';
    import { appStore } from '../stores/app.svelte';
    import type { LocalSyncPlan } from '../types';

    const engines: {
        id: LocalSyncPlan;
        name: string;
        profile: string;
        flow: string;
        specs: string;
    }[] = [
        {
            id: 'lite',
            name: 'Lite',
            profile: 'Ligero · CPU',
            flow: 'Letra existente → tiempos',
            specs: 'wav2vec2 int8 · ~380 MB',
        },
        {
            id: 'basic',
            name: 'Turbo',
            profile: 'Escritorio · GPU opcional',
            flow: 'Audio → transcribe y alinea',
            specs: 'Whisper turbo q8 + wav2vec2 · ~1.1 GB',
        },
        {
            id: 'medium',
            name: 'Studio',
            profile: 'PC potente · NVIDIA 5 GB',
            flow: 'Audio complejo → máxima precisión',
            specs: 'Whisper large-v3 f16 + wav2vec2 · ~3.4 GB',
        },
        {
            id: 'auto',
            name: 'Smart',
            profile: 'Automático',
            flow: 'Lite si hay letra · Whisper si falta',
            specs: 'Lite · Turbo · Studio si hace falta',
        },
    ];

    let removeArmed = $state(false);
    let libraryArmed = $state(false);
    let removeTimer: ReturnType<typeof setTimeout> | null = null;
    let libraryTimer: ReturnType<typeof setTimeout> | null = null;

    const status = $derived(appStore.localAlignStatus);
    const ready = $derived(status?.ready ?? false);
    const busy = $derived(status?.state === 'downloading' || status?.state === 'extracting');
    const supported = $derived(status?.supported ?? true);
    const error = $derived(status?.error ?? null);
    const job = $derived(appStore.syncJob);
    const plan = $derived(appStore.settings.localSyncPlan);
    const libraryCount = $derived(appStore.tracks.length);
    const mediumReady = $derived(status?.mediumSupported ?? false);
    const whisperModels = $derived(status?.whisperModels ?? []);

    const activeName = $derived(
        engines.find((engine) => engine.id === plan)?.name ?? 'Lite',
    );

    const percent = $derived.by(() => {
        if (!status?.totalBytes) return null;
        return Math.max(
            0,
            Math.min(100, Math.round((status.downloadedBytes / status.totalBytes) * 100)),
        );
    });

    const jobPercent = $derived.by(() => {
        if (!job || job.total === 0) return 0;
        return Math.round((job.done / job.total) * 100);
    });

    const stateLabel = $derived.by(() => {
        if (!supported) return 'Solo disponible en Windows';
        switch (status?.state) {
            case 'downloading':
                return 'Descargando motor';
            case 'extracting':
                return 'Instalando motor';
            case 'error':
                return 'La instalación falló';
            case 'ready':
                return 'Motor listo';
            default:
                return ready ? 'Motor listo' : 'Motor sin instalar';
        }
    });

    const disk = $derived.by(() => {
        switch (plan) {
            case 'medium':
                return '~2.8 GB (large-v3 + wav2vec2 + CUDA)';
            case 'basic':
                return status?.whisperBackend === 'cuda'
                    ? '~2.2 GB (turbo + wav2vec2 + CUDA)'
                    : '~1 GB (turbo + wav2vec2)';
            case 'auto':
                return mediumReady
                    ? '~2.8 GB (turbo + large-v3 + wav2vec2 + CUDA)'
                    : status?.whisperBackend === 'cuda'
                      ? '~2.2 GB (turbo + wav2vec2 + CUDA)'
                      : '~1 GB (turbo + wav2vec2)';
            default:
                return '~380 MB';
        }
    });

    // One short size figure; the verbose breakdown lives in the tech notes.
    const firstRunSize = $derived.by(() => {
        if (plan === 'medium') return '~2.3 GB';
        if (plan === 'basic') return status?.whisperBackend === 'cuda' ? '~1.8 GB' : '~1 GB';
        if (plan === 'auto') return mediumReady ? '~2.3 GB' : '~1 GB';
        return '~378 MB';
    });

    function formatBytes(bytes: number): string {
        if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
        const mb = bytes / (1024 * 1024);
        return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`;
    }

    // One glyph replay per selection; the keyed block remounts only the chosen card.
    let glyphReplay = $state<Record<LocalSyncPlan, number>>({
        lite: 0,
        basic: 0,
        medium: 0,
        auto: 0,
    });

    async function selectEngine(id: LocalSyncPlan) {
        if (!supported || id === plan || busy) return;
        if (id === 'medium' && !mediumReady) {
            appStore.showToast('Studio necesita una GPU NVIDIA dedicada de 5 GB o más');
            return;
        }
        glyphReplay[id] += 1;
        await appStore.updateSettings({ localSyncPlan: id });
        void appStore.refreshLocalAlignStatus();
    }

    async function selectModel(id: string) {
        if (!supported || busy) return;
        const model = whisperModels.find((option) => option.id === id);
        if (!model || !model.allowed || model.selected) return;
        await appStore.updateSettings({ whisperModelId: id });
        void appStore.refreshLocalAlignStatus();
    }

    function toggleRepair() {
        void appStore.updateSettings({
            localLyricsRepair: !appStore.settings.localLyricsRepair,
        });
    }

    function armRemove() {
        if (removeTimer) clearTimeout(removeTimer);
        if (removeArmed) {
            removeArmed = false;
            removeTimer = null;
            void appStore.removeLocalAlignModel();
            return;
        }
        removeArmed = true;
        removeTimer = setTimeout(() => {
            removeArmed = false;
            removeTimer = null;
        }, 5000);
    }

    function startLibrary() {
        if (job?.running || libraryCount === 0) return;
        if (libraryTimer) clearTimeout(libraryTimer);
        if (!libraryArmed) {
            libraryArmed = true;
            libraryTimer = setTimeout(() => {
                libraryArmed = false;
                libraryTimer = null;
            }, 5000);
            return;
        }
        libraryArmed = false;
        libraryTimer = null;
        void appStore.startLibrarySync();
    }

    function downloadModel() {
        void appStore.prepareLocalAlignModel();
    }

    function cancelDownload() {
        void appStore.cancelLocalAlignDownload();
    }

    onMount(() => {
        void appStore.refreshLocalAlignStatus();
    });

    // Poll progress only while a model is actually downloading or extracting.
    $effect(() => {
        const state = appStore.localAlignStatus?.state;
        if (state !== 'downloading' && state !== 'extracting') return;
        const timer = setInterval(() => void appStore.refreshLocalAlignStatus(), 700);
        return () => clearInterval(timer);
    });

    onDestroy(() => {
        if (removeTimer) clearTimeout(removeTimer);
        if (libraryTimer) clearTimeout(libraryTimer);
    });
</script>

{#snippet engineGlyph(id: LocalSyncPlan, replay: boolean)}
    <svg class="engine-glyph" class:gl-replay={replay} viewBox="0 0 300 32" aria-hidden="true">
        {#if id === 'lite'}
            <g class="gl-step-1 gl-quiet">
                <path d="M2 7h84M2 16h62M2 25h78" />
            </g>
            <g class="gl-step-2">
                <path d="M104 16h28M126 11l6 5-6 5" />
            </g>
            <g class="gl-step-3 gl-quiet">
                <path d="M150 16h148" />
                <path d="M162 9v14M195 9v14M228 9v14M261 9v14M294 9v14" />
            </g>
            <g class="gl-step-4">
                <circle class="gl-dot" cx="195" cy="16" r="3" />
            </g>
        {:else if id === 'basic'}
            <g class="gl-step-1 gl-wave">
                <path
                    d="M2 16h6M12 16v-7M17 16v-12M22 16v-5M27 16v-14M32 16v-8M37 16v-10M42 16v-4M47 16v-12M52 16v-6M57 16v-9M62 16v-3M67 16v-10M72 16v-6M77 16v-11M82 16v-4M87 16h5"
                />
            </g>
            <g class="gl-step-2">
                <path d="M104 16h28M126 11l6 5-6 5" />
            </g>
            <g class="gl-step-3 gl-quiet">
                <path d="M150 9h148M150 17h118M150 25h134" />
            </g>
        {:else if id === 'medium'}
            <g class="gl-step-1 gl-wave">
                <path
                    d="M2 16h4M9 16v-9M12 16v-4M15 16v-12M18 16v-6M21 16v-10M24 16v-3M27 16v-11M30 16v-5M33 16v-8M36 16v-4M39 16v-13M42 16v-6M45 16v-9M48 16v-3M51 16v-11M54 16v-5M57 16v-7M60 16v-4M63 16v-10M66 16v-6M69 16v-8M72 16v-2M75 16v-9M78 16v-5M81 16v-7M84 16v-3M87 16h5"
                />
            </g>
            <g class="gl-step-2">
                <path d="M104 16h28M126 11l6 5-6 5" />
            </g>
            <g class="gl-step-3 gl-quiet">
                <path d="M150 8h148M150 15h120" />
                <path d="M150 26h148" />
                <path d="M162 22v8M194 22v8M226 22v8M258 22v8M290 22v8" />
            </g>
        {:else}
            <g class="gl-step-1">
                <path d="M4 16h14" />
                <circle class="gl-dot" cx="22" cy="16" r="3" />
            </g>
            <g class="gl-step-2 gl-quiet">
                <path d="M27 16c18 0 18-9 38-9" />
                <path d="M27 16c18 0 18 9 38 9" />
            </g>
            <g class="gl-step-3 gl-quiet">
                <path d="M72 7h218M72 12h160" />
            </g>
            <g class="gl-step-4 gl-wave">
                <path
                    d="M72 25h6M84 25v-6M91 25v-11M98 25v-4M105 25v-9M112 25v-6M119 25v-12M126 25v-5M133 25v-8M140 25v-3M147 25v-10M154 25v-6M161 25v-8M168 25v-4M175 25v-7M182 25v-10M189 25v-5M196 25v-8M203 25v-3M210 25v-9M217 25v-6M224 25v-8M231 25h8"
                />
            </g>
        {/if}
    </svg>
{/snippet}

<section class="sync-view">
    <div class="sync-inner">
        <header class="sync-head">
            <div class="head-copy">
                <span class="kicker">Tu música <span class="kicker-index">07</span></span>
                <h1>Letras a tiempo</h1>
                <p class="lede">Alinea una letra existente o créala desde el audio, sin salir de la app.</p>
            </div>
            <div class="engine-status" class:ready class:busy aria-live="polite">
                <span class="status-label">Motor</span>
                <span class="status-value">
                    {#if busy}
                        Instalando
                    {:else if ready}
                        {stateLabel}
                    {:else}
                        Sin instalar
                    {/if}
                </span>
            </div>
        </header>

        {#if !supported}
            <div class="notice" role="status">
                <AlertTriangle size={17} />
                <div>
                    <strong>El motor de letras solo está disponible en Windows por ahora.</strong>
                    <p>En otros sistemas puedes seguir usando el pipeline externo del proyecto.</p>
                </div>
            </div>
        {/if}

        <section class="group">
            <div class="group-head">
                <h2>Motor de letra</h2>
                <p>Define qué hace «Letras» en cada canción.</p>
            </div>
            <div class="engine-grid" role="radiogroup" aria-label="Motor de letra">
                {#each engines as engine, i (engine.id)}
                    {@const active = plan === engine.id}
                    {@const locked = engine.id === 'medium' && !mediumReady}
                    <button
                        type="button"
                        class="engine-card"
                        class:active
                        class:locked
                        role="radio"
                        aria-checked={active}
                        disabled={busy || locked || !supported}
                        style="--i:{i};"
                        onclick={() => selectEngine(engine.id)}
                    >
                        <span class="engine-top">
                            <span class="engine-index tabular-num" aria-hidden="true">
                                {String(i + 1).padStart(2, '0')}
                            </span>
                            {#if active}
                                <span class="engine-badge"><Check size={13} /> Activo</span>
                            {:else if locked}
                                <span class="engine-badge muted">Requiere GPU</span>
                            {:else}
                                <span class="engine-ring" aria-hidden="true"></span>
                            {/if}
                        </span>
                        <span class="engine-name">{engine.name}</span>
                        <span class="engine-profile">{engine.profile}</span>
                        {#key glyphReplay[engine.id]}
                            {@render engineGlyph(engine.id, glyphReplay[engine.id] > 0)}
                        {/key}
                        <span class="engine-flow">{engine.flow}</span>
                        <span class="engine-specs">{engine.specs}</span>
                    </button>
                {/each}
            </div>
            <p class="engine-note">La separación de voz para mezclas densas sigue en desarrollo.</p>
        </section>

        <section class="group">
            <div class="group-head">
                <h2>Motor e instalación</h2>
                <p>{activeName} · {disk} en disco</p>
            </div>
            <div class="card engine">
                <div class="engine-row">
                    <div class="engine-copy">
                        <div class="state-line">
                            <span
                                class="state-dot"
                                class:ok={ready}
                                class:busy={busy}
                                class:error={status?.state === 'error'}
                            ></span>
                            <span>{stateLabel}</span>
                        </div>
                        <p class="engine-hint">
                            {#if !supported}
                                Solo disponible en Windows PC. En móvil, alinea en PC y envía con
                                Sincronización LAN.
                            {:else if busy}
                                Puedes seguir usando Ciacco mientras termina.
                            {:else if status?.state === 'error'}
                                Vuelve a intentarlo; la descarga se reanuda desde cero.
                            {:else if ready}
                                Todo corre en tu equipo, sin subir el audio.
                            {:else}
                                {firstRunSize} la primera vez; después funciona sin conexión.
                            {/if}
                        </p>
                    </div>
                    {#if supported}
                        {#if busy}
                            <button type="button" class="action secondary" onclick={cancelDownload}>
                                Cancelar
                            </button>
                        {:else if ready}
                            <button
                                type="button"
                                class="action secondary"
                                class:danger={removeArmed}
                                disabled={!!appStore.lyricsAligningPath || !!job?.running}
                                title={appStore.lyricsAligningPath || job?.running
                                    ? 'Espera a que termine el análisis en curso'
                                    : undefined}
                                onclick={armRemove}
                            >
                                <Trash2 size={15} />
                                {removeArmed ? '¿Borrar el modelo?' : 'Borrar modelo'}
                            </button>
                        {:else}
                            <button type="button" class="action primary" onclick={downloadModel}>
                                <Download size={15} />
                                Descargar motor
                            </button>
                        {/if}
                    {/if}
                </div>

                {#if busy}
                    <div class="progress-wrap">
                        <div
                            class="progress-track"
                            role="progressbar"
                            aria-label="Progreso de instalación del motor local"
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-valuenow={percent ?? undefined}
                        >
                            <div
                                class="progress-fill"
                                class:indeterminate={percent === null}
                                style:transform={percent !== null
                                    ? `scaleX(${percent / 100})`
                                    : undefined}
                            ></div>
                        </div>
                        <span class="progress-meta tabular-num" aria-live="polite">
                            {#if percent !== null}
                                {percent}% · {formatBytes(status?.downloadedBytes ?? 0)} de
                                {formatBytes(status?.totalBytes ?? 0)}
                            {:else if (status?.downloadedBytes ?? 0) > 0}
                                {formatBytes(status?.downloadedBytes ?? 0)} descargados
                            {:else}
                                Preparando descarga…
                            {/if}
                        </span>
                    </div>
                {/if}

                {#if error && supported}
                    <p class="error-line" role="alert">{error}</p>
                {/if}

                {#if supported && plan !== 'lite'}
                    <div class="models">
                        <div class="models-head">
                            <strong>Modelo de transcripción</strong>
                            <span class="models-note">
                                {plan === 'medium'
                                    ? 'Studio usa siempre Large v3'
                                    : 'Turbo y Smart usan este modelo'}
                            </span>
                        </div>
                        {#if plan === 'medium'}
                            <p class="model-hint">
                                Large v3 f16 da la máxima precisión y solo se ofrece en equipos con
                                GPU NVIDIA de 5 GB o más. Cambia a Turbo o Smart para elegir otro
                                modelo.
                            </p>
                        {:else}
                            <div class="model-list" role="radiogroup" aria-label="Modelo de transcripción">
                                {#each whisperModels as model (model.id)}
                                    <button
                                        type="button"
                                        class="model-row"
                                        class:active={model.selected}
                                        class:blocked={!model.allowed}
                                        role="radio"
                                        aria-checked={model.selected}
                                        disabled={busy || !model.allowed}
                                        onclick={() => selectModel(model.id)}
                                    >
                                        <span class="model-name">
                                            {model.label}
                                            {#if !model.allowed}
                                                <span class="model-tag">No viable</span>
                                            {:else if !model.downloaded}
                                                <span class="model-tag">Por descargar</span>
                                            {/if}
                                        </span>
                                        <span class="model-meta">
                                            {formatBytes(model.sizeBytes)}
                                            {#if model.reason}
                                                · {model.reason}
                                            {:else if model.selected}
                                                · En uso
                                            {/if}
                                        </span>
                                    </button>
                                {/each}
                            </div>
                            <p class="model-hint">
                                Los modelos f16 o large sin turbo necesitan una GPU NVIDIA
                                dedicada de 5 GB o más; en CPU o gráfica integrada no son viables.
                            </p>
                        {/if}
                    </div>
                {/if}

                <div class="gpu">
                    <Zap size={15} />
                    <div>
                        {#if status?.gpuName}
                            <strong>{status.gpuName}</strong>
                            <span class="gpu-meta">
                                {formatBytes(status.gpuVramBytes)}
                                {#if status.gpuCuda}· CUDA{/if}
                            </span>
                            <p>
                                {status.whisperBackend === 'cuda'
                                    ? 'Whisper, wav2vec2 y el separador vocal usan la GPU.'
                                    : 'Whisper usará CPU; wav2vec2 y el separador vocal usan la GPU vía DirectML.'}
                            </p>
                        {:else}
                            <strong>{status?.gpuIntegrated ?? 'Sin GPU dedicada'}</strong>
                            <span class="gpu-meta">
                                {#if status?.gpuIntegrated}Gráfica integrada{/if}
                                {#if (status?.systemRamBytes ?? 0) > 0}
                                    · {formatBytes(status?.systemRamBytes ?? 0)} de RAM
                                {/if}
                            </span>
                            <p>
                                {status?.gpuIntegrated
                                    ? 'Whisper usará CPU; el separador y wav2vec2 usan la gráfica integrada (DirectML), más lenta.'
                                    : 'Sin GPU compatible, todo se procesa en CPU y puede tardar bastante más.'}
                            </p>
                        {/if}
                    </div>
                </div>

                <div class="engine-foot">
                    <span>Windows 10/11 (64 bits), sin dependencias externas</span>
                    {#if (status?.freeDiskBytes ?? 0) > 0}
                        <span class="tabular-num">
                            {formatBytes(status?.freeDiskBytes ?? 0)} libres
                        </span>
                    {/if}
                </div>
            </div>
        </section>

        <div class="two-col">
            <section class="group">
                <div class="group-head">
                    <h2>Reparación</h2>
                    <p>Solo cuando la primera pasada no alcanza.</p>
                </div>
                <div class="card behavior">
                    <button
                        type="button"
                        class="switch-row"
                        role="switch"
                        aria-checked={appStore.settings.localLyricsRepair}
                        onclick={toggleRepair}
                    >
                        <span class="switch-copy">
                            <strong>Reparar si hay pocas coincidencias</strong>
                            <small>
                                Si la primera pasada ancla menos de la mitad de las palabras, una
                                segunda pasada realinea el mismo texto sin usar los tiempos del
                                archivo .lrc. Tarda más, pero rescata letras con tiempos malos.
                            </small>
                        </span>
                        <span
                            class="switch"
                            class:on={appStore.settings.localLyricsRepair}
                            aria-hidden="true"
                        >
                            <span class="knob"></span>
                        </span>
                    </button>
                </div>
            </section>

            <section class="group">
                <div class="group-head">
                    <h2>Biblioteca</h2>
                    <p>Una canción a la vez, sin bloquear la reproducción.</p>
                </div>
                <div class="card library">
                    {#if job?.running}
                        <div class="library-head">
                            <div>
                                <span class="library-count tabular-num">
                                    {job.done} / {job.total}
                                </span>
                                <p class="library-current" title={job.current ?? ''}>
                                    {job.cancelled
                                        ? 'Cancelando después de esta canción…'
                                        : (job.current ?? 'Preparando…')}
                                </p>
                            </div>
                            <button
                                type="button"
                                class="action secondary"
                                disabled={job.cancelled}
                                onclick={() => appStore.cancelLibrarySync()}
                            >
                                {job.cancelled ? 'Cancelando…' : 'Detener'}
                            </button>
                        </div>
                        <div
                            class="progress-track"
                            role="progressbar"
                            aria-label="Progreso de la biblioteca"
                            aria-valuemin={0}
                            aria-valuemax={100}
                            aria-valuenow={jobPercent}
                        >
                            <div
                                class="progress-fill"
                                style:transform={`scaleX(${jobPercent / 100})`}
                            ></div>
                        </div>
                        <div class="job-stats tabular-num">
                            <span>{job.created} creadas</span>
                            <span>{job.skipped} omitidas</span>
                            <span class:bad={job.failed > 0}>{job.failed} fallos</span>
                        </div>
                    {:else}
                        <p class="library-copy">
                            Recorre la biblioteca canción por canción y se detiene cuando tú
                            quieras. Puede tardar horas.
                        </p>
                        <p class="library-note">
                            {#if plan === 'lite'}
                                Lite omite las canciones sin letra. Turbo y Studio la crean
                                desde el audio.
                            {:else}
                                {activeName} también crea la letra de las canciones que no tienen
                                ninguna.
                            {/if}
                        </p>
                        <button
                            type="button"
                            class="action primary wide"
                            class:armed={libraryArmed}
                            disabled={libraryCount === 0 || !supported}
                            onclick={startLibrary}
                        >
                            <RefreshCw size={15} />
                            {#if libraryCount === 0}
                                La biblioteca está vacía
                            {:else if libraryArmed}
                                Confirmar análisis de {libraryCount} canciones
                            {:else}
                                Analizar toda la biblioteca ({libraryCount})
                            {/if}
                        </button>
                        {#if libraryArmed}
                            <p class="library-note armed-note">
                                Pulsa otra vez para empezar. Se procesarán {libraryCount} canciones.
                            </p>
                        {/if}
                    {/if}
                </div>
            </section>
        </div>

        <details class="tech">
            <summary>Requisitos y notas</summary>
            <div class="facts">
                <div class="fact">
                    <span class="fact-label">Disco</span>
                    <span class="fact-value">{disk}. Se puede borrar desde aquí.</span>
                </div>
                <div class="fact">
                    <span class="fact-label">GPU</span>
                    <span class="fact-value">
                        wav2vec2 y el separador vocal usan la GPU vía DirectML; Whisper usa CUDA
                        con una NVIDIA dedicada. Sin GPU, todo va en CPU y tarda más. Studio pide 5 GB.
                    </span>
                </div>
                <div class="fact">
                    <span class="fact-label">Red</span>
                    <span class="fact-value">Solo la primera descarga; después funciona sin conexión.</span>
                </div>
                <div class="fact">
                    <span class="fact-label">Dependencias</span>
                    <span class="fact-value">Ninguna. No requiere Python, ffmpeg ni permisos de administrador.</span>
                </div>
            </div>
        </details>
    </div>
</section>

<style>
    .sync-view {
        height: 100%;
        width: 100%;
        min-width: 0;
        overflow-y: auto;
        overflow-x: clip;
        padding: 24px 28px 48px;
        background: transparent;
    }

    /* Desktop: content starts under the floating controls, no reserved bar. */
    @media (min-width: 769px) {
        .sync-view {
            padding-top: calc(24px + var(--chrome-top));
        }
    }

    .sync-inner {
        max-width: 820px;
        margin: 0 auto;
        display: flex;
        flex-direction: column;
        gap: 24px;
    }

    .sync-head {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 24px;
        padding-bottom: 18px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .head-copy {
        display: flex;
        flex-direction: column;
        gap: 6px;
        min-width: 0;
    }

    .kicker {
        display: inline-flex;
        align-items: baseline;
        gap: 7px;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.16em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .kicker-index {
        font-family: var(--font-display);
        font-style: italic;
        font-size: 12px;
        letter-spacing: 0;
    }

    h1 {
        font-size: clamp(32px, 4vw, 44px);
        font-weight: 700;
        letter-spacing: -0.035em;
        line-height: 1.03;
        text-wrap: balance;
    }

    .lede {
        max-width: 520px;
        font-size: 13px;
        line-height: 1.55;
        color: var(--text-secondary);
    }

    .engine-status {
        flex: 0 0 auto;
        display: flex;
        flex-direction: column;
        align-items: flex-end;
        gap: 2px;
        text-align: right;
    }

    .status-label {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.12em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .status-value {
        font-family: var(--font-display);
        font-size: 17px;
        line-height: 1.2;
        color: var(--text-secondary);
    }

    .engine-status.ready .status-value {
        color: var(--color-success);
    }

    .engine-status.busy .status-value {
        color: var(--text-primary);
        animation: pulse 1.2s ease-in-out infinite;
    }

    .notice {
        display: flex;
        gap: 12px;
        padding: 10px 2px 10px 14px;
        border-left: 2px solid var(--color-warning);
        background: color-mix(in srgb, var(--color-warning) 6%, transparent);
        color: var(--text-primary);
    }

    .notice p {
        margin-top: 4px;
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .group {
        display: flex;
        flex-direction: column;
        gap: 8px;
        min-width: 0;
    }

    .group-head {
        padding: 0 4px 8px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .group-head h2 {
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
        text-wrap: balance;
    }

    .group-head p {
        margin-top: 3px;
        font-size: 12px;
        color: var(--text-muted);
    }

    /* Midpoint between the editorial list and app cards: a choice you can see. */
    .card {
        min-width: 0;
        padding: 16px;
        border-radius: var(--radius-lg);
        background: var(--surface-card);
        border: 1px solid var(--surface-card-border);
        box-shadow: var(--surface-card-shadow);
    }

    .engine-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
    }

    .engine-card {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 3px;
        min-height: 150px;
        padding: 14px 16px;
        text-align: left;
        color: var(--text-primary);
        border-radius: var(--radius-lg);
        background: var(--surface-card);
        border: 1px solid var(--surface-card-border);
        box-shadow: var(--surface-card-shadow);
        transition:
            transform var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            background-color var(--dur-fast) var(--ease-out-quart),
            box-shadow var(--dur-fast) var(--ease-out-quart);
    }

    .engine-card:hover:not(:disabled) {
        transform: translate3d(0, -2px, 0);
        border-color: var(--border-strong);
    }

    .engine-card.active {
        border-color: var(--accent-color);
        background: color-mix(in srgb, var(--accent-color) 5%, var(--surface-card));
        box-shadow: 0 0 0 1px var(--accent-color);
    }

    .engine-card.locked {
        opacity: 0.55;
    }

    .engine-card:disabled {
        cursor: default;
    }

    .engine-top {
        display: flex;
        align-items: center;
        justify-content: space-between;
        width: 100%;
        margin-bottom: 4px;
    }

    .engine-index {
        font-family: var(--font-display);
        font-size: 22px;
        line-height: 1;
        color: var(--text-muted);
        font-variant-numeric: tabular-nums lining-nums;
        transition: color var(--dur-fast) var(--ease-out-quart);
    }

    .engine-card.active .engine-index {
        color: var(--accent-text);
    }

    .engine-badge {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: 11px;
        font-weight: 600;
        color: var(--accent-text);
    }

    .engine-badge.muted {
        font-weight: 500;
        color: var(--text-muted);
    }

    .engine-ring {
        width: 15px;
        height: 15px;
        border-radius: 50%;
        box-shadow: inset 0 0 0 1.5px var(--border-strong);
    }

    .engine-card:hover:not(:disabled) .engine-ring {
        box-shadow: inset 0 0 0 1.5px var(--text-muted);
    }

    .engine-name {
        font-size: 17px;
        font-weight: 600;
        letter-spacing: -0.015em;
        line-height: 1.15;
    }

    /* Each card draws what goes in and what comes out. */
    .engine-glyph {
        width: 100%;
        height: 34px;
        margin: 10px 0 8px;
        color: var(--text-muted);
    }

    .engine-glyph path,
    .engine-glyph circle {
        fill: none;
        stroke: currentColor;
        stroke-width: 1.3;
        stroke-linecap: round;
        stroke-linejoin: round;
    }

    .engine-glyph .gl-quiet path {
        opacity: 0.45;
    }

    .engine-glyph .gl-wave path {
        opacity: 0.8;
    }

    .engine-glyph .gl-step-2 {
        --step: 1;
    }

    .engine-glyph .gl-step-3 {
        --step: 2;
    }

    .engine-glyph .gl-step-4 {
        --step: 3;
    }

    /* Parts settle one after another, in reading order. */
    .engine-glyph g {
        opacity: 0;
        animation: glyph-part 460ms var(--ease-out-quart) forwards;
        animation-delay: calc(300ms + var(--i, 0) * 55ms + var(--step, 0) * 120ms);
    }

    /* A selection replays only its own drawing, starting at the click. */
    .engine-glyph.gl-replay g {
        animation-delay: calc(var(--step, 0) * 120ms);
    }

    @keyframes glyph-part {
        from {
            opacity: 0;
            transform: translate3d(0, 4px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .engine-glyph .gl-dot {
        fill: currentColor;
        stroke: none;
    }

    .engine-card.active .engine-glyph {
        color: var(--accent-text);
    }

    .engine-profile {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .engine-flow {
        margin-top: 4px;
        font-size: 12px;
        font-weight: 500;
        color: var(--accent-text);
    }

    .engine-specs {
        margin-top: auto;
        padding-top: 8px;
        font-family: var(--font-mono);
        font-size: 10.5px;
        color: var(--text-muted);
    }

    .engine-note {
        padding: 0 3px;
        font-size: 12px;
        color: var(--text-muted);
    }

    .engine {
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .engine-row {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 16px;
    }

    .engine-copy {
        min-width: 0;
    }

    .state-line {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: 13px;
        font-weight: 500;
    }

    .state-dot {
        width: 7px;
        height: 7px;
        border-radius: 50%;
        background: var(--text-muted);
    }

    .state-dot.ok {
        background: var(--color-success);
    }

    .state-dot.busy {
        background: var(--accent-color);
        animation: pulse 1.2s ease-in-out infinite;
    }

    .state-dot.error {
        background: var(--color-error);
    }

    .engine-hint {
        margin-top: 4px;
        max-width: 540px;
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
    }

    .models {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding-top: 10px;
        border-top: 1px solid var(--border-subtle);
    }

    .models-head {
        display: flex;
        flex-wrap: wrap;
        align-items: baseline;
        justify-content: space-between;
        gap: 6px;
    }

    .models-head strong {
        font-size: 12px;
        font-weight: 500;
        color: var(--text-primary);
    }

    .models-note,
    .model-hint {
        font-size: 11.5px;
        line-height: 1.45;
        color: var(--text-muted);
    }

    .model-list {
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .model-row {
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding: 8px 11px;
        border-radius: 9px;
        text-align: left;
        background: transparent;
        box-shadow: inset 0 0 0 1px var(--border-subtle);
        transition: box-shadow var(--dur-fast) var(--ease-out-quart);
    }

    .model-row:hover:not(:disabled) {
        box-shadow: inset 0 0 0 1px var(--border-strong);
    }

    .model-row.active {
        box-shadow: inset 0 0 0 1px var(--accent-color);
    }

    .model-row:disabled {
        opacity: 0.55;
        cursor: not-allowed;
    }

    .model-name {
        display: flex;
        align-items: center;
        gap: 7px;
        font-size: 12.5px;
        font-weight: 500;
        color: var(--text-primary);
    }

    .model-tag {
        padding: 1px 7px;
        border-radius: 999px;
        font-family: var(--font-mono);
        font-size: 9.5px;
        font-weight: 500;
        color: var(--text-muted);
        box-shadow: inset 0 0 0 1px var(--border-subtle);
    }

    .model-row.blocked .model-tag {
        color: var(--color-error);
        box-shadow: inset 0 0 0 1px var(--color-danger-border);
    }

    .model-meta {
        font-size: 11.5px;
        line-height: 1.4;
        color: var(--text-secondary);
    }

    .gpu {
        display: flex;
        gap: 9px;
        padding-top: 10px;
        border-top: 1px solid var(--border-subtle);
        color: var(--text-muted);
    }

    .gpu > div {
        display: flex;
        flex-wrap: wrap;
        align-items: baseline;
        gap: 5px;
        min-width: 0;
    }

    .gpu strong {
        font-size: 12px;
        font-weight: 500;
        color: var(--text-primary);
    }

    .gpu-meta {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .gpu p {
        width: 100%;
        font-size: 11.5px;
        line-height: 1.4;
        color: var(--text-secondary);
    }

    .action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 7px;
        flex: 0 0 auto;
        height: 34px;
        padding: 0 16px;
        border-radius: 999px;
        font-size: 12.5px;
        font-weight: 600;
        transition:
            background var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart),
            box-shadow var(--dur-fast) var(--ease-out-quart);
    }

    .action.primary {
        color: var(--color-on-accent);
        background: var(--accent-color);
    }

    .action.primary:hover:not(:disabled) {
        background: var(--accent-color-hover);
    }

    .action.secondary {
        color: var(--text-primary);
        background: transparent;
        box-shadow: inset 0 0 0 1px var(--border-strong);
    }

    .action.secondary:hover:not(:disabled) {
        box-shadow: inset 0 0 0 1px var(--text-muted);
    }

    .action.secondary.danger {
        color: var(--color-error);
        box-shadow: inset 0 0 0 1px var(--color-danger-border);
    }

    .action:disabled {
        background: var(--bg-hover);
        color: var(--text-muted);
        opacity: 0.72;
        cursor: not-allowed;
    }

    .action.wide {
        width: 100%;
    }

    .action.armed {
        box-shadow: 0 0 0 2px var(--accent-ring);
    }

    .progress-wrap {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .progress-track {
        height: 3px;
        border-radius: 0;
        overflow: hidden;
        background: var(--border-subtle);
    }

    .progress-fill {
        height: 100%;
        width: 100%;
        transform-origin: left center;
        background: var(--accent-color);
        transition: transform 240ms var(--ease-out-quart);
    }

    .progress-fill.indeterminate {
        width: 36%;
        animation: slide 1.2s ease-in-out infinite;
    }

    .progress-meta {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .error-line {
        font-size: 12px;
        line-height: 1.5;
        color: var(--color-error);
    }

    .engine-foot {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding-top: 9px;
        border-top: 1px solid var(--border-subtle);
        font-family: var(--font-mono);
        font-size: 10.5px;
        color: var(--text-muted);
    }

    .two-col {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
        gap: 16px;
        align-items: start;
    }

    .behavior {
        display: flex;
        flex-direction: column;
    }

    .switch-row {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 16px;
        width: 100%;
        padding: 0;
        text-align: left;
        color: var(--text-primary);
    }

    .switch-copy {
        display: flex;
        flex-direction: column;
        gap: 3px;
        min-width: 0;
    }

    .switch-copy strong {
        font-size: 12.5px;
        font-weight: 500;
    }

    .switch-copy small {
        font-size: 11.5px;
        line-height: 1.45;
        color: var(--text-muted);
    }

    .switch {
        position: relative;
        flex: 0 0 auto;
        width: 34px;
        height: 20px;
        margin-top: 1px;
        border-radius: 999px;
        background: var(--bg-active);
        transition: background var(--dur-fast) var(--ease-out-quart);
    }

    .switch.on {
        background: var(--accent-color);
    }

    .knob {
        position: absolute;
        top: 3px;
        left: 3px;
        width: 14px;
        height: 14px;
        border-radius: 50%;
        background: var(--text-primary);
        transition: transform var(--dur-fast) var(--ease-spring);
    }

    .switch.on .knob {
        transform: translateX(14px);
        background: var(--color-on-accent);
    }

    .library {
        display: flex;
        flex-direction: column;
        gap: 9px;
    }

    .library-copy {
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
    }

    .library-note {
        font-size: 12px;
        line-height: 1.45;
        color: var(--text-muted);
    }

    .armed-note {
        color: var(--accent-text);
    }

    .library-head {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: 12px;
    }

    .library-count {
        font-size: 17px;
        font-weight: 600;
    }

    .library-current {
        margin-top: 2px;
        max-width: 260px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .job-stats {
        display: flex;
        flex-wrap: wrap;
        gap: 10px;
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .job-stats .bad {
        color: var(--color-error);
    }

    .facts {
        display: flex;
        flex-direction: column;
        border-bottom: 1px solid var(--border-subtle);
    }

    .fact {
        display: grid;
        grid-template-columns: 118px minmax(0, 1fr);
        align-items: baseline;
        gap: 16px;
        padding: 11px 2px;
    }

    .fact + .fact {
        border-top: 1px solid var(--border-subtle);
    }

    .fact-label {
        font-size: 10px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .fact-value {
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
    }

    /* Technical notes wait behind a native disclosure: visible, not in the way. */
    .tech {
        animation: sync-rise 400ms var(--ease-out-quart) 460ms backwards;
    }

    .tech summary {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        padding: 10px 2px;
        font-size: 11px;
        font-weight: 600;
        letter-spacing: 0.1em;
        text-transform: uppercase;
        color: var(--text-muted);
        cursor: pointer;
        list-style: none;
        border-bottom: 1px solid var(--border-subtle);
    }

    .tech summary::-webkit-details-marker {
        display: none;
    }

    .tech summary::after {
        content: '+';
        font-family: var(--font-display);
        font-size: 15px;
        font-weight: 400;
        letter-spacing: 0;
    }

    .tech[open] summary::after {
        content: '−';
    }

    .tabular-num {
        font-variant-numeric: tabular-nums;
    }

    /* Atomic entrance: each line settles on its own, never as one moving block. */
    @keyframes sync-rise {
        from {
            opacity: 0;
            transform: translate3d(0, 14px, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .head-copy > * {
        animation: sync-rise 520ms var(--ease-out-quart) backwards;
    }

    .head-copy > :nth-child(1) { animation-delay: 30ms; }
    .head-copy > :nth-child(2) { animation-delay: 70ms; }
    .head-copy > :nth-child(3) { animation-delay: 110ms; }

    .engine-status {
        animation: sync-rise 520ms var(--ease-out-quart) 150ms both;
    }

    .notice {
        animation: sync-rise 480ms var(--ease-out-quart) 190ms both;
    }

    .group-head {
        animation: sync-rise 460ms var(--ease-out-quart) backwards;
    }

    .sync-inner > .group:nth-of-type(1) .group-head { animation-delay: 170ms; }
    .sync-inner > .group:nth-of-type(2) .group-head { animation-delay: 240ms; }
    .sync-inner > .two-col .group-head { animation-delay: 310ms; }
    .sync-inner > .group:nth-of-type(3) .group-head { animation-delay: 380ms; }

    .engine-card {
        animation: sync-rise 440ms var(--ease-out-quart) backwards;
        animation-delay: calc(210ms + var(--i, 0) * 55ms);
    }

    .engine-row {
        animation: sync-rise 440ms var(--ease-out-quart) 280ms both;
    }

    .progress-wrap {
        animation: sync-rise 280ms var(--ease-out-quart) backwards;
    }

    .gpu {
        animation: sync-rise 440ms var(--ease-out-quart) 330ms both;
    }

    .engine-foot {
        animation: sync-rise 440ms var(--ease-out-quart) 380ms both;
    }

    .engine-note {
        animation: sync-rise 420ms var(--ease-out-quart) 430ms both;
    }

    .behavior > * {
        animation: sync-rise 420ms var(--ease-out-quart) 340ms both;
    }

    .library > * {
        animation: sync-rise 420ms var(--ease-out-quart) backwards;
    }

    .library > :nth-child(1) { animation-delay: 340ms; }
    .library > :nth-child(2) { animation-delay: 370ms; }
    .library > :nth-child(3) { animation-delay: 400ms; }
    .library > :nth-child(n + 4) { animation-delay: 430ms; }

    .fact {
        animation: sync-rise 400ms var(--ease-out-quart) backwards;
    }

    .fact:nth-child(1) { animation-delay: 420ms; }
    .fact:nth-child(2) { animation-delay: 450ms; }
    .fact:nth-child(3) { animation-delay: 480ms; }
    .fact:nth-child(4) { animation-delay: 510ms; }

    @keyframes pulse {
        0%,
        100% {
            opacity: 0.45;
        }
        50% {
            opacity: 1;
        }
    }

    @keyframes slide {
        0% {
            transform: translateX(-110%);
        }
        100% {
            transform: translateX(320%);
        }
    }

    @media (max-width: 900px) {
        .two-col {
            grid-template-columns: minmax(0, 1fr);
        }

        .sync-head {
            flex-direction: column;
            align-items: flex-start;
            gap: 10px;
        }

        .engine-status {
            align-items: flex-start;
            text-align: left;
        }
    }

    @media (max-width: 640px) {
        .sync-view {
            padding: 18px 16px 40px;
        }

        .kicker {
            display: none;
        }

        h1 {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
        }

        .status-label,
        .engine-profile,
        .fact-label,
        .tech summary {
            font-size: 12px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
        }

        .group-head h2 {
            font-size: 12.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .engine-row,
        .library-head {
            flex-direction: column;
        }

        .engine-row .action,
        .library-head .action {
            width: 100%;
        }

        .engine-grid {
            grid-template-columns: minmax(0, 1fr);
        }

        .engine-card {
            min-height: 0;
        }

        .engine-foot {
            flex-direction: column;
            align-items: flex-start;
        }

        .fact {
            grid-template-columns: minmax(0, 1fr);
            gap: 4px;
        }
    }
</style>
