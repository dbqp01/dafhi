<script lang="ts">
    import { Select, Slider, Switch } from 'bits-ui';
    import { onDestroy, onMount } from 'svelte';
    import {
        ArrowLeft,
        Check,
        ChevronDown,
        ChevronRight,
        Copy,
        Download,
        ExternalLink,
        FolderPlus,
        Library,
        Palette,
        QrCode,
        RefreshCw,
        RotateCcw,
        Search,
        SlidersHorizontal,
        Sparkles,
        Trash2,
        Wifi,
        X,
    } from 'lucide-svelte';
    import {
        installedWallpaperTargetCmd,
        installWallpaperProjectCmd,
        isTauriRuntime,
        listOutputDevicesCmd,
        openExternalUrl,
        pickFolder,
        revealInFolderCmd,
    } from '../api';
    import { THEME_PRESETS } from '../color';
    import { runColorWaveTransition } from '../color-burst';
    import FolderPickerModal from '../components/FolderPickerModal.svelte';
    import { isAndroidUA } from '../mobile';
    import { sanitizeQrSvg } from '../qr';
    import { appStore } from '../stores/app.svelte';
    import type {
        BloomIntensity,
        BloomStyle,
        CoverStyle,
        DiscoveredSyncServer,
        NowPlayingBackdropMode,
        ReplayGainMode,
        SyncProfile,
        SyncProgress,
        SyncStage,
        SynesthesiaProfile,
        SynesthesiaTuning,
    } from '../types';

    interface Props {
        onClose?: () => void;
    }

    let { onClose }: Props = $props();

    type SettingsTabId = 'appearance' | 'audio' | 'library' | 'connections';

    const settingsTabs: { id: SettingsTabId; label: string }[] = [
        { id: 'appearance', label: 'Apariencia' },
        { id: 'audio', label: 'Audio' },
        { id: 'library', label: 'Biblioteca y Letras' },
        { id: 'connections', label: 'Conexiones y Sistema' },
    ];

    let activeTab = $state<SettingsTabId>('appearance');
    let synesthesiaAdvancedOpen = $state(false);
    let profileNameDraft = $state('');

    let crossfadeDraft = $state(appStore.crossfadeSeconds);
    // Follow settings that arrive after mount; dragging only writes the draft, not the store.
    $effect(() => {
        crossfadeDraft = appStore.crossfadeSeconds;
    });
    let ambientVolumeDraft = $state(Math.round((appStore.settings.ambientVolume ?? 0.05) * 100));
    $effect(() => {
        ambientVolumeDraft = Math.round((appStore.settings.ambientVolume ?? 0.05) * 100);
    });
    let newFolderPath = $state('');
    let pickerOpen = $state(false);
    let showManualPath = $state(false);
    let wallpaperPath = $state<string | null>(null);
    let installingWallpaper = $state(false);
    let syncPairingUrl = $state('');
    let syncToken = $state('');
    let scanningQr = $state(false);
    let copiedField = $state<'url' | 'token' | 'wan' | null>(null);
    let copyTimer: ReturnType<typeof setTimeout> | null = null;
    let wanPollTimer: ReturnType<typeof setInterval> | null = null;

    // Android back closes the folder picker modal (rendered at every width) first.
    const viewBack = (): boolean => {
        if (!pickerOpen) return false;
        pickerOpen = false;
        return true;
    };
    appStore.registerViewBack(viewBack);
    onDestroy(() => {
        appStore.clearViewBack(viewBack);
        if (copyTimer) {
            clearTimeout(copyTimer);
            copyTimer = null;
        }
        if (wanPollTimer) {
            clearInterval(wanPollTimer);
            wanPollTimer = null;
        }
    });
    onMount(() => {
        // Auto-start may finish after the shell's initial status read; refresh so
        // the QR card appears without toggling the server off and on.
        void appStore.refreshLanSyncStatus();
        // The router mapping lands seconds after the server starts (and may renew).
        wanPollTimer = setInterval(() => {
            if (document.hidden) return;
            if (appStore.syncServer.running) void appStore.refreshLanSyncStatus();
        }, 5000);
        void (async () => {
            const saved = await appStore.loadSyncPairing();
            if (saved) {
                syncPairingUrl = saved.url;
                syncToken = saved.token;
            }
        })();
        if (isTauriRuntime()) {
            void installedWallpaperTargetCmd()
                .then((path) => {
                    wallpaperPath = path;
                })
                .catch(() => {});
        }
    });

    // User-pickable accent values (data, not styling).
    const accentSwatches = [
        '#ededed',
        '#6260e3',
        '#f0266f',
        '#f5004a',
        '#f78f1e',
        '#10b981',
        '#3fdcdd',
        '#88c0d0',
    ];

    const themeItems: { value: 'dark' | 'light' | 'system'; label: string }[] = [
        { value: 'dark', label: 'Oscuro' },
        { value: 'light', label: 'Claro' },
        { value: 'system', label: 'Sistema' },
    ];

    const bloomItems: { value: BloomIntensity; label: string }[] = [
        { value: 'off', label: 'Apagado' },
        { value: 'subtle', label: 'Sutil' },
        { value: 'intense', label: 'Intenso' },
    ];

    const bloomStyleItems: { value: BloomStyle; label: string; hint: string }[] = [
        { value: 'bokeh', label: 'Sinestesia', hint: 'Orbes orgánicos por instrumento' },
        { value: 'aurora', label: 'Lava', hint: 'Lámpara de lava con la portada' },
    ];

    const DEFAULT_TUNING: SynesthesiaTuning = {
        kickBoost: 1.0,
        flowSpeed: 1.0,
        vibrance: 1.0,
        separation: 0.85,
    };

    const synesthesiaPresets: { id: string; label: string; tuning: SynesthesiaTuning }[] = [
        {
            id: 'balanced',
            label: 'Equilibrado',
            tuning: { kickBoost: 1.0, flowSpeed: 1.0, vibrance: 1.0, separation: 0.85 },
        },
        {
            id: 'club',
            label: 'Club / Bajos',
            tuning: { kickBoost: 1.65, flowSpeed: 1.35, vibrance: 1.25, separation: 0.65 },
        },
        {
            id: 'nocturnal',
            label: 'Nocturno',
            tuning: { kickBoost: 0.75, flowSpeed: 0.65, vibrance: 0.8, separation: 0.95 },
        },
        {
            id: 'vivid',
            label: 'Vívido / Neón',
            tuning: { kickBoost: 1.25, flowSpeed: 1.2, vibrance: 1.5, separation: 0.95 },
        },
    ];

    const backdropItems: { value: NowPlayingBackdropMode; label: string }[] = [
        { value: 'blurred', label: 'Portada difuminada' },
        { value: 'gradient', label: 'Color ambiente' },
        { value: 'solid', label: 'Sólido' },
    ];

    const coverStyleItems: { value: CoverStyle; label: string }[] = [
        { value: 'rounded', label: 'Redondeadas' },
        { value: 'square', label: 'Cuadradas' },
    ];

    const replayGainItems: { value: ReplayGainMode; label: string }[] = [
        { value: 'off', label: 'Desactivado' },
        { value: 'track', label: 'Por canción' },
        { value: 'album', label: 'Por álbum' },
    ];

    const artistRefreshItems: { value: 'daily' | 'weekly' | 'monthly'; label: string }[] = [
        { value: 'monthly', label: 'Cada mes' },
        { value: 'weekly', label: 'Cada semana' },
        { value: 'daily', label: 'Cada día' },
    ];

    const discordStatusItems: { value: string; label: string }[] = [
        { value: 'details', label: 'Pista' },
        { value: 'state', label: 'Artista' },
        { value: 'name', label: 'Ciacco' },
    ];

    let discordStatusLabel = $derived(
        discordStatusItems.find((item) => item.value === appStore.settings.discordStatusDisplay)
            ?.label ?? 'Pista',
    );

    const syncProfileItems: { value: SyncProfile; label: string }[] = [
        { value: 'original', label: 'Original (sin pérdida)' },
        { value: 'compact192', label: 'Compacto Opus 192 kbps' },
        { value: 'compact256', label: 'Compacto Opus 256 kbps' },
    ];

    const syncStages: { id: SyncStage; label: string }[] = [
        { id: 'connecting', label: 'Conectando' },
        { id: 'comparing', label: 'Comparando' },
        { id: 'copying', label: 'Copiando' },
        { id: 'applying', label: 'Aplicando' },
    ];

    let outputDevices = $state<string[]>([]);
    $effect(() => {
        if (!isTauriRuntime() || isAndroidUA) return;
        void listOutputDevicesCmd()
            .then((devices) => (outputDevices = devices))
            .catch(() => {});
    });

    // Keep the saved pick in the list even while it is unplugged, so the selection
    // stays visible and the engine can re-open it when it shows up again.
    let outputDeviceItems = $derived(
        Array.from(
            new Set([
                ...(appStore.settings.outputDevice ? [appStore.settings.outputDevice] : []),
                ...outputDevices,
            ]),
        ).map((name) => ({ value: name, label: name })),
    );
    let outputDeviceLabel = $derived(
        appStore.settings.outputDevice
            ? appStore.settings.outputDevice
            : 'Predeterminado del sistema',
    );

    let syncProfileLabel = $derived(
        syncProfileItems.find((i) => i.value === appStore.syncServer.profile)?.label ??
            'Original (sin pérdida)',
    );

    let backdropLabel = $derived(
        backdropItems.find((i) => i.value === appStore.nowPlayingBackdrop)?.label ?? 'Portada difuminada',
    );
    let coverStyleLabel = $derived(
        coverStyleItems.find((i) => i.value === appStore.coverStyle)?.label ?? 'Redondeadas',
    );
    let replayGainLabel = $derived(
        replayGainItems.find((i) => i.value === (appStore.settings.replayGainMode ?? 'off'))
            ?.label ?? 'Desactivado',
    );
    let artistRefreshLabel = $derived(
        artistRefreshItems.find((i) => i.value === (appStore.settings.artistInfoRefresh ?? 'monthly'))
            ?.label ?? 'Cada mes',
    );
    let presetName = $derived(THEME_PRESETS.find((p) => p.id === appStore.themePresetId)?.name ?? '');

    let isLite = $derived(Boolean(appStore.settings.liteMode));
    let activeThemeIndex = $derived(
        Math.max(0, themeItems.findIndex((i) => i.value === appStore.settings.theme)),
    );
    let activeBloomIndex = $derived(
        Math.max(
            0,
            bloomItems.findIndex((i) => i.value === (appStore.settings.bloomIntensity ?? 'intense')),
        ),
    );
    let bloomOff = $derived((appStore.settings.bloomIntensity ?? 'intense') === 'off');
    let synesthesiaDisabled = $derived(bloomOff || isLite);
    let activeBloomStyle = $derived<BloomStyle>(appStore.settings.bloomStyle ?? 'bokeh');
    let activeBloomStyleIndex = $derived(
        Math.max(0, bloomStyleItems.findIndex((i) => i.value === activeBloomStyle)),
    );
    let activePresetIndex = $derived(
        Math.max(0, THEME_PRESETS.findIndex((p) => p.id === appStore.themePresetId)),
    );
    let activeSwatchIndex = $derived(
        Math.max(
            0,
            accentSwatches.findIndex(
                (hex) => appStore.settings.fallbackAccentColor.toLowerCase() === hex,
            ),
        ),
    );
    let synTuning = $derived<SynesthesiaTuning>(appStore.synesthesiaTuning ?? DEFAULT_TUNING);
    let savedProfiles = $derived<SynesthesiaProfile[]>(appStore.synesthesiaProfiles ?? []);

    function tuningMatches(a: SynesthesiaTuning, b: SynesthesiaTuning): boolean {
        return (
            Math.abs(a.kickBoost - b.kickBoost) < 0.015 &&
            Math.abs(a.flowSpeed - b.flowSpeed) < 0.015 &&
            Math.abs(a.vibrance - b.vibrance) < 0.015 &&
            Math.abs(a.separation - b.separation) < 0.015
        );
    }

    function selectTheme(mode: 'dark' | 'light' | 'system', e: MouseEvent | KeyboardEvent | null) {
        runColorWaveTransition(e, () => {
            void appStore.updateSettings({ theme: mode });
        });
    }

    function selectPreset(
        preset: (typeof THEME_PRESETS)[number],
        e: MouseEvent | KeyboardEvent | null,
    ) {
        runColorWaveTransition(e, () => {
            appStore.setThemePreset(preset.id);
        });
    }

    function selectFallbackAccent(hex: string, e: MouseEvent | KeyboardEvent | null) {
        runColorWaveTransition(e, () => {
            void appStore.updateSettings({ fallbackAccentColor: hex });
        });
    }

    function handleSaveProfile(e: Event) {
        e.preventDefault();
        const trimmed = profileNameDraft.trim();
        if (!trimmed) return;
        appStore.saveSynesthesiaProfile(trimmed);
        profileNameDraft = '';
    }

    function handleRadioKeydown(
        e: KeyboardEvent,
        count: number,
        currentIndex: number,
        selectAt: (index: number) => void,
    ) {
        let nextIndex = -1;
        if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
            nextIndex = (currentIndex + 1) % count;
        } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
            nextIndex = (currentIndex - 1 + count) % count;
        } else if (e.key === 'Home') {
            nextIndex = 0;
        } else if (e.key === 'End') {
            nextIndex = count - 1;
        }
        if (nextIndex < 0) return;
        e.preventDefault();
        selectAt(nextIndex);
        const group = (e.currentTarget as HTMLElement).closest('[role="radiogroup"]');
        const radios = group?.querySelectorAll<HTMLElement>('[role="radio"]');
        radios?.[nextIndex]?.focus();
    }

    async function handleAddFolder(e: Event) {
        e.preventDefault();
        if (!newFolderPath.trim()) return;
        const p = newFolderPath.trim();
        newFolderPath = '';
        showManualPath = false;
        await appStore.addMusicFolder(p);
    }

    async function handleBrowseFolder() {
        const picked = await pickFolder();
        if (picked.useModal) {
            pickerOpen = true;
            return;
        }
        if (picked.path) await appStore.addMusicFolder(picked.path);
    }

    async function handleInstallWallpaper() {
        if (installingWallpaper) return;
        const picked = await pickFolder();
        if (picked.useModal) {
            appStore.showToast('El wallpaper se instala desde la app de escritorio');
            return;
        }
        if (!picked.path) return;
        installingWallpaper = true;
        try {
            wallpaperPath = await installWallpaperProjectCmd(picked.path);
            appStore.showToast('Wallpaper instalado. Importá index.html en Wallpaper Engine');
        } catch (error) {
            appStore.showToast(
                error instanceof Error ? error.message : 'No se pudo instalar el wallpaper',
                undefined,
                4000,
            );
        } finally {
            installingWallpaper = false;
        }
    }

    async function revealWallpaperFolder() {
        if (!wallpaperPath) return;
        try {
            await revealInFolderCmd(wallpaperPath);
        } catch {
            appStore.showToast('No se pudo abrir la carpeta');
        }
    }

    function formatBytes(bytes: number): string {
        if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
        const mb = bytes / (1024 * 1024);
        return mb >= 10 ? `${mb.toFixed(1)} MB` : `${mb.toFixed(2)} MB`;
    }

    function formatSpeed(bytesPerSec: number): string {
        if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0.0 MB/s';
        const mb = bytesPerSec / (1024 * 1024);
        if (mb >= 0.1) return `${mb.toFixed(1)} MB/s`;
        return `${Math.round(bytesPerSec / 1024)} KB/s`;
    }

    function syncStageRank(stage: SyncStage): number {
        switch (stage) {
            case 'connecting':
                return 0;
            case 'comparing':
                return 1;
            case 'copying':
                return 2;
            case 'applying':
                return 3;
            case 'done':
                return 4;
            default:
                return -1;
        }
    }

    function syncStageStatusText(progress: SyncProgress): string {
        switch (progress.stage) {
            case 'connecting':
                return 'Conectando con la PC…';
            case 'comparing':
                return 'Comparando biblioteca y listas…';
            case 'copying':
                return `Copiando ${progress.completedFiles}/${progress.totalFiles} archivos · ${formatSpeed(progress.bytesPerSec)}`;
            case 'applying':
                return 'Aplicando playlists y estadísticas…';
            case 'done':
                return 'Sincronización completada';
            case 'cancelled':
                return 'Sincronización cancelada';
            case 'error':
                return 'Error en la sincronización';
            default:
                return '';
        }
    }

    async function copySyncValue(field: 'url' | 'token' | 'wan', value: string | null) {
        if (!value) return;
        try {
            await navigator.clipboard?.writeText(value);
            copiedField = field;
            if (copyTimer) clearTimeout(copyTimer);
            copyTimer = setTimeout(() => {
                copiedField = null;
                copyTimer = null;
            }, 1800);
            appStore.showToast(
                field === 'url'
                    ? 'URL copiada'
                    : field === 'wan'
                      ? 'URL pública copiada'
                      : 'Token copiado',
            );
        } catch {
            appStore.showToast('No se pudo copiar al portapapeles');
        }
    }

    async function handleScanQr() {
        if (!isTauriRuntime() || scanningQr) return;
        scanningQr = true;
        try {
            const { scan, requestPermissions } = await import(
                '@tauri-apps/plugin-barcode-scanner'
            );
            // scan() refuses to open the camera unless the permission was granted first.
            const permission = await requestPermissions();
            if (permission !== 'granted') {
                appStore.showToast('Permite la cámara para escanear el QR del PC');
                return;
            }
            // No format filter: the Android plugin passes an invalid 0 format when
            // asked for QR only (plugins-workspace#3337) and crashes the app.
            const scanned = await scan({});
            const content = scanned?.content?.trim();
            if (!content) return;
            syncPairingUrl = content;
            // The QR carries the token; a stale saved token must not win over it.
            if (content.includes('token=')) syncToken = '';
            await appStore.startLanSyncClient(content, syncToken || null);
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err);
            // Closing the camera rejects the scan: that is not an error.
            if (!/cancel/i.test(msg)) {
                appStore.showToast('No se pudo abrir la cámara para leer el QR');
            }
        } finally {
            scanningQr = false;
        }
    }

    // Hide this PC's own advertisement when it is the running server.
    let discoveredOthers = $derived(
        appStore.discoveredSyncServers.filter(
            (s) => !(appStore.syncServer.running && s.url.endsWith(`:${appStore.syncServer.port}`)),
        ),
    );

    async function pairWithDiscovered(server: DiscoveredSyncServer) {
        syncPairingUrl = server.url;
        syncToken = server.token;
        await appStore.startLanSyncClient(server.url, server.token);
    }

    async function handleStartSyncClient(e: Event) {
        e.preventDefault();
        if (!syncPairingUrl.trim()) return;
        await appStore.startLanSyncClient(syncPairingUrl, syncToken || null);
    }

    async function handleForgetSyncPairing() {
        await appStore.forgetSyncPairing();
        syncPairingUrl = '';
        syncToken = '';
        appStore.showToast('Emparejamiento olvidado');
    }
</script>

{#snippet toggle(checked: boolean, label: string, onChange: (v: boolean) => void, disabled = false)}
    <Switch.Root class="st-switch" {checked} {disabled} aria-label={label} onCheckedChange={onChange}>
        <Switch.Thumb class="st-switch-thumb" />
    </Switch.Root>
{/snippet}

{#snippet picker(
    value: string,
    items: { value: string; label: string }[],
    current: string,
    label: string,
    onChange: (v: string) => void,
)}
    <Select.Root type="single" {value} {items} onValueChange={onChange}>
        <Select.Trigger class="st-select" aria-label={label}>
            <span>{current}</span>
            <ChevronDown size={14} />
        </Select.Trigger>
        <Select.Portal>
            <Select.Content class="ciacco-menu-content" sideOffset={4} align="end">
                {#each items as item (item.value)}
                    <Select.Item value={item.value} label={item.label} class="ciacco-menu-item">
                        {#snippet children({ selected })}
                            <span>{item.label}</span>
                            {#if selected}
                                <Check size={13} />
                            {/if}
                        {/snippet}
                    </Select.Item>
                {/each}
            </Select.Content>
        </Select.Portal>
    </Select.Root>
{/snippet}

<section class="settings-view">
    <div class="settings-shell">
        <aside class="settings-rail">
            <header class="settings-head">
                {#if onClose}
                    <button class="back-btn" onclick={onClose} aria-label="Volver a la biblioteca">
                        <ArrowLeft size={16} />
                    </button>
                {/if}
                <h1>Ajustes</h1>
            </header>

            <div class="settings-nav" role="tablist" aria-label="Secciones de ajustes">
                {#each settingsTabs as tab (tab.id)}
                    {@const isActive = activeTab === tab.id}
                    <button
                        type="button"
                        role="tab"
                        id={`st-tab-${tab.id}`}
                        aria-selected={isActive}
                        aria-controls={`st-panel-${tab.id}`}
                        class="nav-pill"
                        class:active={isActive}
                        onclick={() => {
                            activeTab = tab.id;
                            if (tab.id === 'connections') void appStore.refreshLanSyncStatus();
                        }}
                    >
                        <span class="nav-icon" aria-hidden="true">
                            {#if tab.id === 'appearance'}
                                <Palette size={16} />
                            {:else if tab.id === 'audio'}
                                <SlidersHorizontal size={16} />
                            {:else if tab.id === 'library'}
                                <Library size={16} />
                            {:else}
                                <Wifi size={16} />
                            {/if}
                        </span>
                        <span class="nav-label">{tab.label}</span>
                    </button>
                {/each}
            </div>
        </aside>

        <div class="settings-pane">
            {#key activeTab}
                <div
                    class="tab-panel"
                    role="tabpanel"
                    id={`st-panel-${activeTab}`}
                    aria-labelledby={`st-tab-${activeTab}`}
                >
                    {#if activeTab === 'appearance'}
                        <section class="group" aria-labelledby="g-apariencia">
                            <h2 id="g-apariencia" class="group-title">Tema y color</h2>
                            <div class="group-surface">
                                <div class="row">
                                    <span class="row-label">Tema</span>
                                    <div class="segmented" role="radiogroup" aria-label="Tema">
                                        {#each themeItems as item, i (item.value)}
                                            {@const on = appStore.settings.theme === item.value}
                                            <button
                                                role="radio"
                                                aria-checked={on}
                                                tabindex={i === activeThemeIndex ? 0 : -1}
                                                class:on
                                                onclick={(e) => selectTheme(item.value, e)}
                                                onkeydown={(e) =>
                                                    handleRadioKeydown(e, themeItems.length, i, (idx) => {
                                                        selectTheme(themeItems[idx].value, e);
                                                    })}
                                            >
                                                {item.label}
                                            </button>
                                        {/each}
                                    </div>
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Paleta</span>
                                        <span class="row-hint">{presetName}</span>
                                    </div>
                                    <div class="dots" role="radiogroup" aria-label="Paleta">
                                        {#each THEME_PRESETS as preset, i (preset.id)}
                                            {@const on = appStore.themePresetId === preset.id}
                                            <button
                                                class="dot"
                                                class:on
                                                role="radio"
                                                aria-checked={on}
                                                tabindex={i === activePresetIndex ? 0 : -1}
                                                aria-label={preset.name}
                                                title={preset.name}
                                                onclick={(e) => selectPreset(preset, e)}
                                                onkeydown={(e) =>
                                                    handleRadioKeydown(e, THEME_PRESETS.length, i, (idx) => {
                                                        selectPreset(THEME_PRESETS[idx], e);
                                                    })}
                                            >
                                                <span style="background:{preset.primaryColor}"></span>
                                            </button>
                                        {/each}
                                    </div>
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Color del álbum</span>
                                        <span class="row-hint">El acento sigue la portada que suena</span>
                                    </div>
                                    {@render toggle(appStore.settings.followAlbumCoverColor, 'Color del álbum', (v) =>
                                        void appStore.updateSettings({ followAlbumCoverColor: v }),
                                    )}
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Color de respaldo</span>
                                        <span class="row-hint">
                                            Se usa al seguir la carátula si esta no da un color
                                        </span>
                                    </div>
                                    <div class="dots" role="radiogroup" aria-label="Color de respaldo">
                                        {#each accentSwatches as hex, i (hex)}
                                            {@const on = appStore.settings.fallbackAccentColor.toLowerCase() === hex}
                                            <button
                                                class="dot"
                                                class:on
                                                role="radio"
                                                aria-checked={on}
                                                tabindex={i === activeSwatchIndex ? 0 : -1}
                                                aria-label={`Color ${hex}`}
                                                onclick={(e) => selectFallbackAccent(hex, e)}
                                                onkeydown={(e) =>
                                                    handleRadioKeydown(e, accentSwatches.length, i, (idx) => {
                                                        selectFallbackAccent(accentSwatches[idx], e);
                                                    })}
                                            >
                                                <span style="background:{hex}"></span>
                                            </button>
                                        {/each}
                                    </div>
                                </div>

                                <div class="row">
                                    <span class="row-label">Fondo de reproducción</span>
                                    {@render picker(
                                        appStore.nowPlayingBackdrop,
                                        backdropItems,
                                        backdropLabel,
                                        'Fondo de reproducción',
                                        (v) => appStore.setNowPlayingBackdrop(v as NowPlayingBackdropMode),
                                    )}
                                </div>

                                <div class="row">
                                    <span class="row-label">Estilo de portadas</span>
                                    {@render picker(
                                        appStore.coverStyle,
                                        coverStyleItems,
                                        coverStyleLabel,
                                        'Estilo de portadas',
                                        (v) => appStore.setCoverStyle(v as CoverStyle),
                                    )}
                                </div>
                            </div>
                        </section>

                        {#if !isAndroidUA}
                            <section class="group" aria-labelledby="g-pantalla">
                                <h2 id="g-pantalla" class="group-title">Pantalla</h2>
                                <div class="group-surface">
                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Reproductor flotante</span>
                                            <span class="row-hint">
                                                Ventana siempre visible con portada y controles, aunque Ciacco esté minimizado
                                            </span>
                                        </div>
                                        {@render toggle(
                                            appStore.settings.floatingPlayerEnabled,
                                            'Reproductor flotante',
                                            (v) => void appStore.toggleFloatingPlayer(v),
                                        )}
                                    </div>
                                    <div class="row row-stack">
                                        <div class="row-text">
                                            <span class="row-label">Wallpaper para Wallpaper Engine</span>
                                            <span class="row-hint">
                                                Escena web con portada, letra sincronizada, ficha de la pista y espectro reactivo. Ciacco la actualiza en vivo mientras reproduce.
                                            </span>
                                        </div>
                                        <div class="wallpaper-actions">
                                            <button
                                                type="button"
                                                class="text-btn"
                                                onclick={() => void handleInstallWallpaper()}
                                                disabled={installingWallpaper}
                                            >
                                                {installingWallpaper ? 'Instalando…' : 'Instalar…'}
                                            </button>
                                            {#if wallpaperPath}
                                                <button
                                                    type="button"
                                                    class="text-btn"
                                                    onclick={() => void revealWallpaperFolder()}
                                                >
                                                    Abrir carpeta
                                                </button>
                                            {/if}
                                        </div>
                                        {#if wallpaperPath}
                                            <p class="wallpaper-path">
                                                Instalado en <code>{wallpaperPath}</code>. En Wallpaper Engine: Editor → Crear wallpaper → Web → elegí <code>index.html</code>. Si movés la carpeta, reinstalá para reapuntar los datos en vivo.
                                            </p>
                                        {/if}
                                    </div>
                                </div>
                            </section>
                        {/if}

                        <section class="group" aria-labelledby="g-sinestesia">
                            <h2 id="g-sinestesia" class="group-title">Sinestesia y rendimiento</h2>
                            <div class="group-surface">
                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Modo Lite</span>
                                        <span class="row-hint">
                                            Ultra optimiza CPU y RAM sin perder colores ni diseño (desactiva WebGL y blurs en vivo)
                                        </span>
                                    </div>
                                    {@render toggle(isLite, 'Modo Lite', (v) =>
                                        void appStore.updateSettings({ liteMode: v }),
                                    )}
                                </div>

                                <div class="row" class:row-disabled={isLite}>
                                    <div class="row-text">
                                        <span class="row-label">Brillo ambiental</span>
                                        <span class="row-hint">Resplandor reactivo de la portada</span>
                                    </div>
                                    <div class="segmented" role="radiogroup" aria-label="Brillo ambiental">
                                        {#each bloomItems as item, i (item.value)}
                                            {@const on = (appStore.settings.bloomIntensity ?? 'intense') === item.value}
                                            <button
                                                role="radio"
                                                aria-checked={on}
                                                tabindex={i === activeBloomIndex ? 0 : -1}
                                                class:on
                                                onclick={() => void appStore.updateSettings({ bloomIntensity: item.value })}
                                                onkeydown={(e) =>
                                                    handleRadioKeydown(e, bloomItems.length, i, (idx) => {
                                                        void appStore.updateSettings({ bloomIntensity: bloomItems[idx].value });
                                                    })}
                                            >
                                                {item.label}
                                            </button>
                                        {/each}
                                    </div>
                                </div>

                                <div class="row row-stack" class:row-disabled={synesthesiaDisabled}>
                                    <div class="row-text">
                                        <span class="row-label">Estilo de sinestesia</span>
                                        <span class="row-hint">
                                            Elige cómo reacciona el fondo a la música
                                        </span>
                                    </div>

                                    <div
                                        class="style-cards"
                                        role="radiogroup"
                                        aria-label="Estilo de sinestesia"
                                        aria-disabled={synesthesiaDisabled}
                                    >
                                        {#each bloomStyleItems as item, i (item.value)}
                                            {@const on = activeBloomStyle === item.value}
                                            <button
                                                type="button"
                                                class="style-card"
                                                class:on
                                                role="radio"
                                                aria-checked={on}
                                                tabindex={synesthesiaDisabled ? -1 : i === activeBloomStyleIndex ? 0 : -1}
                                                disabled={synesthesiaDisabled}
                                                onclick={() => void appStore.updateSettings({ bloomStyle: item.value })}
                                                onkeydown={(e) => {
                                                    if (synesthesiaDisabled) return;
                                                    handleRadioKeydown(e, bloomStyleItems.length, i, (idx) => {
                                                        void appStore.updateSettings({
                                                            bloomStyle: bloomStyleItems[idx].value,
                                                        });
                                                    });
                                                }}
                                            >
                                                <div
                                                    class="style-preview"
                                                    class:preview-bokeh={item.value === 'bokeh'}
                                                    class:preview-lava={item.value === 'aurora'}
                                                    class:paused={synesthesiaDisabled}
                                                    aria-hidden="true"
                                                >
                                                    {#if item.value === 'bokeh'}
                                                        <span class="orb orb-1"></span>
                                                        <span class="orb orb-2"></span>
                                                        <span class="orb orb-3"></span>
                                                        <span class="orb orb-4"></span>
                                                    {:else}
                                                        <span class="lava-blob lava-1"></span>
                                                        <span class="lava-blob lava-2"></span>
                                                        <span class="lava-blob lava-3"></span>
                                                    {/if}
                                                    {#if on}
                                                        <span class="style-check">
                                                            <Check size={12} />
                                                        </span>
                                                    {/if}
                                                </div>
                                                <div class="style-meta">
                                                    <span class="style-name">{item.label}</span>
                                                    <span class="style-desc">{item.hint}</span>
                                                </div>
                                            </button>
                                        {/each}
                                    </div>
                                </div>

                                <div class="syn-advanced-wrap" class:row-disabled={synesthesiaDisabled}>
                                    <button
                                        type="button"
                                        class="row row-link syn-adv-trigger"
                                        aria-expanded={synesthesiaAdvancedOpen}
                                        disabled={synesthesiaDisabled}
                                        onclick={() => (synesthesiaAdvancedOpen = !synesthesiaAdvancedOpen)}
                                    >
                                        <div class="row-text">
                                            <span class="row-label syn-adv-title">
                                                <Sparkles size={15} />
                                                <span>Modo avanzado de sinestesia</span>
                                            </span>
                                            <span class="row-hint">
                                                Presets rápidos, física del ritmo y perfiles personalizados
                                            </span>
                                        </div>
                                        <span class="row-value">
                                            <ChevronDown
                                                size={16}
                                                class={synesthesiaAdvancedOpen ? 'adv-chev open' : 'adv-chev'}
                                            />
                                        </span>
                                    </button>

                                    {#if synesthesiaAdvancedOpen && !synesthesiaDisabled}
                                        <div class="syn-adv-body">
                                            <div class="syn-section">
                                                <div class="syn-section-head">
                                                    <span class="syn-label">Presets rápidos</span>
                                                    <button
                                                        type="button"
                                                        class="syn-reset-btn"
                                                        onclick={() => appStore.resetSynesthesiaTuning()}
                                                    >
                                                        <RotateCcw size={12} />
                                                        <span>Restablecer</span>
                                                    </button>
                                                </div>
                                                <div class="syn-presets">
                                                    {#each synesthesiaPresets as preset (preset.id)}
                                                        {@const active = tuningMatches(synTuning, preset.tuning)}
                                                        <button
                                                            type="button"
                                                            class="syn-pill"
                                                            class:active
                                                            onclick={() => appStore.setSynesthesiaTuning(preset.tuning)}
                                                        >
                                                            {preset.label}
                                                        </button>
                                                    {/each}
                                                </div>
                                            </div>

                                            <div class="syn-sliders">
                                                <label class="syn-slider-row">
                                                    <div class="row-line">
                                                        <span class="syn-slider-label">Impacto del bombo</span>
                                                        <span class="syn-slider-val tabular-num">
                                                            {synTuning.kickBoost.toFixed(2)}×
                                                        </span>
                                                    </div>
                                                    <input
                                                        type="range"
                                                        class="syn-range"
                                                        min={0.5}
                                                        max={2.0}
                                                        step={0.05}
                                                        value={synTuning.kickBoost}
                                                        oninput={(e) =>
                                                            appStore.setSynesthesiaTuning({
                                                                kickBoost: Number(e.currentTarget.value),
                                                            })}
                                                    />
                                                </label>

                                                <label class="syn-slider-row">
                                                    <div class="row-line">
                                                        <span class="syn-slider-label">Velocidad de movimiento</span>
                                                        <span class="syn-slider-val tabular-num">
                                                            {synTuning.flowSpeed.toFixed(2)}×
                                                        </span>
                                                    </div>
                                                    <input
                                                        type="range"
                                                        class="syn-range"
                                                        min={0.5}
                                                        max={2.0}
                                                        step={0.05}
                                                        value={synTuning.flowSpeed}
                                                        oninput={(e) =>
                                                            appStore.setSynesthesiaTuning({
                                                                flowSpeed: Number(e.currentTarget.value),
                                                            })}
                                                    />
                                                </label>

                                                <label class="syn-slider-row">
                                                    <div class="row-line">
                                                        <span class="syn-slider-label">Viveza de color</span>
                                                        <span class="syn-slider-val tabular-num">
                                                            {synTuning.vibrance.toFixed(2)}×
                                                        </span>
                                                    </div>
                                                    <input
                                                        type="range"
                                                        class="syn-range"
                                                        min={0.6}
                                                        max={1.6}
                                                        step={0.05}
                                                        value={synTuning.vibrance}
                                                        oninput={(e) =>
                                                            appStore.setSynesthesiaTuning({
                                                                vibrance: Number(e.currentTarget.value),
                                                            })}
                                                    />
                                                </label>

                                                <label class="syn-slider-row">
                                                    <div class="row-line">
                                                        <span class="syn-slider-label">Separación de instrumentos</span>
                                                        <span class="syn-slider-val tabular-num">
                                                            {Math.round(synTuning.separation * 100)}%
                                                        </span>
                                                    </div>
                                                    <input
                                                        type="range"
                                                        class="syn-range"
                                                        min={0}
                                                        max={1}
                                                        step={0.05}
                                                        value={synTuning.separation}
                                                        oninput={(e) =>
                                                            appStore.setSynesthesiaTuning({
                                                                separation: Number(e.currentTarget.value),
                                                            })}
                                                    />
                                                </label>
                                            </div>

                                            <div class="syn-section">
                                                <span class="syn-label">Perfiles personalizados</span>
                                                <form class="syn-profile-form" onsubmit={handleSaveProfile}>
                                                    <input
                                                        type="text"
                                                        class="text-input"
                                                        placeholder="Nombre del perfil…"
                                                        aria-label="Nombre del perfil de sinestesia"
                                                        maxlength={32}
                                                        bind:value={profileNameDraft}
                                                    />
                                                    <button
                                                        type="submit"
                                                        class="syn-save-btn"
                                                        disabled={!profileNameDraft.trim()}
                                                    >
                                                        Guardar perfil
                                                    </button>
                                                </form>

                                                {#if savedProfiles.length > 0}
                                                    <div class="syn-chips" role="list" aria-label="Perfiles guardados">
                                                        {#each savedProfiles as profile (profile.id)}
                                                            {@const isCurrent =
                                                                activeBloomStyle === profile.style &&
                                                                tuningMatches(synTuning, profile.tuning)}
                                                            <div class="syn-chip" class:active={isCurrent} role="listitem">
                                                                <button
                                                                    type="button"
                                                                    class="syn-chip-apply"
                                                                    title={`${profile.name} · ${profile.style === 'aurora' ? 'Lava' : 'Sinestesia'}`}
                                                                    onclick={() => appStore.applySynesthesiaProfile(profile)}
                                                                >
                                                                    <span class="syn-chip-name">{profile.name}</span>
                                                                    <span class="syn-chip-style">
                                                                        {profile.style === 'aurora' ? 'Lava' : 'Sinestesia'}
                                                                    </span>
                                                                </button>
                                                                <button
                                                                    type="button"
                                                                    class="syn-chip-del"
                                                                    aria-label={`Eliminar perfil ${profile.name}`}
                                                                    onclick={() => appStore.deleteSynesthesiaProfile(profile.id)}
                                                                >
                                                                    <X size={12} />
                                                                </button>
                                                            </div>
                                                        {/each}
                                                    </div>
                                                {/if}
                                            </div>
                                        </div>
                                    {/if}
                                </div>
                            </div>
                        </section>
                    {:else if activeTab === 'audio'}
                        <section class="group" aria-labelledby="g-sonido">
                            <h2 id="g-sonido" class="group-title">Audio y reproducción</h2>
                            <div class="group-surface">
                                {#if isTauriRuntime() && !isAndroidUA}
                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Salida de audio</span>
                                            <span class="row-hint">Auriculares, altavoces o Bluetooth</span>
                                        </div>
                                        {@render picker(
                                            appStore.settings.outputDevice ?? '',
                                            [{ value: '', label: 'Predeterminado del sistema' }, ...outputDeviceItems],
                                            outputDeviceLabel,
                                            'Salida de audio',
                                            (v) => void appStore.updateSettings({ outputDevice: v || null }),
                                        )}
                                    </div>
                                {/if}

                                <button class="row row-link" onclick={() => (appStore.eqModalOpen = true)}>
                                    <span class="row-label">Ecualizador</span>
                                    <span class="row-value">
                                        {appStore.equalizer.enabled ? 'Activado' : 'Desactivado'}
                                        <ChevronRight size={16} />
                                    </span>
                                </button>

                                <div class="row row-stack">
                                    <div class="row-line">
                                        <span class="row-label">Fundido entre canciones</span>
                                        <span class="row-value tabular-num">
                                            {crossfadeDraft === 0 ? 'Desactivado' : `${crossfadeDraft} s`}
                                        </span>
                                    </div>
                                    <Slider.Root
                                        type="single"
                                        class="st-slider"
                                        min={0}
                                        max={10}
                                        step={1}
                                        value={crossfadeDraft}
                                        onValueChange={(v) => (crossfadeDraft = v)}
                                        onValueCommit={(v) => void appStore.setCrossfade(v)}
                                    >
                                        {#snippet children()}
                                            <span class="st-track"><Slider.Range class="st-range" /></span>
                                            <Slider.Thumb index={0} class="st-thumb" aria-label="Duración del fundido" />
                                        {/snippet}
                                    </Slider.Root>
                                </div>

                                <div class="row row-stack">
                                    <div class="row-line">
                                        <span class="row-label">Volumen ambiente</span>
                                        <span class="row-value tabular-num">{ambientVolumeDraft}%</span>
                                    </div>
                                    <Slider.Root
                                        type="single"
                                        class="st-slider"
                                        min={1}
                                        max={30}
                                        step={1}
                                        value={ambientVolumeDraft}
                                        onValueChange={(v) => (ambientVolumeDraft = v)}
                                        onValueCommit={(v) => appStore.setAmbientVolume(v / 100)}
                                    >
                                        {#snippet children()}
                                            <span class="st-track"><Slider.Range class="st-range" /></span>
                                            <Slider.Thumb index={0} class="st-thumb" aria-label="Volumen del modo ambiente" />
                                        {/snippet}
                                    </Slider.Root>
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Reproducción sin pausas</span>
                                        <span class="row-hint">Precarga la siguiente canción de la cola</span>
                                    </div>
                                    {@render toggle(appStore.settings.gaplessPlayback, 'Reproducción sin pausas', (v) =>
                                        void appStore.updateSettings({ gaplessPlayback: v }),
                                    )}
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Normalizar volumen</span>
                                        <span class="row-hint">ReplayGain</span>
                                    </div>
                                    {@render picker(
                                        appStore.settings.replayGainMode ?? 'off',
                                        replayGainItems,
                                        replayGainLabel,
                                        'Normalizar volumen',
                                        (v) => void appStore.updateSettings({ replayGainMode: v as ReplayGainMode }),
                                    )}
                                </div>
                            </div>
                        </section>
                    {:else if activeTab === 'library'}
                        <section class="group" aria-labelledby="g-biblioteca">
                            <h2 id="g-biblioteca" class="group-title">Carpetas de música</h2>
                            <div class="group-surface">
                                {#each appStore.folders as folder (folder.id)}
                                    <div class="row">
                                        <span class="row-label folder-path truncate" title={folder.path}>
                                            {folder.path}
                                        </span>
                                        <button
                                            class="icon-btn danger"
                                            aria-label={`Quitar ${folder.path}`}
                                            title={appStore.isIndexing ? 'No se puede quitar mientras se escanea' : 'Quitar carpeta'}
                                            disabled={appStore.isIndexing}
                                            onclick={() => void appStore.removeMusicFolder(folder.id)}
                                        >
                                            <Trash2 size={16} />
                                        </button>
                                    </div>
                                {:else}
                                    <div class="row">
                                        <span class="row-hint">Aún no agregaste carpetas de música</span>
                                    </div>
                                {/each}

                                <button class="row row-link action" onclick={() => void handleBrowseFolder()}>
                                    <span class="row-label">Agregar carpeta</span>
                                    <FolderPlus size={16} />
                                </button>

                                {#if showManualPath}
                                    <form class="row folder-form" onsubmit={handleAddFolder}>
                                        <input
                                            type="text"
                                            class="text-input"
                                            placeholder="Ruta, p. ej. /storage/emulated/0/Music"
                                            aria-label="Ruta de la carpeta"
                                            bind:value={newFolderPath}
                                        />
                                        <button type="submit" class="text-btn" disabled={!newFolderPath.trim()}>
                                            Agregar
                                        </button>
                                    </form>
                                {:else}
                                    <button class="row row-link" onclick={() => (showManualPath = true)}>
                                        <span class="row-label muted">Escribir una ruta</span>
                                    </button>
                                {/if}

                                <button
                                    class="row row-link"
                                    disabled={appStore.isIndexing}
                                    onclick={() => void appStore.reindexLibrary()}
                                >
                                    <div class="row-text">
                                        <span class="row-label">Volver a escanear</span>
                                        {#if appStore.statusMessage}
                                            <span class="row-hint" aria-live="polite">{appStore.statusMessage}</span>
                                        {/if}
                                    </div>
                                    <span class="row-value">{appStore.isIndexing ? 'Escaneando…' : ''}</span>
                                </button>
                            </div>
                        </section>

                        <section class="group" aria-labelledby="g-letras">
                            <h2 id="g-letras" class="group-title">Letras y metadatos</h2>
                            <div class="group-surface">
                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Descargar letras</span>
                                        <span class="row-hint">Desde LRCLIB, si no hay letra local</span>
                                    </div>
                                    {@render toggle(appStore.settings.downloadLyricsOnline, 'Descargar letras', (v) =>
                                        void appStore.updateSettings({ downloadLyricsOnline: v }),
                                    )}
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Guardar letras como .lrc</span>
                                        <span class="row-hint">Junto al archivo de audio</span>
                                    </div>
                                    {@render toggle(appStore.settings.saveLyricsToLrc, 'Guardar letras como .lrc', (v) =>
                                        void appStore.updateSettings({ saveLyricsToLrc: v }),
                                    )}
                                </div>

                                <div class="row row-stack">
                                    <div class="row-line">
                                        <div class="row-text">
                                            <span class="row-label">Karaoke heurístico</span>
                                            <span class="row-hint">
                                                {#if appStore.settings.karaokeHeuristic}
                                                    Intenta seguir cada palabra estimando cómo canta el artista (puede variar en notas largas)
                                                {:else}
                                                    Resalta la línea completa y salta limpio de una frase a otra
                                                {/if}
                                            </span>
                                        </div>
                                        {@render toggle(
                                            appStore.settings.karaokeHeuristic,
                                            'Karaoke heurístico',
                                            (v) => void appStore.updateSettings({ karaokeHeuristic: v }),
                                        )}
                                    </div>
                                    <div
                                        class="karaoke-demo"
                                        class:heuristic-on={appStore.settings.karaokeHeuristic}
                                        class:paused={isLite}
                                        aria-hidden="true"
                                    >
                                        <span class="kd-badge">
                                            {appStore.settings.karaokeHeuristic
                                                ? 'Palabra por palabra (estimado)'
                                                : 'Línea completa'}
                                        </span>
                                        <div class="kd-lines">
                                            <span class="kd-line kd-active">
                                                {#if appStore.settings.karaokeHeuristic}
                                                    <span class="kd-sweep">Siente el ritmo en cada palabra</span>
                                                {:else}
                                                    Siente el ritmo en cada palabra
                                                {/if}
                                            </span>
                                            <span class="kd-line kd-next">La siguiente frase espera su turno</span>
                                        </div>
                                    </div>
                                </div>

                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Información de artistas</span>
                                        <span class="row-hint">Fotos, biografía y artistas similares</span>
                                    </div>
                                    {@render toggle(
                                        appStore.settings.downloadArtistInformation,
                                        'Información de artistas',
                                        (v) => void appStore.updateSettings({ downloadArtistInformation: v }),
                                    )}
                                </div>

                                {#if appStore.settings.downloadArtistInformation}
                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Actualizar fotos de artistas</span>
                                            <span class="row-hint">Se guardan en el equipo; solo se descargan de nuevo si cambian</span>
                                        </div>
                                        {@render picker(
                                            appStore.settings.artistInfoRefresh ?? 'monthly',
                                            artistRefreshItems,
                                            artistRefreshLabel,
                                            'Actualizar fotos de artistas',
                                            (v) =>
                                                void appStore.updateSettings({
                                                    artistInfoRefresh: v as 'daily' | 'weekly' | 'monthly',
                                                }),
                                        )}
                                    </div>
                                {/if}
                            </div>
                        </section>
                    {:else}
                        {#if !isAndroidUA}
                            <section class="group" aria-labelledby="g-discord">
                                <h2 id="g-discord" class="group-title">Discord</h2>
                                <div class="group-surface">
                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Discord</span>
                                            <span class="row-hint">Muestra lo que estás escuchando</span>
                                        </div>
                                        {@render toggle(appStore.settings.enableDiscordRichPresence, 'Discord', (v) =>
                                            void appStore.updateSettings({ enableDiscordRichPresence: v }),
                                        )}
                                    </div>
                                    {#if appStore.settings.enableDiscordRichPresence}
                                        <div class="row">
                                            <div class="row-text">
                                                <span class="row-label">Carátula del álbum</span>
                                                <span class="row-hint">Se busca en Deezer y, si falla, en iTunes</span>
                                            </div>
                                            {@render toggle(
                                                appStore.settings.discordShowCover,
                                                'Carátula del álbum en Discord',
                                                (v) => void appStore.updateSettings({ discordShowCover: v }),
                                            )}
                                        </div>
                                        <div class="row">
                                            <div class="row-text">
                                                <span class="row-label">Detalles técnicos</span>
                                                <span class="row-hint">Formato y calidad (FLAC 44 kHz, MP3 320 kbps)</span>
                                            </div>
                                            {@render toggle(
                                                appStore.settings.discordShowTechnical,
                                                'Detalles técnicos en Discord',
                                                (v) => void appStore.updateSettings({ discordShowTechnical: v }),
                                            )}
                                        </div>
                                        <div class="row">
                                            <div class="row-text">
                                                <span class="row-label">Botones</span>
                                                <span class="row-hint">Buscar en YouTube y abrir el repositorio</span>
                                            </div>
                                            {@render toggle(
                                                appStore.settings.discordShowButtons,
                                                'Botones en Discord',
                                                (v) => void appStore.updateSettings({ discordShowButtons: v }),
                                            )}
                                        </div>
                                        <div class="row">
                                            <div class="row-text">
                                                <span class="row-label">Nombre en Discord</span>
                                                <span class="row-hint">Lo que muestra tu perfil al escuchar</span>
                                            </div>
                                            {@render picker(
                                                appStore.settings.discordStatusDisplay,
                                                discordStatusItems,
                                                discordStatusLabel,
                                                'Nombre en Discord',
                                                (v) =>
                                                    void appStore.updateSettings({
                                                        discordStatusDisplay: v as
                                                            | 'details'
                                                            | 'state'
                                                            | 'name',
                                                    }),
                                            )}
                                        </div>
                                        <div class="row">
                                            <div class="row-text">
                                                <span class="row-label">Mostrar al estar inactivo</span>
                                                <span class="row-hint">«Explorando la biblioteca» con la app abierta</span>
                                            </div>
                                            {@render toggle(
                                                appStore.settings.discordIdlePresence,
                                                'Presencia inactiva en Discord',
                                                (v) => void appStore.updateSettings({ discordIdlePresence: v }),
                                            )}
                                        </div>
                                    {/if}
                                </div>
                            </section>
                        {/if}

                        <section class="group" aria-labelledby="g-sync">
                            <h2 id="g-sync" class="group-title">Sincronización LAN</h2>
                            <div class="group-surface">
                                {#if !isAndroidUA}
                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Servidor PC (opt-in)</span>
                                            <span class="row-hint">
                                                Comparte música, listas .m3u8 y estadísticas por Wi-Fi local
                                            </span>
                                        </div>
                                        {@render toggle(
                                            appStore.syncServer.running,
                                            'Servidor de sincronización LAN',
                                            () => void appStore.toggleLanSyncServer(appStore.syncServer.profile),
                                            appStore.syncServerBusy,
                                        )}
                                    </div>

                                    <div class="row">
                                        <div class="row-text">
                                            <span class="row-label">Perfil de envío</span>
                                            <span class="row-hint">Compacto transcodifica a Opus (requiere ffmpeg)</span>
                                        </div>
                                        {@render picker(
                                            appStore.syncServer.profile,
                                            syncProfileItems,
                                            syncProfileLabel,
                                            'Perfil de envío LAN',
                                            (v) => void appStore.setLanSyncProfile(v as SyncProfile),
                                        )}
                                    </div>

                                    {#if appStore.syncServerError}
                                        <div class="row">
                                            <p class="update-error" role="alert">{appStore.syncServerError}</p>
                                        </div>
                                    {/if}

                                    {#if appStore.syncServer.running}
                                        {@const safeQrSvg = sanitizeQrSvg(appStore.syncServer.qrSvg)}
                                        <div class="row row-stack sync-card">
                                            <div class="row-line">
                                                <span class="sync-status-pill">Servidor activo</span>
                                                <span class="row-hint tabular-num">
                                                    {appStore.syncServer.trackCount} canciones disponibles
                                                </span>
                                            </div>

                                            {#if safeQrSvg}
                                                <div class="sync-qr-wrap">
                                                    <div
                                                        class="sync-qr-box"
                                                        role="img"
                                                        aria-label="Código QR de emparejamiento LAN"
                                                    >
                                                        {@html safeQrSvg}
                                                    </div>
                                                </div>
                                            {:else}
                                                <p class="row-hint" role="status">
                                                    El QR no está disponible; comparte la URL o el
                                                    token de abajo.
                                                </p>
                                            {/if}

                                            {#if appStore.syncServer.url}
                                                <div class="sync-copy-block">
                                                    <span class="sync-label">URL de emparejamiento</span>
                                                    <div class="sync-copy-row">
                                                        <code class="sync-code truncate" title={appStore.syncServer.url}>
                                                            {appStore.syncServer.url}
                                                        </code>
                                                        <button
                                                            type="button"
                                                            class="sync-copy-btn"
                                                            aria-label="Copiar URL de emparejamiento"
                                                            onclick={() => void copySyncValue('url', appStore.syncServer.url)}
                                                        >
                                                            {#if copiedField === 'url'}
                                                                <Check size={15} />
                                                            {:else}
                                                                <Copy size={15} />
                                                            {/if}
                                                        </button>
                                                    </div>
                                                </div>
                                            {/if}

                                            {#if appStore.syncServer.token}
                                                <div class="sync-copy-block">
                                                    <span class="sync-label">Token de acceso</span>
                                                    <div class="sync-copy-row">
                                                        <code class="sync-code truncate" title={appStore.syncServer.token}>
                                                            {appStore.syncServer.token}
                                                        </code>
                                                        <button
                                                            type="button"
                                                            class="sync-copy-btn"
                                                            aria-label="Copiar token de acceso"
                                                            onclick={() => void copySyncValue('token', appStore.syncServer.token)}
                                                        >
                                                            {#if copiedField === 'token'}
                                                                <Check size={15} />
                                                            {:else}
                                                                <Copy size={15} />
                                                            {/if}
                                                        </button>
                                                    </div>
                                                </div>
                                            {/if}

                                            {#if appStore.syncServer.wanUrl}
                                                {@const safeWanQrSvg = sanitizeQrSvg(appStore.syncServer.wanQrSvg)}
                                                <div class="sync-copy-block">
                                                    <span class="sync-label">
                                                        Fuera de casa: puerta de enlace pública
                                                    </span>
                                                    {#if safeWanQrSvg}
                                                        <div class="sync-qr-wrap">
                                                            <div
                                                                class="sync-qr-box"
                                                                role="img"
                                                                aria-label="Código QR de emparejamiento fuera de casa"
                                                            >
                                                                {@html safeWanQrSvg}
                                                            </div>
                                                        </div>
                                                    {/if}
                                                    <div class="sync-copy-row">
                                                        <code
                                                            class="sync-code truncate"
                                                            title={appStore.syncServer.wanUrl}
                                                        >
                                                            {appStore.syncServer.wanUrl}
                                                        </code>
                                                        <button
                                                            type="button"
                                                            class="sync-copy-btn"
                                                            aria-label="Copiar URL pública de emparejamiento"
                                                            onclick={() => void copySyncValue('wan', appStore.syncServer.wanUrl)}
                                                        >
                                                            {#if copiedField === 'wan'}
                                                                <Check size={15} />
                                                            {:else}
                                                                <Copy size={15} />
                                                            {/if}
                                                        </button>
                                                    </div>
                                                    <span class="row-hint">
                                                        El móvil usa esta dirección cuando está fuera de la red de casa.
                                                    </span>
                                                </div>
                                            {:else if appStore.syncServer.gateway.error}
                                                <p class="row-hint" role="status">
                                                    {appStore.syncServer.gateway.error}
                                                </p>
                                            {:else}
                                                <p class="row-hint" role="status">
                                                    Abriendo la puerta de enlace en el router…
                                                </p>
                                            {/if}
                                        </div>
                                    {/if}
                                {/if}

                                <div class="row row-stack sync-card">
                                    <div class="row-text">
                                        <span class="row-label">Cliente Móvil / Espejo</span>
                                        <span class="row-hint">
                                            Recibe tu librería, listas .m3u8 y estadísticas desde una PC
                                        </span>
                                    </div>

                                    {#if isAndroidUA && isTauriRuntime()}
                                        <button
                                            type="button"
                                            class="sync-scan-btn"
                                            disabled={appStore.syncBusy || appStore.syncProgress.running || scanningQr}
                                            onclick={() => void handleScanQr()}
                                        >
                                            <QrCode size={16} />
                                            <span>{scanningQr ? 'Abriendo cámara…' : 'Escanear QR del PC'}</span>
                                        </button>
                                    {/if}

                                    {#if isTauriRuntime()}
                                        <div class="sync-discover">
                                            <button
                                                type="button"
                                                class="sync-discover-btn"
                                                disabled={appStore.syncBusy || appStore.syncProgress.running || appStore.discoveringSyncServers}
                                                onclick={() => void appStore.discoverLanSyncServers()}
                                            >
                                                <Search size={15} />
                                                <span>
                                                    {appStore.discoveringSyncServers
                                                        ? 'Buscando PCs en la red…'
                                                        : 'Buscar PCs en la red'}
                                                </span>
                                            </button>

                                            {#if discoveredOthers.length > 0}
                                                <ul class="sync-discovered-list" aria-label="PCs encontradas">
                                                    {#each discoveredOthers as server (server.url)}
                                                        <li>
                                                            <button
                                                                type="button"
                                                                class="sync-discovered-item"
                                                                disabled={appStore.syncBusy || appStore.syncProgress.running}
                                                                onclick={() => void pairWithDiscovered(server)}
                                                            >
                                                                <Wifi size={15} />
                                                                <span class="sync-discovered-name truncate">{server.name}</span>
                                                                <span class="sync-discovered-url tabular-num">
                                                                    {server.url.replace('http://', '')}
                                                                </span>
                                                            </button>
                                                        </li>
                                                    {/each}
                                                </ul>
                                            {/if}
                                        </div>
                                    {/if}

                                    {#if appStore.savedSyncPairing}
                                        <div class="sync-copy-block">
                                            <span class="sync-label">Último emparejamiento</span>
                                            <div class="sync-copy-row">
                                                <code class="sync-code truncate" title={appStore.savedSyncPairing.url}>
                                                    {appStore.savedSyncPairing.url}
                                                </code>
                                                <button
                                                    type="button"
                                                    class="sync-copy-btn"
                                                    onclick={() => void handleForgetSyncPairing()}
                                                >
                                                    Olvidar
                                                </button>
                                            </div>
                                        </div>
                                    {/if}

                                    <form class="sync-form" onsubmit={handleStartSyncClient}>
                                        <div class="sync-field">
                                            <label class="sync-label" for="sync-pairing-url">
                                                URL de emparejamiento o código QR
                                            </label>
                                            <input
                                                id="sync-pairing-url"
                                                type="text"
                                                class="text-input sync-input"
                                                placeholder="ciacco-sync://192.168.1.10:12345?v=4&token=..."
                                                autocomplete="off"
                                                autocapitalize="off"
                                                spellcheck={false}
                                                disabled={appStore.syncBusy || appStore.syncProgress.running}
                                                bind:value={syncPairingUrl}
                                            />
                                        </div>

                                        <div class="sync-field">
                                            <label class="sync-label" for="sync-token">
                                                Token (opcional si ya viene en la URL)
                                            </label>
                                            <input
                                                id="sync-token"
                                                type="text"
                                                class="text-input sync-input"
                                                placeholder="Token de sesión"
                                                autocomplete="off"
                                                autocapitalize="off"
                                                spellcheck={false}
                                                disabled={appStore.syncBusy || appStore.syncProgress.running}
                                                bind:value={syncToken}
                                            />
                                        </div>

                                        <div class="sync-actions">
                                            <button
                                                type="submit"
                                                class="update-btn sync-submit-btn"
                                                disabled={appStore.syncBusy || appStore.syncProgress.running || !syncPairingUrl.trim()}
                                            >
                                                <Wifi size={15} />
                                                <span>{appStore.syncBusy || appStore.syncProgress.running ? 'Sincronizando…' : 'Sincronizar ahora'}</span>
                                            </button>

                                            {#if appStore.syncBusy || appStore.syncProgress.running}
                                                <button
                                                    type="button"
                                                    class="sync-cancel-btn"
                                                    onclick={() => void appStore.cancelLanSyncClient()}
                                                >
                                                    <X size={15} />
                                                    <span>Cancelar</span>
                                                </button>
                                            {/if}
                                        </div>
                                    </form>

                                    {#if appStore.syncBusy || appStore.syncProgress.stage !== 'idle'}
                                        {@const prog = appStore.syncProgress}
                                        {@const rank = syncStageRank(prog.stage)}
                                        {@const pct =
                                            prog.stage === 'copying' && prog.totalFiles > 0
                                                ? Math.max(
                                                      0,
                                                      Math.min(
                                                          100,
                                                          Math.round((prog.completedFiles / prog.totalFiles) * 100),
                                                      ),
                                                  )
                                                : prog.stage === 'done'
                                                  ? 100
                                                  : null}
                                        <div class="sync-progress-band">
                                            <ol class="sync-stages" aria-label="Etapas de sincronización">
                                                {#each syncStages as step, idx (step.id)}
                                                    {@const isDone = rank > idx}
                                                    {@const isActive = prog.stage === step.id}
                                                    <li class="sync-stage" class:done={isDone} class:active={isActive}>
                                                        <span>{step.label}</span>
                                                    </li>
                                                {/each}
                                            </ol>

                                            {#if prog.running || prog.stage === 'done'}
                                                <div
                                                    class="update-progress-track"
                                                    role="progressbar"
                                                    aria-label="Progreso de sincronización LAN"
                                                    aria-valuemin={0}
                                                    aria-valuemax={100}
                                                    aria-valuenow={pct ?? undefined}
                                                >
                                                    <div
                                                        class="update-progress-fill"
                                                        class:indeterminate={pct === null}
                                                        style:transform={pct !== null ? `scaleX(${pct / 100})` : undefined}
                                                    ></div>
                                                </div>
                                            {/if}

                                            <p class="sync-status-line tabular-num" aria-live="polite">
                                                {syncStageStatusText(prog)}
                                            </p>

                                            {#if prog.currentFile && prog.stage === 'copying'}
                                                <p class="row-hint truncate" title={prog.currentFile}>
                                                    {prog.currentFile}
                                                </p>
                                            {/if}

                                            {#if prog.error || appStore.syncError}
                                                <p class="update-error" role="alert">
                                                    {prog.error ?? appStore.syncError}
                                                </p>
                                            {/if}
                                        </div>
                                    {:else if appStore.syncError}
                                        <p class="update-error" role="alert">{appStore.syncError}</p>
                                    {/if}

                                    {#if appStore.syncResult && !appStore.syncBusy}
                                        {@const res = appStore.syncResult}
                                        <div class="sync-summary tabular-num" aria-live="polite">
                                            <span>{res.copied} copiados</span>
                                            <span>{res.skipped} omitidos</span>
                                            <span>{res.deleted} eliminados</span>
                                            <span>{res.playlistsApplied} listas</span>
                                            <span>{res.statsApplied} estadísticas</span>
                                        </div>
                                    {/if}
                                </div>
                            </div>
                        </section>

                        <section class="group" aria-labelledby="g-recorrido">
                            <h2 id="g-recorrido" class="group-title">Recorrido de inicio</h2>
                            <div class="group-surface">
                                <button
                                    type="button"
                                    class="row row-link"
                                    onclick={() => void appStore.updateSettings({ onboardingVersion: 0 })}
                                >
                                    <div class="row-text">
                                        <span class="row-label">Volver a ver el recorrido</span>
                                        <span class="row-hint">Tema, biblioteca, audio y letras en 5 pasos</span>
                                    </div>
                                    <ChevronRight size={16} />
                                </button>
                            </div>
                        </section>

                        <section class="group" aria-labelledby="g-actualizaciones">
                            <h2 id="g-actualizaciones" class="group-title">Actualizaciones</h2>
                            <div class="group-surface">
                                <div class="row">
                                    <div class="row-text">
                                        <span class="row-label">Buscar actualizaciones al iniciar</span>
                                        <span class="row-hint">Comprueba nuevas versiones en segundo plano</span>
                                    </div>
                                    {@render toggle(
                                        appStore.settings.autoCheckUpdates !== false,
                                        'Buscar actualizaciones al iniciar',
                                        (v) => void appStore.updateSettings({ autoCheckUpdates: v }),
                                    )}
                                </div>

                                <button
                                    type="button"
                                    class="row row-link"
                                    disabled={appStore.checkingUpdates || appStore.installingUpdate}
                                    onclick={() => void appStore.checkForUpdates(false)}
                                >
                                    <div class="row-text">
                                        <span class="row-label">Buscar actualizaciones</span>
                                        {#if appStore.checkingUpdates}
                                            <span class="row-hint" aria-live="polite">Buscando nueva versión…</span>
                                        {:else if appStore.updateInfo}
                                            <span class="row-hint tabular-num">
                                                {appStore.updateInfo.available
                                                    ? `Versión actual v${appStore.updateInfo.currentVersion}`
                                                    : `Al día · v${appStore.updateInfo.currentVersion}`}
                                            </span>
                                        {/if}
                                    </div>
                                    <span class="row-value" aria-live="polite">
                                        {#if appStore.checkingUpdates}
                                            Buscando…
                                        {/if}
                                        <RefreshCw size={15} class={appStore.checkingUpdates ? 'update-spin' : ''} />
                                    </span>
                                </button>

                                {#if appStore.updateInfo?.available}
                                    {@const info = appStore.updateInfo}
                                    {@const progress = appStore.updateProgress}
                                    {@const rawPct =
                                        progress?.percent ??
                                        (progress?.total && progress.total > 0
                                            ? (progress.downloaded / progress.total) * 100
                                            : null)}
                                    {@const pct =
                                        rawPct !== null && Number.isFinite(rawPct)
                                            ? Math.max(0, Math.min(100, Math.round(rawPct)))
                                            : null}
                                    <div class="row row-stack update-card">
                                        <div class="row-line">
                                            <div class="update-title">
                                                <span class="row-label">Nueva versión disponible</span>
                                                <span class="version-badge tabular-num">v{info.latestVersion}</span>
                                            </div>
                                            {#if info.assetSize}
                                                <span class="row-hint tabular-num">{formatBytes(info.assetSize)}</span>
                                            {/if}
                                        </div>

                                        {#if info.releaseNotes.trim()}
                                            <div class="release-notes" role="region" aria-label="Notas de la versión">
                                                {info.releaseNotes.trim()}
                                            </div>
                                        {/if}

                                        {#if appStore.installingUpdate}
                                            <div class="update-progress-wrap">
                                                <div
                                                    class="update-progress-track"
                                                    role="progressbar"
                                                    aria-label="Progreso de descarga"
                                                    aria-valuemin={0}
                                                    aria-valuemax={100}
                                                    aria-valuenow={pct ?? undefined}
                                                >
                                                    <div
                                                        class="update-progress-fill"
                                                        class:indeterminate={pct === null}
                                                        style:transform={pct !== null ? `scaleX(${pct / 100})` : undefined}
                                                    ></div>
                                                </div>
                                                <span class="row-hint tabular-num" aria-live="polite">
                                                    {#if progress?.total}
                                                        {pct ?? 0}% · {formatBytes(progress.downloaded)} / {formatBytes(progress.total)}
                                                    {:else if progress && progress.downloaded > 0}
                                                        Descargando… {formatBytes(progress.downloaded)}
                                                    {:else}
                                                        Preparando descarga…
                                                    {/if}
                                                </span>
                                            </div>
                                        {/if}

                                        {#if appStore.updateError}
                                            <p class="update-error" role="alert">{appStore.updateError}</p>
                                        {/if}

                                        <div class="update-actions">
                                            <button
                                                type="button"
                                                class="update-btn"
                                                disabled={appStore.installingUpdate}
                                                onclick={() => void appStore.installUpdate()}
                                            >
                                                {#if appStore.installingUpdate}
                                                    Instalando…
                                                {:else if info.canAutoInstall}
                                                    <Download size={15} />
                                                    <span>Descargar e instalar</span>
                                                {:else}
                                                    <ExternalLink size={15} />
                                                    <span>Abrir release</span>
                                                {/if}
                                            </button>
                                            {#if appStore.updateError && info.canAutoInstall}
                                                <button
                                                    type="button"
                                                    class="update-link-btn"
                                                    onclick={() => void openExternalUrl(info.releaseUrl)}
                                                >
                                                    Abrir release
                                                </button>
                                            {/if}
                                        </div>
                                    </div>
                                {:else if appStore.updateError}
                                    <div class="row">
                                        <p class="update-error" role="alert">{appStore.updateError}</p>
                                    </div>
                                {/if}
                            </div>
                        </section>
                    {/if}
                </div>
            {/key}
        </div>
    </div>
</section>

<FolderPickerModal
    open={pickerOpen}
    onSelect={(path) => {
        void appStore.addMusicFolder(path);
    }}
    onClose={() => {
        pickerOpen = false;
    }}
/>

<style>
    .settings-view {
        height: 100%;
        width: 100%;
        min-width: 0;
        overflow: hidden;
        background: transparent;
        display: flex;
        flex-direction: column;
    }

    .settings-shell {
        flex: 1;
        min-height: 0;
        width: 100%;
        max-width: 940px;
        margin: 0 auto;
        padding: 24px 28px 0;
        display: grid;
        grid-template-columns: 224px minmax(0, 1fr);
        gap: 28px;
    }

    /* Desktop: settings starts under the floating controls, no reserved bar. */
    @media (min-width: 769px) {
        .settings-shell {
            padding-top: calc(24px + var(--chrome-top));
        }
    }

    .settings-rail {
        display: flex;
        flex-direction: column;
        gap: 18px;
        min-width: 0;
    }

    .settings-head {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 0 4px;
    }

    h1 {
        font-size: 24px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    .back-btn {
        width: 32px;
        height: 32px;
        margin-left: -6px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
    }

    .back-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .settings-nav {
        display: flex;
        flex-direction: column;
        gap: 4px;
        padding: 8px;
        border-radius: var(--radius-lg);
        background: var(--surface-card);
        border: 1px solid var(--surface-card-border);
        box-shadow: var(--surface-card-shadow);
        backdrop-filter: blur(14px);
    }

    :global(html[data-lite='true']) .settings-nav {
        backdrop-filter: none;
        background: var(--bg-elevated);
    }

    .nav-pill {
        display: flex;
        align-items: center;
        gap: 10px;
        width: 100%;
        min-height: 38px;
        padding: 0 12px;
        border-radius: var(--radius-md);
        font-size: 13.5px;
        font-weight: 500;
        color: var(--text-secondary);
        text-align: left;
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .nav-pill:hover:not(.active) {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .nav-pill.active {
        background: var(--accent-soft);
        color: var(--accent-text);
    }

    .nav-icon {
        display: grid;
        place-items: center;
        flex-shrink: 0;
        opacity: 0.85;
    }

    .nav-pill.active .nav-icon {
        opacity: 1;
    }

    .nav-label {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .settings-pane {
        min-width: 0;
        min-height: 0;
        overflow-y: auto;
        overflow-x: clip;
        padding: 2px 4px 56px 0;
    }

    .tab-panel {
        display: flex;
        flex-direction: column;
        gap: 26px;
        animation: st-tab-enter 180ms cubic-bezier(0.22, 1, 0.36, 1) both;
    }

    @keyframes st-tab-enter {
        from {
            opacity: 0;
            transform: translateY(4px);
        }
        to {
            opacity: 1;
            transform: translateY(0);
        }
    }

    /* Atomic tab entrance: each group and row settles on its own. */
    .tab-panel > .group:nth-of-type(1) { --g: 0; }
    .tab-panel > .group:nth-of-type(2) { --g: 1; }
    .tab-panel > .group:nth-of-type(3) { --g: 2; }
    .tab-panel > .group:nth-of-type(n + 4) { --g: 3; }

    .tab-panel .group-title,
    .tab-panel .group-surface > * {
        animation: dp-rise-in 380ms var(--ease-out-quart) backwards;
        animation-delay: calc(var(--g, 0) * 70ms + 30ms);
    }

    .tab-panel .group-surface > :nth-child(2) { animation-delay: calc(var(--g, 0) * 70ms + 55ms); }
    .tab-panel .group-surface > :nth-child(3) { animation-delay: calc(var(--g, 0) * 70ms + 80ms); }
    .tab-panel .group-surface > :nth-child(4) { animation-delay: calc(var(--g, 0) * 70ms + 105ms); }
    .tab-panel .group-surface > :nth-child(5) { animation-delay: calc(var(--g, 0) * 70ms + 130ms); }
    .tab-panel .group-surface > :nth-child(6) { animation-delay: calc(var(--g, 0) * 70ms + 155ms); }
    .tab-panel .group-surface > :nth-child(7) { animation-delay: calc(var(--g, 0) * 70ms + 180ms); }
    .tab-panel .group-surface > :nth-child(n + 8) { animation-delay: calc(var(--g, 0) * 70ms + 205ms); }

    :global(html[data-lite='true']) .tab-panel {
        animation: none;
    }

    @media (prefers-reduced-motion: reduce) {
        .tab-panel {
            animation: none;
        }
    }

    .group {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .group-title {
        font-size: 13.5px;
        font-weight: 400;
        color: var(--text-muted);
        padding-left: 16px;
    }

    .group-surface {
        background: var(--surface-card);
        border: 1px solid var(--surface-card-border);
        box-shadow: var(--surface-card-shadow);
        border-radius: var(--radius-lg);
        overflow: hidden;
    }

    .row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 16px;
        width: 100%;
        min-height: 48px;
        padding: 8px 16px;
        text-align: left;
        color: var(--text-primary);
        box-shadow: inset 0 -1px 0 var(--border-subtle);
    }

    .row:last-child {
        box-shadow: none;
    }

    .row-link {
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .row-link:hover:not(:disabled) {
        background: var(--bg-hover);
    }

    .row-link:focus-visible {
        outline-offset: -2px;
    }

    .row-link:disabled {
        cursor: default;
    }

    .row-link.action {
        color: var(--accent-text);
    }

    .row-link.action .row-label {
        color: inherit;
    }

    .row.row-disabled,
    .syn-advanced-wrap.row-disabled {
        opacity: 0.45;
    }

    .row.row-disabled .segmented button,
    .row.row-disabled .style-card {
        cursor: not-allowed;
    }

    .row-text {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .row-label {
        font-size: 15px;
        min-width: 0;
    }

    .row-label.muted {
        color: var(--text-secondary);
    }

    .row-hint {
        font-size: 12px;
        color: var(--text-muted);
    }

    .row-value {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: 13.5px;
        color: var(--text-muted);
        flex-shrink: 0;
    }

    .row-stack {
        flex-direction: column;
        align-items: stretch;
        gap: 8px;
        padding-top: 12px;
        padding-bottom: 12px;
    }

    .row-line {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 16px;
    }

    .folder-path {
        font-size: 13.5px;
        color: var(--text-secondary);
    }

    /* Theme segmented control */
    .segmented {
        display: inline-flex;
        padding: 2px;
        border-radius: var(--radius-sm);
        background: var(--bg-input);
        flex-shrink: 0;
    }

    .segmented button {
        height: 28px;
        padding: 0 12px;
        border-radius: calc(var(--radius-sm) - 2px);
        font-size: 13.5px;
        color: var(--text-secondary);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .segmented button.on {
        background: var(--bg-active);
        color: var(--text-primary);
    }

    /* Circle swatches */
    .dots {
        display: flex;
        flex-wrap: wrap;
        justify-content: flex-end;
        gap: 2px;
    }

    .dot {
        width: 30px;
        height: 30px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        border: 2px solid transparent;
        transition:
            border-color var(--dur-fast) var(--ease-out-quart),
            transform 140ms var(--ease-out-quart);
    }

    .dot:active {
        transform: scale(0.9);
    }

    .dot span {
        width: 20px;
        height: 20px;
        border-radius: 50%;
        box-shadow: inset 0 0 0 1px var(--border-strong);
    }

    .dot.on {
        border-color: var(--text-primary);
    }

    /* Synesthesia Visual Style Cards */
    .style-cards {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
        margin-top: 4px;
    }

    .style-card {
        display: flex;
        flex-direction: column;
        gap: 10px;
        padding: 10px;
        border-radius: var(--radius-md);
        border: 1.5px solid var(--border-subtle);
        background: var(--bg-input);
        text-align: left;
        transition:
            border-color 180ms var(--ease-out-quart),
            background-color 180ms var(--ease-out-quart),
            transform 220ms cubic-bezier(0.34, 1.56, 0.64, 1);
    }

    .style-card:hover:not(:disabled) {
        border-color: var(--border-strong);
    }

    .style-card.on {
        border-color: var(--accent-color);
        background: color-mix(in srgb, var(--accent-soft) 55%, var(--bg-input));
        animation: card-pop 280ms cubic-bezier(0.34, 1.56, 0.64, 1);
    }

    @keyframes card-pop {
        0% {
            transform: scale(0.97);
        }
        60% {
            transform: scale(1.015);
        }
        100% {
            transform: scale(1);
        }
    }

    .style-preview {
        position: relative;
        height: 74px;
        border-radius: calc(var(--radius-md) - 4px);
        overflow: hidden;
        background: var(--preview-bg);
        border: 1px solid var(--preview-border);
    }

    .style-check {
        position: absolute;
        top: 6px;
        right: 6px;
        width: 20px;
        height: 20px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        z-index: 2;
    }

    .style-meta {
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding: 0 2px;
    }

    .style-name {
        font-size: 14px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .style-desc {
        font-size: 11.5px;
        color: var(--text-muted);
        line-height: 1.35;
    }

    /* Distinct Sinestesia preview: deep AMOLED space with sharp multi-scale instrument orbs */
    .preview-bokeh {
        background: radial-gradient(circle at 50% 60%, var(--preview-bokeh-top) 0%, var(--preview-bokeh-bot) 100%);
    }

    .orb {
        position: absolute;
        border-radius: 50%;
        will-change: transform, opacity;
    }

    .orb-1 {
        width: 34px;
        height: 34px;
        top: 16px;
        left: 12%;
        background: radial-gradient(circle, var(--accent-color) 0%, color-mix(in srgb, var(--accent-color) 35%, transparent) 46%, transparent 74%);
        animation: orb-drift-a 3.8s ease-in-out infinite alternate;
    }

    .orb-2 {
        width: 24px;
        height: 24px;
        bottom: 10px;
        left: 46%;
        background: radial-gradient(circle, var(--preview-orb-rose) 0%, var(--preview-orb-rose-soft) 48%, transparent 74%);
        animation: orb-drift-b 4.4s ease-in-out infinite alternate;
    }

    .orb-3 {
        width: 11px;
        height: 11px;
        top: 14px;
        right: 18%;
        background: radial-gradient(circle, var(--preview-orb-cyan) 0%, var(--preview-orb-cyan-soft) 55%, transparent 80%);
        animation: orb-drift-a 2.6s ease-in-out infinite alternate-reverse;
    }

    .orb-4 {
        width: 9px;
        height: 9px;
        bottom: 16px;
        right: 28%;
        background: radial-gradient(circle, var(--preview-orb-amber) 0%, var(--preview-orb-amber-soft) 55%, transparent 80%);
        animation: orb-drift-b 2.2s ease-in-out infinite alternate-reverse;
    }

    /* Distinct Lava preview: full-bleed vivid molten liquid filling the entire frame edge-to-edge */
    .preview-lava {
        background: linear-gradient(
            135deg,
            color-mix(in srgb, var(--accent-color) 65%, var(--preview-lava-1)) 0%,
            var(--preview-lava-2) 52%,
            var(--preview-lava-3) 100%
        );
    }

    .lava-blob {
        position: absolute;
        border-radius: 44% 56% 52% 48% / 48% 42% 58% 52%;
        filter: blur(14px);
        opacity: 0.92;
        will-change: transform;
    }

    .lava-1 {
        width: 110px;
        height: 92px;
        top: -28px;
        left: -14px;
        background: var(--accent-color);
        animation: lava-flow-a 4.8s ease-in-out infinite alternate;
    }

    .lava-2 {
        width: 105px;
        height: 88px;
        bottom: -26px;
        right: -12px;
        background: var(--preview-lava-2);
        animation: lava-flow-b 5.4s ease-in-out infinite alternate;
    }

    .lava-3 {
        width: 86px;
        height: 76px;
        top: -6px;
        left: 34%;
        background: var(--preview-lava-3);
        opacity: 0.78;
        animation: lava-flow-a 4.2s ease-in-out infinite alternate-reverse;
    }

    .style-preview.paused .orb,
    .style-preview.paused .lava-blob,
    .karaoke-demo.paused .kd-sweep {
        animation-play-state: paused;
    }

    /* Visual Karaoke Heuristic demo */
    .karaoke-demo {
        display: flex;
        flex-direction: column;
        gap: 6px;
        padding: 10px 12px;
        border-radius: var(--radius-md);
        background: color-mix(in srgb, var(--bg-primary) 52%, transparent);
        border: 1px solid color-mix(in srgb, var(--text-primary) 8%, transparent);
    }

    .kd-badge {
        align-self: flex-start;
        font-size: 10.5px;
        font-weight: 600;
        letter-spacing: 0.03em;
        color: var(--accent-text);
        opacity: 0.9;
    }

    .kd-lines {
        display: flex;
        flex-direction: column;
        gap: 3px;
    }

    .kd-line {
        font-size: 13.5px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    .kd-active {
        color: var(--text-primary);
    }

    .kd-next {
        color: var(--text-primary);
        opacity: 0.32;
        font-size: 12.5px;
    }

    .kd-sweep {
        display: inline-block;
        color: transparent;
        background: linear-gradient(
            90deg,
            var(--text-primary) 0%,
            var(--text-primary) 48%,
            color-mix(in srgb, var(--text-primary) 34%, transparent) 54%,
            color-mix(in srgb, var(--text-primary) 34%, transparent) 100%
        );
        background-size: 220% 100%;
        -webkit-background-clip: text;
        background-clip: text;
        animation: kd-karaoke-sweep 3.2s linear infinite;
    }

    @keyframes kd-karaoke-sweep {
        0% {
            background-position: 100% 0;
        }
        80% {
            background-position: 0% 0;
        }
        100% {
            background-position: 0% 0;
        }
    }

    @keyframes orb-drift-a {
        0% {
            transform: translate3d(-4px, -3px, 0) scale(0.92);
        }
        100% {
            transform: translate3d(8px, 6px, 0) scale(1.12);
        }
    }

    @keyframes orb-drift-b {
        0% {
            transform: translate3d(6px, -4px, 0) scale(1.06);
        }
        100% {
            transform: translate3d(-7px, 5px, 0) scale(0.9);
        }
    }

    @keyframes lava-flow-a {
        0% {
            transform: translate3d(-6px, 4px, 0) scale(1, 0.94);
        }
        100% {
            transform: translate3d(14px, -6px, 0) scale(1.12, 1.06);
        }
    }

    @keyframes lava-flow-b {
        0% {
            transform: translate3d(8px, -4px, 0) scale(1.08, 0.94);
        }
        100% {
            transform: translate3d(-14px, 6px, 0) scale(0.94, 1.1);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .style-card.on,
        .orb,
        .lava-blob {
            animation: none;
        }
    }

    /* Advanced Synesthesia Mode */
    .syn-advanced-wrap {
        border-top: 1px solid var(--border-subtle);
    }

    .syn-adv-trigger {
        box-shadow: none;
    }

    .syn-adv-title {
        display: inline-flex;
        align-items: center;
        gap: 7px;
    }

    .row-value :global(.adv-chev) {
        transition: transform 180ms var(--ease-out-quart);
    }

    .row-value :global(.adv-chev.open) {
        transform: rotate(180deg);
    }

    .syn-adv-body {
        display: flex;
        flex-direction: column;
        gap: 16px;
        padding: 4px 16px 16px;
        border-top: 1px solid var(--border-subtle);
        background: color-mix(in srgb, var(--bg-input) 42%, transparent);
    }

    .syn-section {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding-top: 8px;
    }

    .syn-section-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
    }

    .syn-label {
        font-size: 12px;
        font-weight: 500;
        color: var(--text-muted);
    }

    .syn-reset-btn {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 26px;
        padding: 0 9px;
        border-radius: 999px;
        font-size: 12px;
        color: var(--text-secondary);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
    }

    .syn-reset-btn:hover {
        color: var(--text-primary);
        border-color: var(--border-strong);
    }

    .syn-presets {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .syn-pill {
        height: 30px;
        padding: 0 12px;
        border-radius: 999px;
        font-size: 12.5px;
        font-weight: 500;
        color: var(--text-secondary);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart);
    }

    .syn-pill:hover:not(.active) {
        border-color: var(--border-strong);
        color: var(--text-primary);
    }

    .syn-pill.active {
        background: var(--accent-color);
        border-color: var(--accent-color);
        color: var(--color-on-accent);
    }

    .syn-sliders {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px 18px;
    }

    .syn-slider-row {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .syn-slider-label {
        font-size: 13px;
        color: var(--text-primary);
    }

    .syn-slider-val {
        font-size: 12px;
        color: var(--text-muted);
    }

    .syn-range {
        width: 100%;
        height: 20px;
        accent-color: var(--accent-color);
        cursor: pointer;
    }

    .syn-profile-form {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .syn-save-btn {
        height: 34px;
        padding: 0 13px;
        border-radius: var(--radius-sm);
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 13px;
        font-weight: 500;
        flex-shrink: 0;
    }

    .syn-save-btn:hover:not(:disabled) {
        background: var(--accent-color-hover);
    }

    .syn-save-btn:disabled {
        background: var(--bg-hover);
        color: var(--text-muted);
        opacity: 0.72;
        cursor: not-allowed;
    }

    .syn-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .syn-chip {
        display: inline-flex;
        align-items: center;
        border-radius: 999px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle);
        overflow: hidden;
    }

    .syn-chip.active {
        border-color: var(--accent-color);
        background: var(--accent-soft);
    }

    .syn-chip-apply {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 28px;
        padding: 0 8px 0 11px;
        font-size: 12.5px;
        color: var(--text-primary);
    }

    .syn-chip-name {
        font-weight: 500;
    }

    .syn-chip-style {
        font-size: 11px;
        color: var(--text-muted);
    }

    .syn-chip-del {
        width: 24px;
        height: 28px;
        display: grid;
        place-items: center;
        color: var(--text-muted);
    }

    .syn-chip-del:hover {
        color: var(--color-danger-text);
        background: var(--bg-hover);
    }

    /* Select trigger as quiet inline value */
    .row :global(.st-select) {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        height: 32px;
        padding: 0 4px 0 8px;
        margin-right: -4px;
        border-radius: var(--radius-sm);
        font-size: 13.5px;
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .row :global(.st-select:hover) {
        color: var(--text-primary);
        background: var(--bg-hover);
    }

    /* Switch */
    .row :global(.st-switch) {
        width: 44px;
        height: 26px;
        padding: 2px;
        border-radius: 999px;
        background: var(--bg-active);
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .row :global(.st-switch[data-state='checked']) {
        background: var(--accent-color);
    }

    .row :global(.st-switch-thumb) {
        display: block;
        width: 22px;
        height: 22px;
        border-radius: 50%;
        background: var(--text-primary);
        transition: transform var(--dur-fast) var(--ease-out-quart);
    }

    .row :global(.st-switch[data-state='checked'] .st-switch-thumb) {
        transform: translateX(18px);
        background: var(--color-on-accent);
    }

    /* Slider */
    .row :global(.st-slider) {
        position: relative;
        display: flex;
        align-items: center;
        width: 100%;
        height: 28px;
        touch-action: none;
        cursor: pointer;
    }

    .st-track {
        position: relative;
        flex: 1;
        height: 4px;
        border-radius: 999px;
        background: var(--bg-active);
        overflow: hidden;
    }

    .row :global(.st-range) {
        position: absolute;
        height: 100%;
        background: var(--accent-color);
    }

    .row :global(.st-thumb) {
        display: block;
        width: 18px;
        height: 18px;
        border-radius: 50%;
        background: var(--text-primary);
        box-shadow: var(--shadow-sm);
    }

    .icon-btn {
        width: 32px;
        height: 32px;
        margin-right: -6px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-muted);
        flex-shrink: 0;
    }

    .icon-btn.danger:hover {
        background: var(--bg-hover);
        color: var(--color-danger-text);
    }

    .folder-form {
        gap: 8px;
    }

    .text-input {
        flex: 1;
        min-width: 0;
        height: 34px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        font-size: 13.5px;
    }

    .text-input:focus {
        border-color: var(--accent-text);
    }

    .text-input:focus-visible {
        outline: 2px solid var(--accent-color);
        outline-offset: 2px;
    }

    /* LAN Sync */
    .sync-card {
        gap: 12px;
        padding-top: 12px;
        padding-bottom: 14px;
    }

    .sync-status-pill {
        display: inline-flex;
        align-items: center;
        padding: 2px 9px;
        border-radius: 999px;
        background: var(--accent-soft);
        color: var(--accent-text);
        font-size: 12px;
        font-weight: 600;
    }

    .sync-qr-wrap {
        display: flex;
        justify-content: center;
        padding: 4px 0;
    }

    .sync-qr-box {
        background: var(--preview-qr-bg);
        padding: 12px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle);
        width: fit-content;
        max-width: 100%;
    }

    .sync-qr-box :global(svg) {
        display: block;
        width: 176px;
        max-width: 100%;
        height: auto;
    }

    .sync-copy-block,
    .sync-field {
        display: flex;
        flex-direction: column;
        gap: 5px;
        min-width: 0;
    }

    .sync-label {
        font-size: 12px;
        color: var(--text-muted);
    }

    .sync-copy-row {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
    }

    .sync-code {
        flex: 1;
        min-width: 0;
        padding: 7px 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        font-family: var(--font-mono);
        font-size: 12px;
        color: var(--text-secondary);
        user-select: text;
        -webkit-user-select: text;
    }

    .sync-copy-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-width: 36px;
        min-height: 36px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-strong);
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .sync-copy-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .sync-form {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .sync-input {
        width: 100%;
        flex: initial;
    }

    .sync-actions {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
        padding-top: 2px;
    }

    .sync-cancel-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 6px;
        min-height: 36px;
        padding: 0 14px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--color-danger-border);
        background: var(--color-danger-soft);
        color: var(--color-danger-text);
        font-size: 13.5px;
        font-weight: 500;
    }

    .sync-cancel-btn:hover {
        background: var(--color-danger-hover);
    }

    .sync-scan-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        min-height: 40px;
        padding: 0 16px;
        border-radius: var(--radius-sm);
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 13.5px;
        font-weight: 500;
    }

    .sync-scan-btn:hover:not(:disabled) {
        background: var(--accent-color-hover);
    }

    .sync-scan-btn:disabled {
        background: var(--bg-hover);
        color: var(--text-muted);
        opacity: 0.72;
        cursor: not-allowed;
    }

    .sync-discover {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .sync-discover-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        min-height: 40px;
        padding: 0 16px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-strong);
        background: var(--bg-input);
        color: var(--text-primary);
        font-size: 13.5px;
        font-weight: 500;
    }

    .sync-discover-btn:hover:not(:disabled) {
        border-color: var(--accent-color);
    }

    .sync-discover-btn:disabled {
        background: var(--bg-hover);
        color: var(--text-muted);
        border-color: var(--border-subtle);
        opacity: 0.72;
        cursor: not-allowed;
    }

    .sync-discovered-list {
        list-style: none;
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .sync-discovered-item {
        display: flex;
        align-items: center;
        gap: 8px;
        width: 100%;
        min-height: 38px;
        padding: 0 12px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        color: var(--text-primary);
        font-size: 13px;
        text-align: left;
    }

    .sync-discovered-item:hover:not(:disabled) {
        border-color: var(--accent-color);
    }

    .sync-discovered-name {
        flex: 1;
        min-width: 0;
        font-weight: 500;
    }

    .sync-discovered-url {
        color: var(--text-secondary);
        font-size: 12px;
    }

    .sync-progress-band {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding-top: 12px;
        border-top: 1px solid var(--border-subtle);
    }

    .sync-stages {
        list-style: none;
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .sync-stage {
        font-size: 11.5px;
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--bg-active);
        color: var(--text-muted);
    }

    .sync-stage.active {
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-weight: 600;
    }

    .sync-stage.done {
        background: var(--accent-soft);
        color: var(--accent-text);
    }

    .sync-status-line {
        font-size: 13px;
        color: var(--text-secondary);
    }

    .sync-summary {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .sync-summary span {
        font-size: 12px;
        padding: 3px 9px;
        border-radius: 999px;
        background: var(--bg-input);
        border: 1px solid var(--border-subtle);
        color: var(--text-secondary);
    }

    .wallpaper-actions {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .wallpaper-path {
        margin: 0;
        color: var(--text-muted);
        font-size: 12px;
        line-height: 1.5;
        overflow-wrap: anywhere;
    }

    .wallpaper-path code {
        color: var(--text-secondary);
    }

    .text-btn {
        height: 34px;
        padding: 0 8px;
        font-size: 15px;
        color: var(--accent-text);
        flex-shrink: 0;
    }

    .text-btn:disabled {
        color: var(--text-muted);
    }

    /* Updates */
    .row-value :global(.update-spin) {
        animation: update-spin 900ms linear infinite;
    }

    @keyframes update-spin {
        to {
            transform: rotate(360deg);
        }
    }

    .update-card {
        gap: 10px;
        padding-top: 12px;
        padding-bottom: 14px;
    }

    .update-title {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        flex-wrap: wrap;
    }

    .version-badge {
        display: inline-flex;
        align-items: center;
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--accent-soft);
        color: var(--accent-text);
        font-size: 12px;
        font-weight: 600;
        line-height: 1.4;
    }

    .release-notes {
        max-height: 120px;
        overflow-y: auto;
        padding: 10px 12px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
        white-space: pre-wrap;
        word-break: break-word;
    }

    .update-progress-wrap {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .update-progress-track {
        position: relative;
        height: 5px;
        border-radius: 999px;
        background: var(--bg-active);
        overflow: hidden;
    }

    .update-progress-fill {
        position: absolute;
        inset: 0;
        border-radius: 999px;
        background: var(--accent-color);
        transform-origin: left center;
        transition: transform 150ms var(--ease-out-quart);
    }

    .update-progress-fill.indeterminate {
        width: 40%;
        animation: update-indeterminate 1.2s ease-in-out infinite;
    }

    @keyframes update-indeterminate {
        0% {
            transform: translateX(-100%);
        }
        100% {
            transform: translateX(350%);
        }
    }

    .update-error {
        font-size: 12.5px;
        color: var(--color-danger-text);
    }

    .update-actions {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
    }

    .update-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 7px;
        min-height: 36px;
        padding: 0 14px;
        border-radius: var(--radius-sm);
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 13.5px;
        font-weight: 500;
    }

    .update-btn:hover:not(:disabled) {
        background: var(--accent-color-hover);
    }

    .update-link-btn {
        display: inline-flex;
        align-items: center;
        min-height: 36px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        font-size: 13.5px;
        color: var(--accent-text);
    }

    .update-link-btn:hover {
        background: var(--bg-hover);
    }

    @media (max-width: 768px) {
        .settings-view {
            overflow-y: auto;
            overflow-x: clip;
            padding: 12px 16px 36px;
            background: var(--bg-primary);
        }

        .settings-shell {
            display: flex;
            flex-direction: column;
            gap: 18px;
            padding: 0;
            max-width: none;
        }

        .settings-rail {
            gap: 12px;
        }

        .settings-head {
            gap: 8px;
            padding: 0;
        }

        h1 {
            font-family: var(--font-display);
            font-size: 30px;
            font-weight: 500;
            letter-spacing: -0.015em;
        }

        .back-btn {
            display: grid;
            place-items: center;
            width: 44px;
            height: 44px;
            margin-left: -8px;
            border-radius: 50%;
            color: var(--text-primary);
        }

        /* Wrap the sections instead of hiding them past the right edge. */
        .settings-nav {
            flex-direction: row;
            flex-wrap: wrap;
            gap: 8px;
            padding: 0;
            overflow: visible;
            background: transparent;
            border: none;
            border-radius: 0;
            backdrop-filter: none;
        }

        .nav-pill {
            width: auto;
            min-height: 40px;
            padding: 0 14px;
            border-radius: 999px;
            border: 1px solid var(--border-strong);
            background: transparent;
            flex: 0 0 auto;
        }

        .nav-pill.active {
            background: var(--accent-color);
            border-color: var(--accent-color);
            color: var(--color-on-accent);
        }

        .settings-pane {
            overflow: visible;
            padding: 0;
        }

        /* Style A: Flat Hairlines — clean sentence-case section headers on mobile */
        .group-title {
            font-size: 13.5px;
            font-weight: 600;
            color: var(--text-secondary);
            padding: 0 0 8px;
            border-bottom: 1px solid var(--border-strong);
        }

        /* Sync on a phone: one column, full-width actions, a QR you can scan from a laptop. */
        .sync-card {
            gap: 14px;
            padding: 14px 0;
        }

        .sync-qr-box {
            padding: 14px;
            border-radius: 12px;
        }

        .sync-qr-box :global(svg) {
            width: 200px;
        }

        .sync-label {
            font-size: 12.5px;
        }

        .sync-code {
            padding: 9px 10px;
            font-size: 11.5px;
        }

        .sync-actions {
            flex-direction: column;
            align-items: stretch;
            gap: 8px;
        }

        .sync-submit-btn,
        .sync-scan-btn,
        .sync-discover-btn,
        .sync-cancel-btn {
            width: 100%;
            min-height: 48px;
            border-radius: 12px;
        }

        .sync-actions .sync-cancel-btn {
            min-height: 44px;
        }

        .group-surface {
            background: transparent;
            border: none;
            border-radius: 0;
            /* The swatch row overhangs by design; clipping it drew the selected ring as a C. */
            overflow: visible;
        }

        .row {
            min-height: 56px;
            padding: 12px 0;
            border-bottom: 1px solid var(--border-subtle);
            box-shadow: none;
        }

        .row:has(.segmented) {
            flex-direction: column;
            align-items: stretch;
            gap: 10px;
        }

        .segmented {
            display: grid;
            grid-template-columns: repeat(3, minmax(0, 1fr));
            gap: 8px;
            background: transparent;
            padding: 0;
        }

        .segmented button {
            min-height: 44px;
            border-radius: 999px;
            border: 1px solid var(--border-strong);
            background: transparent;
        }

        .segmented button.on {
            background: var(--accent-color);
            border-color: var(--accent-color);
            color: var(--color-on-accent);
        }

        .syn-adv-body {
            padding: 8px 0 14px;
            background: transparent;
        }

        .syn-sliders {
            grid-template-columns: 1fr;
        }

        .syn-pill,
        .syn-save-btn {
            min-height: 40px;
        }

        .row :global(.st-select),
        .icon-btn,
        .text-input,
        .text-btn,
        .update-btn,
        .update-link-btn,
        .sync-copy-btn,
        .sync-cancel-btn {
            min-height: 44px;
        }

        .sync-copy-btn {
            min-width: 44px;
        }

        .update-btn,
        .sync-cancel-btn {
            padding: 0 18px;
            border-radius: 999px;
        }

        .icon-btn {
            width: 44px;
        }

        .row :global(.st-slider) {
            height: 44px;
        }

        .row :global(.st-switch) {
            position: relative;
        }

        /* Visual stays compact; the touch target reaches 44px on mobile. */
        .row :global(.st-switch::before) {
            content: '';
            position: absolute;
            inset: -9px 0;
        }

        .row :global(.st-thumb) {
            width: 24px;
            height: 24px;
        }

        .dot {
            width: 44px;
            height: 44px;
        }

        .dot span {
            width: 26px;
            height: 26px;
        }

        .row:has(.dots) {
            flex-wrap: wrap;
        }

        .dots {
            justify-content: flex-start;
            /* 44px target, 26px swatch: pull the visible circle back onto the text edge. */
            margin-left: -9px;
        }
    }
</style>
