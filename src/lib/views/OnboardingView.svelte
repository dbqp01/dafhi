<script lang="ts">
    import { Select, Slider, Switch } from 'bits-ui';
    import { onDestroy, onMount, tick } from 'svelte';
    import {
        ArrowLeft,
        ArrowRight,
        Check,
        ChevronDown,
        Folder,
        FolderPlus,
        LoaderCircle,
        Minus,
        Plus,
        QrCode,
        Repeat,
        Shuffle,
        SkipBack,
        SkipForward,
        Smartphone,
        Square,
        UserRound,
        Volume2,
        X,
    } from 'lucide-svelte';
    import {
        closeWindow,
        isTauriRuntime,
        listOutputDevicesCmd,
        minimizeWindow,
        pickFolder,
        toggleMaximizeWindow,
    } from '../api';
    import BrandMark from '../components/BrandMark.svelte';
    import CoverArt from '../components/CoverArt.svelte';
    import FolderPickerModal from '../components/FolderPickerModal.svelte';
    import PlayGlyph from '../components/PlayGlyph.svelte';
    import PlayingBars from '../components/PlayingBars.svelte';
    import SyncedLyrics from '../components/SyncedLyrics.svelte';
    import { isAndroidUA } from '../mobile';
    import { sanitizeQrSvg } from '../qr';
    import { appStore } from '../stores/app.svelte';
    import type { BloomIntensity, LocalSyncPlan, LyricsResult, LyricWord, ReplayGainMode } from '../types';

    const LAST_STEP = 5;
    const ONBOARDING_VERSION = 1;
    const DEMO_CYCLE_MS = 9_400;

    const themeItems: { value: 'dark' | 'light' | 'system'; label: string }[] = [
        { value: 'dark', label: 'Oscuro' },
        { value: 'light', label: 'Claro' },
        { value: 'system', label: 'Sistema' },
    ];

    const accentSwatches = [
        { hex: '#ededed', name: 'Neutro' },
        { hex: '#6260e3', name: 'Índigo' },
        { hex: '#f0266f', name: 'Magenta' },
        { hex: '#f5004a', name: 'Crimson' },
        { hex: '#f78f1e', name: 'Ámbar' },
        { hex: '#10b981', name: 'Jade' },
        { hex: '#3fdcdd', name: 'Cian' },
        { hex: '#88c0d0', name: 'Ártico' },
    ];

    const extraAccents = [
        { hex: '#a682ff', name: 'Lavanda' },
        { hex: '#f26a4b', name: 'Coral' },
        { hex: '#e0869a', name: 'Rosé' },
        { hex: '#facc15', name: 'Mostaza' },
        { hex: '#0ea5e9', name: 'Cielo' },
        { hex: '#7c3aed', name: 'Violeta' },
        { hex: '#14b8a6', name: 'Turquesa' },
        { hex: '#fb7185', name: 'Rubí' },
    ];

    const fallbackSwatches = [
        { hex: '#8a8a8a', name: 'Gris' },
        { hex: '#b6b6b6', name: 'Plata' },
        { hex: '#ededed', name: 'Marfil' },
        { hex: '#6260e3', name: 'Índigo' },
        { hex: '#10b981', name: 'Jade' },
        { hex: '#3fdcdd', name: 'Cian' },
    ];

    type XpTab = LocalSyncPlan | 'integrations';

    const xpTabs: { id: XpTab; label: string }[] = [
        { id: 'lite', label: 'Lite' },
        { id: 'basic', label: 'Turbo' },
        { id: 'medium', label: 'Studio' },
        { id: 'auto', label: 'Smart' },
        { id: 'integrations', label: 'Integraciones' },
    ];

    const xpCopy: Record<LocalSyncPlan, { badge: string; text: string }> = {
        lite: {
            badge: 'Línea a línea',
            text: 'Toma la letra que ya tienes y pone cada línea en su minuto.',
        },
        basic: {
            badge: 'Palabra por palabra',
            text: 'Escucha la mezcla, escribe la letra y ancla cada palabra.',
        },
        medium: {
            badge: 'Palabra por palabra',
            text: 'Se concentra en la voz, escribe la letra y ajusta cada palabra.',
        },
        auto: {
            badge: 'Automático',
            text: 'Empieza en Turbo y sube a Studio solo cuando la canción lo pide.',
        },
    };

    const DISCORD_PATH =
        'M20.317 4.3698a19.7913 19.7913 0 00-4.8851-1.5152.0741.0741 0 00-.0785.0371c-.211.3753-.4447.8648-.6083 1.2495-1.8447-.2762-3.68-.2762-5.4868 0-.1636-.3933-.4058-.8742-.6177-1.2495a.077.077 0 00-.0785-.037 19.7363 19.7363 0 00-4.8852 1.515.0699.0699 0 00-.0321.0277C.5334 9.0458-.319 13.5799.0992 18.0578a.0824.0824 0 00.0312.0561c2.0528 1.5076 4.0413 2.4228 5.9929 3.0294a.0777.0777 0 00.0842-.0276c.4616-.6304.8731-1.2952 1.226-1.9942a.076.076 0 00-.0416-.1057c-.6528-.2476-1.2743-.5495-1.8722-.8923a.077.077 0 01-.0076-.1277c.1258-.0943.2517-.1923.3718-.2914a.0743.0743 0 01.0776-.0105c3.9278 1.7933 8.18 1.7933 12.0614 0a.0739.0739 0 01.0785.0095c.1202.099.246.1981.3728.2924a.077.077 0 01-.0066.1276 12.2986 12.2986 0 01-1.873.8914.0766.0766 0 00-.0407.1067c.3604.698.7719 1.3628 1.225 1.9932a.076.076 0 00.0842.0286c1.961-.6067 3.9495-1.5219 6.0023-3.0294a.077.077 0 00.0313-.0552c.5004-5.177-.8382-9.6739-3.5485-13.6604a.061.061 0 00-.0312-.0286zM8.02 15.3312c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9555-2.4189 2.157-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.9555 2.4189-2.1569 2.4189zm7.9748 0c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9554-2.4189 2.1569-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.946 2.4189-2.1568 2.4189Z';

    const METER_HEIGHTS = [
        22, 38, 30, 54, 44, 68, 52, 36, 60, 78, 48, 32, 56, 72, 42, 28, 50, 64, 38, 24, 44, 58, 34,
        26, 48, 40,
    ];

    const bloomItems: { value: BloomIntensity; label: string }[] = [
        { value: 'off', label: 'Apagado' },
        { value: 'subtle', label: 'Sutil' },
        { value: 'intense', label: 'Intenso' },
    ];

    const replayGainItems: { value: ReplayGainMode; label: string }[] = [
        { value: 'off', label: 'Desactivado' },
        { value: 'track', label: 'Por canción' },
        { value: 'album', label: 'Por álbum' },
    ];

    const engines: { id: LocalSyncPlan; name: string; purpose: string; specs: string }[] = [
        {
            id: 'lite',
            name: 'Lite',
            purpose: 'Móvil o CPU modesta: alinea una letra que ya existe.',
            specs: 'wav2vec2 int8, ~380 MB',
        },
        {
            id: 'basic',
            name: 'Turbo',
            purpose: 'Escritorio, GPU opcional: escribe la letra y la alinea.',
            specs: 'Whisper turbo q8 + wav2vec2, ~1.1 GB',
        },
        {
            id: 'medium',
            name: 'Studio',
            purpose: 'Escritorio potente: máxima precisión al escribir desde el audio.',
            specs: 'Whisper large-v3 f16 + wav2vec2, NVIDIA 5 GB, ~3.4 GB',
        },
        {
            id: 'auto',
            name: 'Smart',
            purpose: 'Automático: alinea si hay letra y usa Whisper si falta.',
            specs: 'Lite, Turbo o Studio si hace falta',
        },
    ];

    const demoLines = [
        { start: 0, duration: 2_300, text: 'Nel mezzo del cammin di nostra vita' },
        { start: 2_700, duration: 2_500, text: 'mi ritrovai per una selva oscura' },
        { start: 5_600, duration: 2_200, text: 'ché la diritta via era smarrita' },
    ];

    function timedWords(startMs: number, durationMs: number, text: string): LyricWord[] {
        const tokens = text.split(/\s+/);
        const weights = tokens.map((token) => Math.max(1, [...token].length));
        const total = weights.reduce((sum, weight) => sum + weight, 0);
        let cumulative = 0;
        return tokens.map((token, index) => {
            const from = startMs + Math.round((durationMs * cumulative) / total);
            cumulative += weights[index];
            const to = startMs + Math.round((durationMs * cumulative) / total);
            return { timeMs: from, endMs: to, text: token };
        });
    }

    const DEMO_LYRICS: LyricsResult = {
        source: 'lrc',
        text: demoLines.map((line) => line.text).join('\n'),
        isSynced: true,
        hasWordTiming: true,
        savedLrcPath: null,
        lines: demoLines.map((line) => ({
            timeMs: line.start,
            text: line.text,
            words: timedWords(line.start, line.duration, line.text),
        })),
    };

    // Lite aligns existing line timings; one span per line keeps the preview honest.
    const DEMO_LINE_LEVEL_LYRICS: LyricsResult = {
        ...DEMO_LYRICS,
        hasWordTiming: false,
        lines: demoLines.map((line) => ({
            timeMs: line.start,
            text: line.text,
            words: [
                {
                    timeMs: line.start,
                    endMs: line.start + line.duration,
                    // Per-char spans collapse plain spaces; NBSP keeps the line readable.
                    text: line.text.replaceAll(' ', ' '),
                },
            ],
        })),
    };

    const showWindowControls = isTauriRuntime() && !isAndroidUA;

    let step = $state(0);
    let direction = $state<'fwd' | 'back'>('fwd');
    let editingFromSummary = $state(false);
    let pickerOpen = $state(false);
    let headingEl = $state<HTMLHeadingElement | null>(null);
    let outputDevices = $state<string[]>([]);
    let crossfadeDraft = $state(appStore.crossfadeSeconds);
    let demoPositionMs = $state(0);
    let demoOffsetMs = 0;
    let demoAnchorMs = 0;
    let moreColorsOpen = $state(false);
    // The explainer starts on the engine the user already has selected.
    let xpTab = $state<XpTab>(appStore.settings.localSyncPlan);

    $effect(() => {
        crossfadeDraft = appStore.crossfadeSeconds;
    });

    $effect(() => {
        if (step !== 4) return;
        // Restart the karaoke demo when the engine tab changes.
        void xpTab;
        demoOffsetMs = 0;
        demoAnchorMs = performance.now();
        demoPositionMs = 0;
        const timer = setInterval(() => {
            demoPositionMs = (demoOffsetMs + performance.now() - demoAnchorMs) % DEMO_CYCLE_MS;
        }, 50);
        return () => clearInterval(timer);
    });

    let themeLabel = $derived(
        themeItems.find((item) => item.value === appStore.settings.theme)?.label ?? 'Oscuro',
    );
    let accentName = $derived(
        [...accentSwatches, ...extraAccents].find(
            (swatch) => swatch.hex === appStore.settings.accentColor.toLowerCase(),
        )?.name ?? appStore.settings.accentColor.toUpperCase(),
    );
    let replayGainLabel = $derived(
        replayGainItems.find((item) => item.value === (appStore.settings.replayGainMode ?? 'off'))
            ?.label ?? 'Desactivado',
    );
    let planName = $derived(
        engines.find((engine) => engine.id === appStore.settings.localSyncPlan)?.name ?? 'Lite',
    );
    let outputDeviceLabel = $derived(
        appStore.settings.outputDevice || 'Predeterminado del sistema',
    );
    let mediumReady = $derived(appStore.localAlignStatus?.mediumSupported ?? false);
    let alignmentSupported = $derived(appStore.localAlignStatus?.supported ?? true);
    let demoLyrics = $derived(xpTab === 'lite' ? DEMO_LINE_LEVEL_LYRICS : DEMO_LYRICS);

    let activeThemeIndex = $derived(
        Math.max(
            0,
            themeItems.findIndex((item) => item.value === appStore.settings.theme),
        ),
    );
    let activeBloomIndex = $derived(
        Math.max(
            0,
            bloomItems.findIndex(
                (item) => item.value === (appStore.settings.bloomIntensity ?? 'intense'),
            ),
        ),
    );
    let activeGainIndex = $derived(
        Math.max(
            0,
            replayGainItems.findIndex(
                (item) => item.value === (appStore.settings.replayGainMode ?? 'off'),
            ),
        ),
    );
    let activeSwatchIndex = $derived(
        Math.max(
            0,
            accentSwatches.findIndex(
                (swatch) => swatch.hex === appStore.settings.accentColor.toLowerCase(),
            ),
        ),
    );
    let activePlanIndex = $derived(
        Math.max(
            0,
            engines.findIndex((engine) => engine.id === appStore.settings.localSyncPlan),
        ),
    );
    const planEnabled = (index: number) =>
        alignmentSupported && !(engines[index]?.id === 'medium' && !mediumReady);
    // A stale Studio plan can be checked while disabled; move the roving stop to an enabled engine.
    let planTabStopIndex = $derived(
        planEnabled(activePlanIndex)
            ? activePlanIndex
            : engines.findIndex((_, index) => planEnabled(index)),
    );

    let activeFallbackIndex = $derived(
        Math.max(
            0,
            fallbackSwatches.findIndex(
                (swatch) => swatch.hex === appStore.settings.fallbackAccentColor.toLowerCase(),
            ),
        ),
    );
    let activeXpIndex = $derived(xpTabs.findIndex((tab) => tab.id === xpTab));
    const xpTabEnabled = (id: XpTab) =>
        id === 'integrations' ||
        planEnabled(engines.findIndex((engine) => engine.id === id));
    let xpCopyActive = $derived(xpTab === 'integrations' ? null : xpCopy[xpTab]);
    let xpEngineName = $derived(
        xpTab === 'integrations'
            ? ''
            : (engines.find((engine) => engine.id === xpTab)?.name ?? ''),
    );

    // The demo track "plays" on the steps that preview it, so the brand's vinyl spins there.
    let logoLive = $derived(step === 0 || step === 1 || step === 4 || step === LAST_STEP);
    let logoLevel = $derived(
        logoLive
            ? step === 4
                ? 0.3 + 0.35 * Math.abs(Math.sin(demoPositionMs / 520))
                : 0.3
            : 0,
    );
    let safeQrSvg = $derived(sanitizeQrSvg(appStore.syncServer.qrSvg));

    let outputDeviceItems = $derived(
        Array.from(
            new Set([
                ...(appStore.settings.outputDevice ? [appStore.settings.outputDevice] : []),
                ...outputDevices,
            ]),
        ).map((name) => ({ value: name, label: name })),
    );

    let showcaseTrack = $derived(appStore.playback.currentTrack ?? appStore.tracks[0] ?? null);
    let showcaseArtworkId = $derived(
        showcaseTrack?.artworkId ?? appStore.albums[0]?.artworkId ?? null,
    );
    let showcaseTitle = $derived(showcaseTrack?.title || 'Ámbar');
    let showcaseArtist = $derived(showcaseTrack?.artists.join(', ') || 'Lena Ríos');
    let welcomeFan = $derived.by(() => {
        const sides = appStore.albums
            .map((album) => album.artworkId)
            .filter((id): id is string => Boolean(id) && id !== showcaseArtworkId)
            .slice(0, 2);
        return [sides[0] ?? null, showcaseArtworkId, sides[1] ?? null];
    });

    let stepLabel = $derived(step === 0 ? 'Bienvenida' : `Paso ${step} de 5`);
    let footerMeta = $derived(
        step === LAST_STEP ? 'Puedes cambiar todo desde Ajustes' : '5 pasos, alrededor de 2 minutos',
    );

    let summaryRows = $derived([
        {
            id: 'appearance',
            term: 'Apariencia',
            value: `${themeLabel}, ${accentName}`,
            step: 1,
        },
        {
            id: 'library',
            term: 'Biblioteca',
            value:
                appStore.folders.length === 0
                    ? 'Sin carpetas'
                    : `${appStore.tracks.length} pistas, ${appStore.albums.length} álbumes`,
            step: 2,
        },
        {
            id: 'audio',
            term: 'Audio',
            value: `${appStore.crossfadeSeconds === 0 ? 'Sin fundido' : `Fundido ${appStore.crossfadeSeconds} s`}, ${appStore.settings.gaplessPlayback ? 'Sin pausas' : 'Con pausas'}`,
            step: 3,
        },
        {
            id: 'lyrics',
            term: 'Letras',
            value: `${appStore.settings.downloadLyricsOnline ? 'Online' : 'Solo locales'}, ${appStore.settings.saveLyricsToLrc ? '.lrc' : 'Sin .lrc'}, ${planName}${appStore.settings.enableDiscordRichPresence && !isAndroidUA ? ', Discord' : ''}`,
            step: 4,
        },
    ]);

    async function go(target: number) {
        const nextStep = Math.max(0, Math.min(LAST_STEP, target));
        if (nextStep === step) return;
        direction = nextStep > step ? 'fwd' : 'back';
        step = nextStep;
        await tick();
        headingEl?.focus();
    }

    function next() {
        if (step === LAST_STEP) {
            void finish();
            return;
        }
        if (editingFromSummary) {
            editingFromSummary = false;
            void go(LAST_STEP);
            return;
        }
        void go(step + 1);
    }

    function editStep(target: number) {
        editingFromSummary = true;
        void go(target);
    }

    async function finish() {
        await appStore.updateSettings({ onboardingVersion: ONBOARDING_VERSION });
    }

    function back() {
        // Cancel a summary edit by returning to the summary, not by walking the whole tour.
        if (editingFromSummary) {
            editingFromSummary = false;
            void go(LAST_STEP);
            return;
        }
        if (step > 0) void go(step - 1);
        else void finish();
    }

    const viewBack = (): boolean => {
        if (pickerOpen) {
            pickerOpen = false;
            return true;
        }
        back();
        return true;
    };
    appStore.registerViewBack(viewBack);

    function handleKeydown(e: KeyboardEvent) {
        if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
        // The folder picker owns its keys while it is open.
        if (pickerOpen) return;
        const target = e.target instanceof HTMLElement ? e.target : null;
        if (
            target?.closest(
                'button, input, select, textarea, [role="radio"], [role="slider"], [role="switch"]',
            )
        ) {
            return;
        }
        if (e.key === 'ArrowRight') {
            e.preventDefault();
            next();
        } else if (e.key === 'ArrowLeft') {
            e.preventDefault();
            back();
        } else if (e.key === 'Enter') {
            e.preventDefault();
            next();
        }
    }

    function handleRadioKeydown(
        e: KeyboardEvent,
        count: number,
        currentIndex: number,
        selectAt: (index: number) => void,
    ) {
        const group = (e.currentTarget as HTMLElement).closest('[role="radiogroup"]');
        const radios = Array.from(
            group?.querySelectorAll<HTMLButtonElement>('[role="radio"]') ?? [],
        );
        const enabled = (index: number) => !!radios[index] && !radios[index].disabled;
        const dir =
            e.key === 'ArrowRight' || e.key === 'ArrowDown'
                ? 1
                : e.key === 'ArrowLeft' || e.key === 'ArrowUp'
                  ? -1
                  : 0;
        let nextIndex = -1;
        if (dir !== 0) {
            // Skip disabled engines (Studio without a GPU) instead of stopping on them.
            for (let step = 1; step <= count; step++) {
                const index = (currentIndex + dir * step + count) % count;
                if (enabled(index)) {
                    nextIndex = index;
                    break;
                }
            }
        } else if (e.key === 'Home' || e.key === 'End') {
            const order = [...Array(count).keys()];
            if (e.key === 'End') order.reverse();
            nextIndex = order.find(enabled) ?? -1;
        }
        if (nextIndex < 0) return;
        e.preventDefault();
        selectAt(nextIndex);
        radios[nextIndex]?.focus();
    }

    async function selectPlan(id: LocalSyncPlan) {
        // The explainer follows whichever engine is selected, even when it is already active.
        xpTab = id;
        if (id === appStore.settings.localSyncPlan || !alignmentSupported) return;
        if (id === 'medium' && !mediumReady) return;
        await appStore.updateSettings({ localSyncPlan: id });
        void appStore.refreshLocalAlignStatus();
    }

    // A color is an explicit override: picking one stops the cover from owning the accent.
    // The palette stays open so colors can be auditioned without reopening it.
    function pickAccent(hex: string) {
        void appStore.updateSettings({ accentColor: hex, followAlbumCoverColor: false });
    }

    function applyCustomAccent(hex: string) {
        void appStore.updateSettings({ accentColor: hex, followAlbumCoverColor: false });
    }

    function pickFallback(hex: string) {
        void appStore.updateSettings({ fallbackAccentColor: hex });
    }

    function openXpTab(id: XpTab) {
        xpTab = id;
        if (id === 'integrations') return;
        const index = engines.findIndex((engine) => engine.id === id);
        // Locked Studio can still be explained; only an available engine becomes the plan.
        if (index >= 0 && planEnabled(index)) void selectPlan(id);
    }

    function handleTabKeydown(e: KeyboardEvent, index: number) {
        const dir =
            e.key === 'ArrowRight' || e.key === 'ArrowDown'
                ? 1
                : e.key === 'ArrowLeft' || e.key === 'ArrowUp'
                  ? -1
                  : 0;
        let target = -1;
        if (dir !== 0) target = (index + dir + xpTabs.length) % xpTabs.length;
        else if (e.key === 'Home') target = 0;
        else if (e.key === 'End') target = xpTabs.length - 1;
        if (target < 0) return;
        e.preventDefault();
        openXpTab(xpTabs[target].id);
        const tabs = (e.currentTarget as HTMLElement)
            .closest('[role="tablist"]')
            ?.querySelectorAll<HTMLButtonElement>('[role="tab"]');
        tabs?.[target]?.focus();
    }

    async function startSyncServer() {
        if (!isTauriRuntime() || appStore.syncServerBusy) return;
        await appStore.toggleLanSyncServer(appStore.syncServer.profile);
    }

    async function browseFolder() {
        const picked = await pickFolder();
        if (picked.useModal) {
            pickerOpen = true;
            return;
        }
        if (picked.path) await appStore.addMusicFolder(picked.path);
    }

    function seekDemo(positionMs: number) {
        demoOffsetMs = Math.max(0, Math.min(DEMO_CYCLE_MS - 1, positionMs));
        demoAnchorMs = performance.now();
        demoPositionMs = demoOffsetMs;
    }

    onMount(() => {
        void tick().then(() => headingEl?.focus());
        if (isTauriRuntime() && !isAndroidUA) {
            void listOutputDevicesCmd()
                .then((devices) => (outputDevices = devices))
                .catch(() => {});
            void appStore.refreshLanSyncStatus();
        }
    });

    onDestroy(() => {
        appStore.clearViewBack(viewBack);
    });
</script>

{#snippet toggle(checked: boolean, label: string, onChange: (value: boolean) => void)}
    <Switch.Root class="ob-switch" {checked} aria-label={label} onCheckedChange={onChange}>
        <Switch.Thumb class="ob-switch-thumb" />
    </Switch.Root>
{/snippet}

{#snippet picker(
    value: string,
    items: { value: string; label: string }[],
    current: string,
    label: string,
    onChange: (value: string) => void,
)}
    <Select.Root type="single" {value} {items} onValueChange={onChange}>
        <Select.Trigger class="ob-select" aria-label={label}>
            <span class="truncate">{current}</span>
            <ChevronDown size={14} />
        </Select.Trigger>
        <Select.Portal>
            <Select.Content class="ciacco-menu-content ob-select-menu" sideOffset={4} align="end">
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

<svelte:window onkeydown={handleKeydown} />

<section class="ob" aria-label="Recorrido de inicio">
    <div
        class="ob-ambient"
        class:subtle={(appStore.settings.bloomIntensity ?? 'intense') === 'subtle'}
        class:off={(appStore.settings.bloomIntensity ?? 'intense') === 'off'}
        aria-hidden="true"
    ></div>

    <header class="ob-chrome" data-tauri-drag-region="deep">
        <div class="ob-brand" role="img" aria-label="Ciacco">
            <BrandMark size={26} live={logoLive} level={logoLevel} />
            <span class="ob-brand-word" aria-hidden="true">iacco</span>
        </div>

        <div class="ob-progress-wrap">
            <div
                class="ob-progress"
                role="progressbar"
                aria-label="Progreso del recorrido"
                aria-valuemin={0}
                aria-valuemax={5}
                aria-valuenow={step}
            >
                {#each [0, 1, 2, 3, 4] as index (index)}
                    <span class="ob-progress-seg" class:on={index < step}><span></span></span>
                {/each}
            </div>
            <span class="ob-step-count">{stepLabel}</span>
        </div>

        {#if step < LAST_STEP}
            <button type="button" class="ob-skip" onclick={() => void finish()}>Saltar</button>
        {:else}
            <span class="ob-skip-spacer" aria-hidden="true"></span>
        {/if}

        {#if showWindowControls}
            <div class="ob-window-controls">
                <button
                    type="button"
                    class="ob-win-btn"
                    aria-label="Minimizar"
                    onclick={() => void minimizeWindow()}
                >
                    <Minus size={14} />
                </button>
                <button
                    type="button"
                    class="ob-win-btn"
                    aria-label="Maximizar"
                    onclick={() => void toggleMaximizeWindow()}
                >
                    <Square size={11} />
                </button>
                <button
                    type="button"
                    class="ob-win-btn close"
                    aria-label="Cerrar"
                    onclick={() => void closeWindow()}
                >
                    <X size={14} />
                </button>
            </div>
        {/if}
    </header>

    <main class="ob-main">
        {#key step}
            <div class="ob-step" class:back={direction === 'back'}>
                {#if step === 0}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Primera vez</p>
                        <h1 class="ob-title hero" bind:this={headingEl} tabindex="-1">
                            Tu música, a tu manera.
                        </h1>
                        <p class="ob-lede">
                            Ciacco lee tu biblioteca tal como está: etiquetas, carátulas y letras.
                            Configura lo esencial en unos minutos y empieza a escuchar.
                        </p>
                        <p class="ob-note">
                            5 pasos, unos 2 minutos. Puedes saltarlo cuando quieras.
                        </p>
                    </div>

                    <div class="ob-stage ob-welcome-stage" aria-hidden="true">
                        <div class="ob-wl">
                            <div class="ob-wl-field">
                                <span class="ob-wl-bloom"></span>
                                <div class="ob-fan">
                                    {#each welcomeFan as artId, index (index)}
                                        <div class="ob-fan-card fan-{index}">
                                            <div class="ob-wl-move">
                                                <div class="ob-wl-drop">
                                                    <div class="ob-fan-inner">
                                                        {#if artId}
                                                            <CoverArt
                                                                artworkId={artId}
                                                                alt=""
                                                                rounded="none"
                                                            />
                                                        {:else}
                                                            <div class="ob-demo-cover tone-{index}">
                                                                <BrandMark size={44} />
                                                            </div>
                                                        {/if}
                                                    </div>
                                                    {#if index === 1}
                                                        <span class="ob-wl-frame"></span>
                                                    {/if}
                                                </div>
                                            </div>
                                        </div>
                                    {/each}
                                </div>
                            </div>

                            <span class="ob-wl-lyric">Nel mezzo del cammin di nostra vita</span>

                            <div class="ob-wl-row">
                                {#if showcaseArtworkId}
                                    <CoverArt
                                        artworkId={showcaseArtworkId}
                                        size={28}
                                        rounded="sm"
                                    />
                                {:else}
                                    <div class="ob-demo-cover small tone-0">
                                        <BrandMark size={16} />
                                    </div>
                                {/if}
                                <span class="ob-now-copy">
                                    <span class="ob-now-title">{showcaseTitle}</span>
                                    <span class="ob-now-artist">{showcaseArtist}</span>
                                </span>
                                <span class="ob-wl-play">
                                    <span class="ob-wl-play-fill">
                                        <PlayGlyph playing={true} size={11} />
                                    </span>
                                </span>
                            </div>
                        </div>
                    </div>
                {:else if step === 1}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Apariencia</p>
                        <h1 class="ob-title" bind:this={headingEl} tabindex="-1">Hazla tuya.</h1>
                        <p class="ob-lede">
                            El tema y el acento tiñen toda la app. La luz de fondo respira con la
                            carátula que suena.
                        </p>

                        <div class="ob-group">
                            <span class="ob-label">Tema</span>
                            <div class="ob-segmented" role="radiogroup" aria-label="Tema">
                                {#each themeItems as item, index (item.value)}
                                    {@const on = appStore.settings.theme === item.value}
                                    <button
                                        type="button"
                                        role="radio"
                                        aria-checked={on}
                                        tabindex={index === activeThemeIndex ? 0 : -1}
                                        class:on
                                        onclick={() =>
                                            void appStore.updateSettings({ theme: item.value })}
                                        onkeydown={(e) =>
                                            handleRadioKeydown(
                                                e,
                                                themeItems.length,
                                                index,
                                                (idx) =>
                                                    void appStore.updateSettings({
                                                        theme: themeItems[idx].value,
                                                    }),
                                            )}
                                    >
                                        {item.label}
                                    </button>
                                {/each}
                            </div>
                        </div>

                        <div class="ob-group">
                            <div class="ob-label-line">
                                <span class="ob-label">Acento</span>
                                <span class="ob-value tabular-num"
                                    >{accentName}, {appStore.settings.accentColor.toUpperCase()}</span
                                >
                            </div>
                            <div class="ob-dots" role="radiogroup" aria-label="Color de acento">
                                {#each accentSwatches as swatch, index (swatch.hex)}
                                    {@const on =
                                        appStore.settings.accentColor.toLowerCase() === swatch.hex}
                                    <button
                                        type="button"
                                        class="ob-dot"
                                        class:on
                                        role="radio"
                                        aria-checked={on}
                                        tabindex={index === activeSwatchIndex ? 0 : -1}
                                        aria-label={`Color ${swatch.name}`}
                                        title={swatch.name}
                                        onclick={() => pickAccent(swatch.hex)}
                                        onkeydown={(e) =>
                                            handleRadioKeydown(
                                                e,
                                                accentSwatches.length,
                                                index,
                                                (idx) => pickAccent(accentSwatches[idx].hex),
                                            )}
                                    >
                                        <span style:background={swatch.hex}></span>
                                    </button>
                                {/each}
                                <button
                                    type="button"
                                    class="ob-dot ob-dot-more"
                                    class:open={moreColorsOpen}
                                    aria-label={moreColorsOpen ? 'Menos colores' : 'Más colores'}
                                    aria-expanded={moreColorsOpen}
                                    title={moreColorsOpen ? 'Menos colores' : 'Más colores'}
                                    onclick={() => (moreColorsOpen = !moreColorsOpen)}
                                >
                                    <Plus size={15} />
                                </button>
                                {#if moreColorsOpen}
                                    <div class="ob-color-panel">
                                        <span class="ob-color-title">Más colores</span>
                                        <div class="ob-color-grid">
                                            {#each extraAccents as swatch, index (swatch.hex)}
                                                <button
                                                    type="button"
                                                    class="ob-dot ob-dot-sm"
                                                    class:on={appStore.settings.accentColor.toLowerCase() ===
                                                        swatch.hex}
                                                    style:--i={index}
                                                    aria-label={`Color ${swatch.name}`}
                                                    title={swatch.name}
                                                    onclick={() => pickAccent(swatch.hex)}
                                                >
                                                    <span style:background={swatch.hex}></span>
                                                </button>
                                            {/each}
                                        </div>
                                        <label class="ob-color-custom">
                                            <span class="ob-color-rainbow" aria-hidden="true"></span>
                                            <span class="ob-color-custom-copy">
                                                <span>Color personalizado</span>
                                                <span class="ob-color-hex tabular-num"
                                                    >{appStore.settings.accentColor.toUpperCase()}</span
                                                >
                                            </span>
                                            <span
                                                class="ob-color-chip"
                                                style:background={appStore.settings.accentColor}
                                            ></span>
                                            <input
                                                type="color"
                                                value={appStore.settings.accentColor}
                                                aria-label="Elegir un color personalizado"
                                                onchange={(e) =>
                                                    applyCustomAccent(
                                                        (e.currentTarget as HTMLInputElement).value,
                                                    )}
                                            />
                                        </label>
                                    </div>
                                {/if}
                            </div>
                        </div>

                        <div class="ob-switch-row">
                            <span class="ob-switch-copy">
                                <span class="ob-switch-title">Seguir la carátula</span>
                                <span class="ob-hint">El acento cambia con cada disco.</span>
                            </span>
                            {@render toggle(
                                appStore.settings.followAlbumCoverColor,
                                'Seguir el color de la carátula',
                                (value) =>
                                    void appStore.updateSettings({
                                        followAlbumCoverColor: value,
                                    }),
                            )}
                        </div>

                        {#if appStore.settings.followAlbumCoverColor}
                            <div class="ob-fallback">
                                <div class="ob-label-line">
                                    <span class="ob-label">Respaldo</span>
                                    <span class="ob-hint">Si la carátula no da un color.</span>
                                </div>
                                <div
                                    class="ob-dots"
                                    role="radiogroup"
                                    aria-label="Color de respaldo"
                                >
                                    {#each fallbackSwatches as swatch, index (swatch.hex)}
                                        {@const on =
                                            appStore.settings.fallbackAccentColor.toLowerCase() ===
                                            swatch.hex}
                                        <button
                                            type="button"
                                            class="ob-dot ob-dot-sm"
                                            class:on
                                            role="radio"
                                            aria-checked={on}
                                            tabindex={index === activeFallbackIndex ? 0 : -1}
                                            aria-label={`Color de respaldo ${swatch.name}`}
                                            title={swatch.name}
                                            onclick={() => pickFallback(swatch.hex)}
                                            onkeydown={(e) =>
                                                handleRadioKeydown(
                                                    e,
                                                    fallbackSwatches.length,
                                                    index,
                                                    (idx) =>
                                                        pickFallback(
                                                            fallbackSwatches[idx].hex,
                                                        ),
                                                )}
                                        >
                                            <span style:background={swatch.hex}></span>
                                        </button>
                                    {/each}
                                </div>
                            </div>
                        {/if}

                        <div class="ob-group compact">
                            <span class="ob-label">Brillo ambiental</span>
                            <div class="ob-segmented" role="radiogroup" aria-label="Brillo ambiental">
                                {#each bloomItems as item, index (item.value)}
                                    {@const on =
                                        (appStore.settings.bloomIntensity ?? 'intense') ===
                                        item.value}
                                    <button
                                        type="button"
                                        role="radio"
                                        aria-checked={on}
                                        tabindex={index === activeBloomIndex ? 0 : -1}
                                        class:on
                                        onclick={() =>
                                            void appStore.updateSettings({
                                                bloomIntensity: item.value,
                                            })}
                                        onkeydown={(e) =>
                                            handleRadioKeydown(
                                                e,
                                                bloomItems.length,
                                                index,
                                                (idx) =>
                                                    void appStore.updateSettings({
                                                        bloomIntensity: bloomItems[idx].value,
                                                    }),
                                            )}
                                    >
                                        {item.label}
                                    </button>
                                {/each}
                            </div>
                        </div>
                    </div>

                    <div class="ob-stage">
                        <div class="ob-preview-wrap">
                            <div class="ob-player-card" aria-hidden="true">
                                <div class="ob-player-head">
                                    {#if showcaseArtworkId}
                                        <CoverArt artworkId={showcaseArtworkId} size={68} rounded="md" />
                                    {:else}
                                        <div class="ob-demo-cover player-cover tone-0">
                                            <BrandMark size={28} />
                                        </div>
                                    {/if}
                                    <span class="ob-player-meta">
                                        <span class="ob-player-title">{showcaseTitle}</span>
                                        <span class="ob-player-artist">{showcaseArtist}</span>
                                    </span>
                                    <PlayingBars />
                                </div>
                                <div class="ob-player-progress"><span></span></div>
                                <div class="ob-player-times"><span>1:42</span><span>3:58</span></div>
                                <div class="ob-player-controls">
                                    <Shuffle size={14} />
                                    <SkipBack size={16} />
                                    <span class="ob-play-big"><PlayGlyph playing={true} size={15} /></span>
                                    <SkipForward size={16} />
                                    <Repeat size={14} />
                                </div>
                            </div>
                            <p class="ob-caption">
                                Vista previa en vivo. El acento se aplica a toda la app.
                            </p>
                        </div>
                    </div>
                {:else if step === 2}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Biblioteca</p>
                        <h1 class="ob-title" bind:this={headingEl} tabindex="-1">
                            Tu música, adentro.
                        </h1>
                        <p class="ob-lede">
                            Elige la carpeta donde vive tu biblioteca. Ciacco lee etiquetas,
                            carátulas y letras sin mover un archivo.
                        </p>

                        <div class="ob-group">
                            <div class="ob-label-line">
                                <span class="ob-label">Carpetas de música</span>
                                <span class="ob-value tabular-num"
                                    >{appStore.folders.length}
                                    {appStore.folders.length === 1 ? 'carpeta' : 'carpetas'}</span
                                >
                            </div>

                            {#each appStore.folders as folder (folder.id)}
                                <div class="ob-folder-row">
                                    <Folder size={15} />
                                    <span class="ob-folder-path truncate" title={folder.path}
                                        >{folder.path}</span
                                    >
                                    <button
                                        type="button"
                                        class="ob-icon"
                                        aria-label={`Quitar ${folder.path}`}
                                        title={appStore.isIndexing
                                            ? 'No se puede quitar mientras se escanea'
                                            : 'Quitar carpeta'}
                                        disabled={appStore.isIndexing}
                                        onclick={() => void appStore.removeMusicFolder(folder.id)}
                                    >
                                        <X size={14} />
                                    </button>
                                </div>
                            {:else}
                                <p class="ob-empty-copy">
                                    Aún no agregaste carpetas. Puedes hacerlo ahora o después.
                                </p>
                            {/each}

                            <button
                                type="button"
                                class="ob-btn ob-btn-secondary"
                                onclick={() => void browseFolder()}
                            >
                                <FolderPlus size={15} />
                                Elegir carpeta
                            </button>
                            {#if appStore.errorMessage}
                                <p class="ob-error" role="alert">{appStore.errorMessage}</p>
                            {/if}
                            <p class="ob-hint">
                                Ciacco lee etiquetas, carátulas y letras sin mover un archivo.
                            </p>
                        </div>
                    </div>

                    <div class="ob-stage">
                        <div class="ob-library-card">
                            <div class="ob-lib-head">
                                <span class="ob-lib-count">
                                    <strong class="tabular-num">{appStore.tracks.length}</strong>
                                    <span>{appStore.tracks.length === 1 ? 'pista' : 'pistas'}</span>
                                </span>
                                <span class="ob-value tabular-num">
                                    {appStore.albums.length} álbumes, {appStore.artists.length}
                                    artistas
                                </span>
                            </div>

                            <div class="ob-grid">
                                {#each appStore.albums.slice(0, 9) as album, index (album.albumKey)}
                                    <div class="ob-grid-tile" style:--i={index} title={album.title}>
                                        <CoverArt
                                            artworkId={album.artworkId}
                                            alt={album.title}
                                            rounded="md"
                                        />
                                    </div>
                                {:else}
                                    {#each [0, 1, 2, 3, 4, 5] as tone, index (tone)}
                                        <div
                                            class="ob-demo-cover grid-tile tone-{tone % 3}"
                                            style:--i={index}
                                            aria-hidden="true"
                                        >
                                            <BrandMark size={26} />
                                        </div>
                                    {/each}
                                {/each}
                            </div>

                            {#if appStore.libraryBusy}
                                <div class="ob-scan" role="status" aria-live="polite">
                                    <div class="ob-scan-line">
                                        <LoaderCircle size={14} class="ob-spin" />
                                        <span>{appStore.statusMessage ?? 'Escaneando la biblioteca…'}</span>
                                    </div>
                                    <div
                                        class="ob-scanbar"
                                        role="progressbar"
                                        aria-label="Escaneando la biblioteca"
                                    >
                                        <span></span>
                                    </div>
                                </div>
                            {:else if appStore.folders.length > 0}
                                <p class="ob-library-note">
                                    {appStore.statusMessage ?? 'Biblioteca lista'}
                                </p>
                            {:else}
                                <p class="ob-library-note">
                                    Las carátulas de tu biblioteca aparecerán aquí.
                                </p>
                            {/if}
                        </div>
                    </div>
                {:else if step === 3}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Audio</p>
                        <h1 class="ob-title" bind:this={headingEl} tabindex="-1">
                            Suena como quieres.
                        </h1>
                        <p class="ob-lede">
                            Elige por dónde sale el sonido y cómo se encadenan las pistas. Puedes
                            afinarlo después con el ecualizador.
                        </p>

                        {#if isTauriRuntime() && !isAndroidUA}
                            <div class="ob-group">
                                <span class="ob-label">Salida de audio</span>
                                {@render picker(
                                    appStore.settings.outputDevice ?? '',
                                    [
                                        { value: '', label: 'Predeterminado del sistema' },
                                        ...outputDeviceItems,
                                    ],
                                    outputDeviceLabel,
                                    'Salida de audio',
                                    (value) =>
                                        void appStore.updateSettings({
                                            outputDevice: value || null,
                                        }),
                                )}
                                <p class="ob-hint">
                                    Si el dispositivo se desconecta, Ciacco usa el predeterminado.
                                </p>
                            </div>
                        {/if}

                        <div class="ob-group">
                            <div class="ob-label-line">
                                <span class="ob-label">Fundido entre canciones</span>
                                <span class="ob-value tabular-num">
                                    {crossfadeDraft === 0 ? 'Desactivado' : `${crossfadeDraft} s`}
                                </span>
                            </div>
                            <Slider.Root
                                type="single"
                                class="ob-slider"
                                min={0}
                                max={10}
                                step={1}
                                value={crossfadeDraft}
                                onValueChange={(value) => (crossfadeDraft = value)}
                                onValueCommit={(value) => void appStore.setCrossfade(value)}
                            >
                                {#snippet children()}
                                    <span class="ob-track"><Slider.Range class="ob-range" /></span>
                                    <Slider.Thumb
                                        index={0}
                                        class="ob-thumb"
                                        aria-label="Duración del fundido"
                                    />
                                {/snippet}
                            </Slider.Root>
                            <p class="ob-hint">0 s desactiva el fundido.</p>
                        </div>

                        <div class="ob-group">
                            <span class="ob-label">Normalizar volumen</span>
                            <div class="ob-segmented" role="radiogroup" aria-label="ReplayGain">
                                {#each replayGainItems as item, index (item.value)}
                                    {@const on =
                                        (appStore.settings.replayGainMode ?? 'off') === item.value}
                                    <button
                                        type="button"
                                        role="radio"
                                        aria-checked={on}
                                        tabindex={index === activeGainIndex ? 0 : -1}
                                        class:on
                                        onclick={() =>
                                            void appStore.updateSettings({
                                                replayGainMode: item.value,
                                            })}
                                        onkeydown={(e) =>
                                            handleRadioKeydown(
                                                e,
                                                replayGainItems.length,
                                                index,
                                                (idx) =>
                                                    void appStore.updateSettings({
                                                        replayGainMode:
                                                            replayGainItems[idx].value,
                                                    }),
                                            )}
                                    >
                                        {item.label}
                                    </button>
                                {/each}
                            </div>
                        </div>

                        <div class="ob-switch-row">
                            <span class="ob-switch-copy">
                                <span class="ob-switch-title">Reproducción sin pausas</span>
                                <span class="ob-hint">
                                    Precarga la siguiente canción de la cola.
                                </span>
                            </span>
                            {@render toggle(
                                appStore.settings.gaplessPlayback,
                                'Reproducción sin pausas',
                                (value) =>
                                    void appStore.updateSettings({ gaplessPlayback: value }),
                            )}
                        </div>
                    </div>

                    <div class="ob-stage">
                        <div class="ob-console-card">
                            <div class="ob-console-head">
                                <span class="ob-console-icon"><Volume2 size={19} /></span>
                                <span class="ob-console-meta">
                                    <span class="ob-label">Salida</span>
                                    <strong>{outputDeviceLabel}</strong>
                                </span>
                                <span class="ob-console-state">Listo</span>
                            </div>

                            <div class="ob-meter" aria-hidden="true">
                                {#each METER_HEIGHTS as height, index (index)}
                                    <span style:height={`${height}%`} style:--i={index}></span>
                                {/each}
                            </div>

                            <div class="ob-console-foot">
                                <span class="ob-console-tag">
                                    {appStore.settings.gaplessPlayback ? 'Sin pausas' : 'Con pausas'}
                                </span>
                                <span class="ob-console-tag">{replayGainLabel}</span>
                                <span class="ob-console-hint">Se aplica al instante</span>
                            </div>

                            <div class="ob-xfade">
                                <div class="ob-xfade-head">
                                    <span>Fundido entre pistas</span>
                                    <strong class="tabular-num">
                                        {crossfadeDraft === 0
                                            ? 'Desactivado'
                                            : `${crossfadeDraft} s`}
                                    </strong>
                                </div>
                                <div
                                    class="ob-xfade-visual"
                                    class:off={crossfadeDraft === 0}
                                    style:--overlap-scale={Math.max(0.12, crossfadeDraft / 10)}
                                    aria-hidden="true"
                                >
                                    <span class="ob-xfade-a"><span>A</span></span>
                                    <span class="ob-xfade-b"><span>B</span></span>
                                    <span class="ob-xfade-window"></span>
                                </div>
                                <p class="ob-xfade-hint">
                                    {crossfadeDraft === 0
                                        ? 'Las pistas se encadenan sin cruce.'
                                        : 'Las pistas se cruzan sin silencio.'}
                                </p>
                            </div>
                        </div>
                        <p class="ob-caption">
                            La salida se aplica al instante. Todo suena desde tu equipo.
                        </p>
                    </div>
                {:else if step === 4}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Letras e integraciones</p>
                        <h1 class="ob-title" bind:this={headingEl} tabindex="-1">
                            Cada palabra a tiempo.
                        </h1>
                        <p class="ob-lede">
                            Busca letras, guárdalas junto a tu música y alinéalas en tu equipo. Sin
                            subir nada a la nube.
                        </p>

                        <div class="ob-switch-group">
                            <div class="ob-switch-row">
                                <span class="ob-switch-copy">
                                    <span class="ob-switch-title">Descargar letras</span>
                                    <span class="ob-hint">Busca las que faltan en LRCLIB.</span>
                                </span>
                                {@render toggle(
                                    appStore.settings.downloadLyricsOnline,
                                    'Descargar letras',
                                    (value) =>
                                        void appStore.updateSettings({
                                            downloadLyricsOnline: value,
                                        }),
                                )}
                            </div>
                            <div class="ob-switch-row">
                                <span class="ob-switch-copy">
                                    <span class="ob-switch-title">Guardar letras como .lrc</span>
                                    <span class="ob-hint">Quedan junto al archivo de audio.</span>
                                </span>
                                {@render toggle(
                                    appStore.settings.saveLyricsToLrc,
                                    'Guardar letras como .lrc',
                                    (value) =>
                                        void appStore.updateSettings({ saveLyricsToLrc: value }),
                                )}
                            </div>
                        </div>

                        <div class="ob-group">
                            <div class="ob-label-line">
                                <span class="ob-label">Alineación local</span>
                                <span class="ob-value">{planName}</span>
                            </div>
                            <div
                                class="ob-plan-list"
                                role="radiogroup"
                                aria-label="Motor de alineación local"
                            >
                                {#each engines as engine, index (engine.id)}
                                    {@const active = appStore.settings.localSyncPlan === engine.id}
                                    {@const locked = engine.id === 'medium' && !mediumReady}
                                    <button
                                        type="button"
                                        class="ob-plan"
                                        class:active
                                        class:locked
                                        role="radio"
                                        aria-checked={active}
                                        tabindex={index === planTabStopIndex ? 0 : -1}
                                        disabled={!alignmentSupported || locked}
                                        onclick={() => void selectPlan(engine.id)}
                                        onkeydown={(e) =>
                                            handleRadioKeydown(
                                                e,
                                                engines.length,
                                                index,
                                                (idx) => void selectPlan(engines[idx].id),
                                            )}
                                    >
                                        <span class="ob-radio" class:checked={active}></span>
                                        <span class="ob-plan-copy">
                                            <span class="ob-plan-name">{engine.name}</span>
                                            <span class="ob-plan-purpose">{engine.purpose}</span>
                                            <span class="ob-plan-specs">{engine.specs}</span>
                                        </span>
                                        <span class="ob-plan-state">
                                            {#if active}
                                                <Check size={13} />
                                                Activo
                                            {:else if locked}
                                                Requiere GPU
                                            {:else}
                                                Usar
                                            {/if}
                                        </span>
                                    </button>
                                {/each}
                            </div>
                            <p class="ob-hint">
                                {alignmentSupported
                                    ? 'El motor local está disponible en Windows y no sube tu audio.'
                                    : 'La alineación local está disponible en Windows.'}
                            </p>
                        </div>

                        <div class="ob-inline">
                            {#if !isAndroidUA}
                                <div class="ob-switch-row">
                                    <span class="ob-switch-copy">
                                        <span class="ob-switch-title">Discord</span>
                                        <span class="ob-hint">Muestra lo que suena en tu perfil.</span>
                                    </span>
                                    {@render toggle(
                                        appStore.settings.enableDiscordRichPresence,
                                        'Discord Rich Presence',
                                        (value) =>
                                            void appStore.updateSettings({
                                                enableDiscordRichPresence: value,
                                            }),
                                    )}
                                </div>
                            {/if}
                            <div class="ob-switch-row">
                                <span class="ob-switch-copy">
                                    <span class="ob-switch-title">Información de artistas</span>
                                    <span class="ob-hint">Biografías y fotos para la vista.</span>
                                </span>
                                {@render toggle(
                                    appStore.settings.downloadArtistInformation,
                                    'Descargar información de artistas',
                                    (value) =>
                                        void appStore.updateSettings({
                                            downloadArtistInformation: value,
                                        }),
                                )}
                            </div>
                        </div>
                    </div>

                    <div class="ob-stage">
                        <div class="ob-xp">
                            <div
                                class="ob-xp-tabs"
                                role="tablist"
                                aria-label="Motores e integraciones"
                            >
                                {#each xpTabs as tab, index (tab.id)}
                                    <button
                                        type="button"
                                        id={`ob-xp-tab-${tab.id}`}
                                        role="tab"
                                        class="ob-xp-tab"
                                        class:on={xpTab === tab.id}
                                        aria-selected={xpTab === tab.id}
                                        aria-controls="ob-xp-panel"
                                        tabindex={index === activeXpIndex ? 0 : -1}
                                        onclick={() => openXpTab(tab.id)}
                                        onkeydown={(e) => handleTabKeydown(e, index)}
                                    >
                                        {tab.label}
                                        {#if tab.id === 'medium' && !mediumReady}
                                            <span class="ob-xp-lock" aria-hidden="true">GPU</span>
                                        {/if}
                                    </button>
                                {/each}
                            </div>

                            <div
                                class="ob-xp-card"
                                id="ob-xp-panel"
                                role="tabpanel"
                                aria-labelledby={`ob-xp-tab-${xpTab}`}
                            >
                                {#if xpTab === 'integrations'}
                                    <div class="ob-xp-int">
                                        {#if !isAndroidUA}
                                            <div class="ob-int-row">
                                                <span class="ob-int-icon discord">
                                                    <svg
                                                        viewBox="0 0 24 24"
                                                        fill="currentColor"
                                                        aria-hidden="true"
                                                    >
                                                        <path d={DISCORD_PATH} />
                                                    </svg>
                                                </span>
                                                <span class="ob-int-copy">
                                                    <span class="ob-int-title">Discord</span>
                                                    <span class="ob-int-text"
                                                        >Muestra en tu perfil lo que suena, con
                                                        carátula y tiempo.</span
                                                    >
                                                </span>
                                                <span
                                                    class="ob-int-chip"
                                                    class:on={appStore.settings
                                                        .enableDiscordRichPresence}
                                                >
                                                    {appStore.settings
                                                        .enableDiscordRichPresence
                                                        ? 'Activado'
                                                        : 'Apagado'}
                                                </span>
                                            </div>
                                        {/if}

                                        <div class="ob-int-row">
                                            <span class="ob-int-icon"><UserRound size={17} /></span>
                                            <span class="ob-int-copy">
                                                <span class="ob-int-title">Artistas</span>
                                                <span class="ob-int-text"
                                                    >Biografías y fotos para cada artista de tu
                                                    biblioteca.</span
                                                >
                                            </span>
                                            <span
                                                class="ob-int-chip"
                                                class:on={appStore.settings
                                                    .downloadArtistInformation}
                                            >
                                                {appStore.settings.downloadArtistInformation
                                                    ? 'Activado'
                                                    : 'Apagado'}
                                            </span>
                                        </div>

                                        <div class="ob-int-sync">
                                            <div class="ob-int-row">
                                                <span class="ob-int-icon"
                                                    ><Smartphone size={17} /></span
                                                >
                                                <span class="ob-int-copy">
                                                    <span class="ob-int-title">Sync móvil</span>
                                                    <span class="ob-int-text"
                                                        >Tu teléfono recibe la biblioteca y las listas
                                                        por Wi-Fi.</span
                                                    >
                                                </span>
                                            </div>

                                            <div class="ob-int-sync-body">
                                                <div class="ob-int-sync-copy">
                                                    {#if appStore.syncServer.running && safeQrSvg}
                                                        <p class="ob-int-text">
                                                            En el teléfono, abre Ajustes ›
                                                            Sincronización LAN y escanea este QR.
                                                        </p>
                                                        <code
                                                            class="ob-int-url truncate"
                                                            title={appStore.syncServer.url ?? ''}
                                                            >{appStore.syncServer.url}</code
                                                        >
                                                        <span class="ob-int-note"
                                                            >El servidor sigue activo hasta que lo
                                                            apagues en Ajustes.</span
                                                        >
                                                    {:else if isAndroidUA}
                                                        <p class="ob-int-text">
                                                            En tu PC, abre Ajustes › Sincronización
                                                            LAN y comparte el QR o la URL.
                                                        </p>
                                                    {:else}
                                                        <p class="ob-int-text">
                                                            Enciende el servidor y aparecerá el QR
                                                            para emparejar tu teléfono.
                                                        </p>
                                                        {#if isTauriRuntime()}
                                                            <button
                                                                type="button"
                                                                class="ob-int-btn"
                                                                disabled={appStore.syncServerBusy}
                                                                onclick={() => void startSyncServer()}
                                                            >
                                                                <QrCode size={14} />
                                                                {appStore.syncServerBusy
                                                                    ? 'Encendiendo…'
                                                                    : 'Encender servidor'}
                                                            </button>
                                                            {#if appStore.syncServerError}
                                                                <p class="ob-error" role="alert">
                                                                    {appStore.syncServerError}
                                                                </p>
                                                            {/if}
                                                        {:else}
                                                            <span class="ob-int-note"
                                                                >Disponible en la app de
                                                                escritorio.</span
                                                            >
                                                        {/if}
                                                    {/if}
                                                </div>

                                                {#if appStore.syncServer.running && safeQrSvg}
                                                    <div
                                                        class="ob-int-qr"
                                                        role="img"
                                                        aria-label="Código QR de emparejamiento LAN"
                                                    >
                                                        {@html safeQrSvg}
                                                    </div>
                                                {:else}
                                                    <div
                                                        class="ob-int-qr ob-int-qr-ghost"
                                                        aria-hidden="true"
                                                    >
                                                        <QrCode size={30} />
                                                    </div>
                                                {/if}
                                            </div>
                                        </div>
                                    </div>
                                {:else}
                                    {#key xpTab}
                                    <div
                                        class="ob-xp-engine"
                                        class:eng-lite={xpTab === 'lite'}
                                        class:eng-turbo={xpTab === 'basic'}
                                        class:eng-studio={xpTab === 'medium' || xpTab === 'auto'}
                                    >
                                        <div class="ob-xp-intro">
                                            <span class="ob-xp-name">{xpEngineName}</span>
                                            <span class="ob-xp-text">{xpCopyActive?.text}</span>
                                            <span class="ob-live-pill">{xpCopyActive?.badge}</span>
                                        </div>

                                        <div class="ob-xp-result">
                                            <div class="ob-xp-player-head" aria-hidden="true">
                                                <div class="ob-demo-cover small tone-0">
                                                    <BrandMark size={16} />
                                                </div>
                                                <span class="ob-now-copy">
                                                    <span class="ob-now-title">Inferno I</span>
                                                    <span class="ob-now-artist">Dante</span>
                                                </span>
                                                <span class="ob-xp-play">
                                                    <PlayGlyph playing={true} size={11} />
                                                </span>
                                            </div>
                                            <div class="ob-lyric-body">
                                                <SyncedLyrics
                                                    lyrics={demoLyrics}
                                                    loading={false}
                                                    positionMs={demoPositionMs}
                                                    isPlaying={true}
                                                    onSeek={seekDemo}
                                                    onRefresh={() => {}}
                                                />
                                            </div>
                                        </div>
                                    </div>
                                    {/key}
                                {/if}
                            </div>
                        </div>
                        <p class="ob-caption">
                            {xpTab === 'integrations'
                                ? 'Discord, artistas y tu teléfono, conectados a la biblioteca.'
                                : `${xpEngineName} trabaja en tu equipo: el audio no sale de aquí.`}
                        </p>
                    </div>
                {:else}
                    <div class="ob-copy">
                        <p class="ob-eyebrow">Listo</p>
                        <h1 class="ob-title" bind:this={headingEl} tabindex="-1">
                            Todo listo para sonar.
                        </h1>
                        <p class="ob-lede">
                            Esta es tu configuración. Puedes ajustarla cuando quieras desde Ajustes.
                        </p>

                        <div class="ob-summary">
                            {#each summaryRows as row (row.id)}
                                <div class="ob-summary-row">
                                    <span class="ob-summary-term">{row.term}</span>
                                    <span class="ob-summary-value">{row.value}</span>
                                    <button
                                        type="button"
                                        class="ob-summary-edit"
                                        aria-label={`Editar ${row.term}`}
                                        onclick={() => editStep(row.step)}
                                    >
                                        Editar
                                    </button>
                                </div>
                            {/each}
                        </div>

                        <div class="ob-switch-row">
                            <span class="ob-switch-copy">
                                <span class="ob-switch-title">Buscar actualizaciones al iniciar</span>
                                <span class="ob-hint">
                                    Ciacco revisa si hay una versión nueva al abrir.
                                </span>
                            </span>
                            {@render toggle(
                                appStore.settings.autoCheckUpdates !== false,
                                'Buscar actualizaciones al iniciar',
                                (value) =>
                                    void appStore.updateSettings({ autoCheckUpdates: value }),
                            )}
                        </div>
                    </div>

                    <div class="ob-stage">
                        <div class="ob-teaser" aria-hidden="true">
                            <div class="ob-teaser-chrome">
                                <span class="ob-teaser-brand">
                                    <BrandMark size={18} live={true} level={0.4} />
                                    <span class="ob-teaser-word">iacco</span>
                                </span>
                                <span class="ob-teaser-tabs">
                                    <span class="on">Inicio</span>
                                    <span>Álbumes</span>
                                    <span>Artistas</span>
                                </span>
                            </div>
                            <div class="ob-teaser-hero">
                                <span class="ob-teaser-wash"></span>
                                {#if showcaseArtworkId}
                                    <CoverArt
                                        artworkId={showcaseArtworkId}
                                        size={82}
                                        rounded="md"
                                        shadow="lg"
                                    />
                                {:else}
                                    <div class="ob-demo-cover hero-cover tone-0">
                                        <BrandMark size={32} />
                                    </div>
                                {/if}
                                <span class="ob-teaser-copy">
                                    <span class="ob-teaser-state">En reproducción</span>
                                    <strong>{showcaseTitle}</strong>
                                    <span>{showcaseArtist}</span>
                                    <span class="ob-teaser-play">
                                        <PlayGlyph playing={true} size={15} />
                                    </span>
                                </span>
                            </div>
                            <div class="ob-teaser-shelf">
                                {#each appStore.albums.slice(0, 5) as album, index (album.albumKey)}
                                    <div class="ob-shelf-slot" style:--i={index}>
                                        <CoverArt artworkId={album.artworkId} rounded="sm" />
                                    </div>
                                {:else}
                                    {#each [0, 1, 2, 3, 4] as tone, index (tone)}
                                        <div class="ob-shelf-slot" style:--i={index}>
                                            <div class="ob-demo-cover shelf-cover tone-{tone % 3}">
                                                <BrandMark size={20} />
                                            </div>
                                        </div>
                                    {/each}
                                {/each}
                            </div>
                            <div class="ob-teaser-player">
                                {#if showcaseArtworkId}
                                    <CoverArt
                                        artworkId={showcaseArtworkId}
                                        size={26}
                                        rounded="sm"
                                    />
                                {:else}
                                    <div class="ob-demo-cover mini-cover tone-0">
                                        <BrandMark size={14} />
                                    </div>
                                {/if}
                                <span class="ob-teaser-mini-title">{showcaseTitle}</span>
                                <PlayingBars size="sm" />
                                <PlayGlyph playing={true} size={15} />
                                <span class="ob-teaser-time tabular-num">1:42 / 3:58</span>
                            </div>
                        </div>
                        <p class="ob-caption">Así se ve tu biblioteca cuando entras.</p>
                    </div>
                {/if}
            </div>
        {/key}
    </main>

    <footer class="ob-footer">
        <span class="ob-footer-meta">{footerMeta}</span>
        <div class="ob-actions">
            {#if step > 0}
                <button type="button" class="ob-btn ob-btn-ghost" onclick={back}>
                    <ArrowLeft size={15} />
                    Atrás
                </button>
            {/if}
            <button type="button" class="ob-btn ob-btn-primary" onclick={next}>
                <span>
                    {step === 0
                        ? 'Empezar'
                        : step === LAST_STEP
                          ? 'Entrar a Ciacco'
                          : editingFromSummary
                            ? 'Volver al resumen'
                            : 'Continuar'}
                </span>
                <ArrowRight size={16} />
            </button>
        </div>
    </footer>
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
    .ob {
        position: fixed;
        inset: 0;
        z-index: 500;
        isolation: isolate;
        display: flex;
        flex-direction: column;
        color: var(--text-primary);
    }

    .ob-ambient {
        position: absolute;
        inset: 0;
        z-index: -1;
        pointer-events: none;
        opacity: 1;
        transition: opacity var(--dur-slow) var(--ease-out-quart);
        background:
            radial-gradient(75% 55% at 12% 0%, var(--ambient-soft), transparent 68%),
            radial-gradient(
                55% 45% at 96% 18%,
                color-mix(in oklab, var(--ambient-2) 52%, transparent),
                transparent 70%
            ),
            var(--bg-primary);
    }

    .ob-ambient.subtle {
        opacity: 0.6;
    }

    .ob-ambient.off {
        opacity: 0.22;
    }

    .ob-chrome {
        /* Grow into the Android status bar so the controls stay below the notch. */
        flex: 0 0 calc(56px + var(--safe-top));
        display: flex;
        align-items: center;
        gap: 20px;
        padding: var(--safe-top) clamp(20px, 3.5vw, 48px) 0;
        border-bottom: 1px solid var(--border-subtle);
        background: color-mix(in srgb, var(--bg-primary) 70%, transparent);
        backdrop-filter: blur(16px);
    }

    .ob-brand {
        display: inline-flex;
        align-items: center;
        gap: 0;
        min-width: 0;
        font-size: 14px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    /* The C's arc leaves air on the right of its box; pull the word back to close the lockup. */
    .ob-brand-word {
        margin-left: -2px;
    }

    .ob-progress-wrap {
        flex: 1;
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 14px;
        min-width: 0;
    }

    .ob-progress {
        display: flex;
        gap: 6px;
        width: clamp(120px, 15vw, 230px);
    }

    .ob-progress-seg {
        flex: 1;
        height: 3px;
        border-radius: 2px;
        background: var(--border-subtle);
        overflow: hidden;
    }

    .ob-progress-seg span {
        display: block;
        width: 100%;
        height: 100%;
        background: var(--accent-color);
        transform: scaleX(0);
        transform-origin: left center;
        transition: transform var(--dur-med) var(--ease-out-quart);
    }

    .ob-progress-seg.on span {
        transform: scaleX(1);
    }

    .ob-step-count {
        font-size: 11.5px;
        color: var(--text-muted);
        white-space: nowrap;
    }

    .ob-skip {
        font-size: 13px;
        color: var(--text-muted);
        padding: 6px 2px;
    }

    .ob-skip:hover {
        color: var(--text-primary);
    }

    .ob-skip-spacer {
        width: 38px;
    }

    .ob-window-controls {
        display: flex;
        align-items: center;
        gap: 2px;
        margin-right: -8px;
        padding-left: 8px;
        border-left: 1px solid var(--border-subtle);
    }

    .ob-win-btn {
        width: 32px;
        height: 30px;
        border-radius: var(--radius-sm);
        display: grid;
        place-items: center;
        color: var(--text-muted);
    }

    .ob-win-btn:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ob-win-btn.close:hover {
        background: var(--color-danger);
        color: var(--color-on-danger);
    }

    .ob-main {
        flex: 1;
        min-height: 0;
        overflow-y: auto;
        overflow-x: clip;
    }

    .ob-step {
        min-height: 100%;
        max-width: 1440px;
        margin: 0 auto;
        padding: clamp(24px, 4.6vh, 54px) clamp(24px, 5vw, 80px);
        display: grid;
        grid-template-columns: minmax(320px, 0.88fr) minmax(0, 1.12fr);
        align-items: center;
        gap: clamp(32px, 5.5vw, 84px);
        animation: ob-step-in 420ms var(--ease-out-quart) both;
    }

    .ob-step.back {
        animation-name: ob-step-in-back;
    }

    @keyframes ob-step-in {
        from {
            opacity: 0;
            transform: translate3d(18px, 0, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    @keyframes ob-step-in-back {
        from {
            opacity: 0;
            transform: translate3d(-18px, 0, 0);
        }
        to {
            opacity: 1;
            transform: none;
        }
    }

    .ob-copy {
        min-width: 0;
        max-width: 34rem;
        display: flex;
        flex-direction: column;
        gap: 22px;
    }

    .ob-eyebrow {
        margin-bottom: -12px;
        font-size: 11.5px;
        font-weight: 500;
        letter-spacing: 0.09em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .ob-title {
        font-size: clamp(2.5rem, 4.2vw, 4rem);
        line-height: 1.02;
        letter-spacing: -0.035em;
        font-weight: 600;
        text-wrap: balance;
        outline: none;
    }

    .ob-title.hero {
        max-width: 13ch;
        font-size: clamp(2.9rem, 5.1vw, 5rem);
    }

    .ob-title:focus,
    .ob-title:focus-visible {
        outline: none;
    }

    .ob-lede {
        max-width: 46ch;
        margin-top: -10px;
        font-size: clamp(1rem, 1.15vw, 1.125rem);
        line-height: 1.56;
        color: var(--text-secondary);
        text-wrap: pretty;
    }

    .ob-note {
        font-size: 13px;
        color: var(--text-muted);
    }

    .ob-stage {
        position: relative;
        min-width: 0;
        min-height: min(56vh, 500px);
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 18px;
    }

    .ob-welcome-stage {
        padding-bottom: 24px;
    }

    .ob-caption {
        max-width: 46ch;
        text-align: center;
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-muted);
    }

    /* ---- Demo covers ---- */

    .ob-demo-cover {
        position: relative;
        width: 100%;
        aspect-ratio: 1 / 1;
        display: grid;
        place-items: center;
        overflow: hidden;
        border-radius: var(--cover-radius-md, var(--radius-md));
        color: rgba(255, 255, 255, 0.82);
        box-shadow: var(--picture-shadow);
    }

    .ob-demo-cover.small {
        width: 34px;
        height: 34px;
        border-radius: var(--cover-radius-sm, var(--radius-sm));
        box-shadow: none;
    }

    .ob-demo-cover.player-cover {
        width: 68px;
        height: 68px;
        flex-shrink: 0;
    }

    .ob-demo-cover.hero-cover {
        width: 82px;
        height: 82px;
        flex-shrink: 0;
    }

    .tone-0 {
        background:
            radial-gradient(110% 100% at 22% 8%, rgba(255, 170, 84, 0.6), transparent 62%),
            linear-gradient(150deg, #4a2a12, #0e0b09 72%);
    }

    .tone-1 {
        background:
            radial-gradient(110% 100% at 78% 10%, rgba(178, 106, 255, 0.55), transparent 62%),
            linear-gradient(150deg, #2a153a, #0b0910 72%);
    }

    .tone-2 {
        background:
            radial-gradient(110% 100% at 20% 80%, rgba(52, 211, 196, 0.5), transparent 62%),
            linear-gradient(150deg, #0c2f2c, #080c0c 72%);
    }

    /* ---- Welcome ---- */

    .ob-wl {
        width: min(100%, 430px);
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .ob-wl-field {
        position: relative;
        height: min(42vh, 270px);
        border-bottom: 1px solid var(--border-subtle);
        margin-bottom: 2px;
        overflow: hidden; /* fallback for WebViews without clip */
        overflow: clip;
        overflow-clip-margin: 36px; /* keep the cover shadow below the hairline */
    }

    .ob-wl-bloom {
        position: absolute;
        left: 50%;
        top: 50%;
        z-index: 0;
        width: 78%;
        aspect-ratio: 1;
        transform: translate(-50%, -50%);
        border-radius: 50%;
        background: radial-gradient(
            closest-side,
            color-mix(in srgb, var(--bloom-mid) 55%, transparent),
            transparent 72%
        );
        opacity: 0.55;
        pointer-events: none;
    }

    .ob-fan {
        position: absolute;
        inset: 0;
        animation: ob-fan-drift 9s ease-in-out 1.6s infinite alternate;
    }

    @keyframes ob-fan-drift {
        to {
            transform: translateY(-3px);
        }
    }

    .ob-fan-card {
        position: absolute;
        left: 50%;
        top: 50%;
        width: 54%;
        aspect-ratio: 1 / 1;
        border-radius: var(--cover-radius-lg, var(--radius-lg));
        overflow: visible;
    }

    .ob-fan-card.fan-0 {
        transform: translate(-78%, -54%) rotate(-12deg);
    }

    .ob-fan-card.fan-1 {
        z-index: 2;
        width: 58%;
        transform: translate(-50%, -50%);
    }

    .ob-fan-card.fan-2 {
        transform: translate(-22%, -54%) rotate(12deg);
    }

    .ob-fan-inner {
        width: 100%;
        height: 100%;
        border-radius: var(--cover-radius-lg, var(--radius-lg));
        overflow: hidden;
        box-shadow: var(--picture-shadow-lg);
    }

    .ob-fan-inner :global(.cover-art) {
        width: 100%;
        height: 100%;
        border-radius: 0;
    }

    .ob-fan-inner .ob-demo-cover {
        border-radius: 0;
        box-shadow: none;
    }

    .ob-wl-move,
    .ob-wl-drop {
        position: relative;
        width: 100%;
        height: 100%;
    }

    /* The covers fall in from above the stage and stay. */
    .fan-0 .ob-wl-drop {
        animation: wl-drop 320ms var(--ease-out-quart) 0ms both;
    }

    .fan-2 .ob-wl-drop {
        animation: wl-drop 320ms var(--ease-out-quart) 80ms both;
    }

    .fan-1 .ob-wl-drop {
        animation: wl-drop 320ms var(--ease-out-quart) 160ms both;
    }

    .ob-wl-frame {
        position: absolute;
        inset: -8px;
        border: 1px solid var(--accent-text);
        border-radius: calc(var(--cover-radius-lg, var(--radius-lg)) + 8px);
    }

    .ob-wl-lyric {
        display: block;
        min-height: 20px;
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
        animation: wl-line-in 240ms var(--ease-out-quart) 560ms both;
    }

    .ob-wl-row {
        display: flex;
        align-items: center;
        gap: 10px;
        min-height: 34px;
        animation: wl-row-in 240ms var(--ease-out-quart) 800ms both;
    }

    .ob-wl-row .ob-demo-cover.small {
        width: 28px;
        height: 28px;
    }

    .ob-now-copy {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
        flex: 1;
    }

    .ob-now-title {
        font-size: 13px;
        font-weight: 600;
    }

    .ob-now-artist {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ob-wl-play {
        position: relative;
        width: 26px;
        height: 26px;
        flex-shrink: 0;
        border-radius: 50%;
        border: 1px solid var(--border-strong);
        display: grid;
        place-items: center;
        color: var(--text-secondary);
    }

    .ob-wl-play-fill {
        position: absolute;
        inset: -1px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        animation: wl-play-in 200ms var(--ease-out-quart) 1000ms both;
    }

    @keyframes wl-drop {
        from {
            opacity: 0;
            transform: translateY(-120%);
        }
    }

    @keyframes wl-line-in {
        from {
            opacity: 0;
            transform: translateY(-10px);
        }
    }

    @keyframes wl-row-in {
        from {
            opacity: 0;
            transform: translateY(-10px);
        }
    }

    @keyframes wl-play-in {
        from {
            opacity: 0;
            transform: scale(0.82);
        }
    }

    /* ---- Controls ---- */

    .ob-group {
        display: flex;
        flex-direction: column;
        gap: 8px;
        min-width: 0;
    }

    .ob-group.compact {
        gap: 6px;
    }

    .ob-label {
        font-size: 11.5px;
        font-weight: 500;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .ob-label-line {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 12px;
    }

    .ob-value {
        font-size: 12px;
        color: var(--text-muted);
        text-align: right;
    }

    .ob-hint {
        font-size: 12px;
        line-height: 1.5;
        color: var(--text-muted);
    }

    .ob-empty-copy {
        font-size: 12.5px;
        line-height: 1.5;
        color: var(--text-secondary);
    }

    .ob-error {
        font-size: 12px;
        line-height: 1.5;
        color: var(--color-danger-text);
    }

    .ob-segmented {
        display: grid;
        grid-auto-flow: column;
        grid-auto-columns: minmax(0, 1fr);
        gap: 2px;
        padding: 2px;
        border-radius: var(--radius-sm);
        background: var(--bg-input);
    }

    .ob-segmented button {
        height: 32px;
        padding: 0 12px;
        border-radius: calc(var(--radius-sm) - 2px);
        font-size: 13px;
        color: var(--text-secondary);
        white-space: nowrap;
    }

    .ob-segmented button.on {
        background: var(--bg-active);
        color: var(--text-primary);
        font-weight: 500;
    }

    .ob-dots {
        display: flex;
        flex-wrap: wrap;
        gap: 2px;
    }

    .ob-dot {
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        border: 2px solid transparent;
        transition:
            border-color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-out-quart);
    }

    .ob-dot:hover {
        transform: scale(1.08);
    }

    .ob-dot span {
        width: 20px;
        height: 20px;
        border-radius: 50%;
        box-shadow: inset 0 0 0 1px var(--border-strong);
    }

    .ob-dot.on {
        border-color: var(--text-primary);
    }

    .ob-dot.on span {
        animation: ob-dot-pop 260ms var(--ease-out-quart) both;
    }

    @keyframes ob-dot-pop {
        from {
            transform: scale(0.72);
        }
    }

    .ob-dot-sm {
        width: 30px;
        height: 30px;
    }

    .ob-dot-sm span {
        width: 18px;
        height: 18px;
    }

    /* The trigger rotates into a close mark; the palette opens in place, no portal. */
    .ob-dot-more {
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        color: var(--text-secondary);
        box-shadow: inset 0 0 0 1px var(--border-strong);
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart),
            transform var(--dur-fast) var(--ease-out-quart);
    }

    .ob-dot-more:hover {
        background: var(--bg-hover);
        color: var(--text-primary);
        transform: scale(1.08);
    }

    .ob-dot-more :global(svg) {
        transition: transform 220ms var(--ease-out-quart);
    }

    .ob-dot-more.open :global(svg) {
        transform: rotate(45deg);
    }

    .ob-fallback {
        display: flex;
        flex-direction: column;
        gap: 8px;
        padding: 10px 12px 12px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        animation: ob-fallback-in 200ms var(--ease-out-quart) both;
    }

    @keyframes ob-fallback-in {
        from {
            opacity: 0;
            transform: translateY(-3px);
        }
    }

    .ob-color-panel {
        flex-basis: 100%;
        width: 100%;
        margin-top: 8px;
        padding: 12px;
        display: flex;
        flex-direction: column;
        gap: 10px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-md);
        animation: ob-colors-in 220ms var(--ease-out-quart) both;
    }

    @keyframes ob-colors-in {
        from {
            opacity: 0;
            transform: translateY(-6px);
        }
    }

    .ob-color-title {
        font-size: 11.5px;
        font-weight: 500;
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text-muted);
    }

    .ob-color-grid {
        display: grid;
        grid-template-columns: repeat(4, 1fr);
        justify-items: start;
        gap: 4px 6px;
    }

    .ob-color-grid .ob-dot-sm {
        width: 34px;
        height: 34px;
        animation: ob-swatch-in 240ms var(--ease-out-quart) both;
        animation-delay: calc(40ms + var(--i) * 24ms);
    }

    .ob-color-grid .ob-dot-sm span {
        width: 22px;
        height: 22px;
    }

    @keyframes ob-swatch-in {
        from {
            opacity: 0;
            transform: translateY(-7px) scale(0.9);
        }
    }

    .ob-color-custom {
        position: relative;
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 8px 10px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        cursor: pointer;
    }

    .ob-color-custom:hover {
        border-color: var(--border-strong);
    }

    .ob-color-custom:focus-within {
        outline: 2px solid var(--accent-color);
        outline-offset: 2px;
    }

    .ob-color-rainbow {
        width: 26px;
        height: 26px;
        flex-shrink: 0;
        border-radius: 50%;
        background: conic-gradient(
            from 210deg,
            #f43f5e,
            #f59e0b,
            #84cc16,
            #14b8a6,
            #3b82f6,
            #8b5cf6,
            #f43f5e
        );
        -webkit-mask: radial-gradient(circle, transparent 9px, #000 9.5px);
        mask: radial-gradient(circle, transparent 9px, #000 9.5px);
    }

    .ob-color-custom-copy {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        font-size: 12px;
        color: var(--text-secondary);
    }

    .ob-color-hex {
        font-size: 10.5px;
        color: var(--text-muted);
    }

    .ob-color-chip {
        width: 20px;
        height: 20px;
        flex-shrink: 0;
        border-radius: 50%;
        box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.2);
    }

    .ob-color-custom input[type='color'] {
        position: absolute;
        inset: 0;
        width: 100%;
        height: 100%;
        padding: 0;
        border: 0;
        opacity: 0;
        cursor: pointer;
    }

    .ob-inline {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
        align-items: end;
        gap: 20px;
    }

    .ob-switch-group {
        display: flex;
        flex-direction: column;
        gap: 12px;
        padding: 2px 0;
    }

    .ob-switch-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 16px;
        min-width: 0;
    }

    .ob-switch-copy {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .ob-switch-title {
        font-size: 13.5px;
        font-weight: 500;
    }

    .ob :global(.ob-switch) {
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

    .ob :global(.ob-switch[data-state='checked']) {
        background: var(--accent-color);
    }

    .ob :global(.ob-switch-thumb) {
        display: block;
        width: 22px;
        height: 22px;
        border-radius: 50%;
        background: var(--text-primary);
        transition: transform var(--dur-fast) var(--ease-out-quart);
    }

    .ob :global(.ob-switch[data-state='checked'] .ob-switch-thumb) {
        transform: translateX(18px);
        background: var(--color-on-accent);
    }

    .ob :global(.ob-select) {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        width: 100%;
        height: 38px;
        padding: 0 10px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        color: var(--text-primary);
        font-size: 13px;
        text-align: left;
    }

    .ob :global(.ob-select:hover) {
        border-color: var(--border-strong);
    }

    /* The menu portals to <body>; it must outrank the fixed onboarding layer (500). */
    :global(.ob-select-menu) {
        z-index: 600;
    }

    .ob :global(.ob-slider) {
        position: relative;
        display: flex;
        align-items: center;
        width: 100%;
        height: 32px;
        touch-action: none;
        cursor: pointer;
    }

    .ob-track {
        position: relative;
        flex: 1;
        height: 4px;
        border-radius: 999px;
        background: var(--bg-active);
        overflow: hidden;
    }

    .ob :global(.ob-range) {
        position: absolute;
        height: 100%;
        background: var(--accent-color);
    }

    .ob :global(.ob-thumb) {
        display: block;
        width: 18px;
        height: 18px;
        border-radius: 50%;
        background: var(--text-primary);
        box-shadow: var(--shadow-sm);
    }

    .ob-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 7px;
        height: 38px;
        padding: 0 16px;
        border-radius: var(--radius-md);
        font-size: 13.5px;
        font-weight: 500;
        flex-shrink: 0;
        transition:
            background-color var(--dur-fast) var(--ease-out-quart),
            color var(--dur-fast) var(--ease-out-quart),
            border-color var(--dur-fast) var(--ease-out-quart);
    }

    .ob-btn-primary {
        height: 42px;
        padding: 0 20px;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ob-btn-primary:hover {
        background: var(--accent-color-hover);
    }

    .ob-btn-ghost {
        background: var(--bg-hover);
        color: var(--text-primary);
    }

    .ob-btn-ghost:hover {
        background: var(--bg-active);
    }

    .ob-btn-secondary {
        align-self: flex-start;
        border: 1px solid var(--border-strong);
        color: var(--text-primary);
        background: transparent;
    }

    .ob-btn-secondary:hover {
        background: var(--bg-hover);
    }

    .ob-btn:disabled {
        opacity: 0.45;
        cursor: default;
    }

    /* ---- Appearance preview ---- */

    .ob-preview-wrap {
        width: min(100%, 430px);
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 16px;
    }

    .ob-player-card {
        width: 100%;
        padding: 18px;
        border-radius: var(--radius-xl);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-lg);
        animation: ob-card-drop 320ms var(--ease-out-quart) 60ms both;
    }

    .ob-player-head {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
    }

    .ob-player-meta {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        flex: 1;
    }

    .ob-player-title {
        font-size: 14.5px;
        font-weight: 600;
    }

    .ob-player-artist {
        font-size: 12px;
        color: var(--text-muted);
    }

    .ob-player-progress {
        height: 4px;
        margin-top: 18px;
        border-radius: 999px;
        background: var(--bg-active);
        overflow: hidden;
    }

    .ob-player-progress span {
        display: block;
        width: 42%;
        height: 100%;
        border-radius: inherit;
        background: var(--accent-color);
        transform-origin: left center;
        animation: ob-bar-fill 640ms var(--ease-out-quart) 240ms both;
    }

    .ob-player-times {
        display: flex;
        justify-content: space-between;
        margin-top: 6px;
        font-size: 11px;
        color: var(--text-muted);
        font-variant-numeric: tabular-nums;
    }

    .ob-player-controls {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 24px;
        margin-top: 12px;
        color: var(--text-secondary);
        animation: ob-card-fade 280ms var(--ease-out-quart) 380ms both;
    }

    .ob-play-big {
        width: 40px;
        height: 40px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ob-player-head > :global(.cover-art),
    .ob-player-head > .ob-demo-cover {
        animation: ob-card-pop 260ms var(--ease-out-quart) 140ms both;
    }

    @keyframes ob-card-drop {
        from {
            opacity: 0;
            transform: translateY(-14px);
        }
    }

    @keyframes ob-card-pop {
        from {
            opacity: 0;
            transform: scale(0.9);
        }
    }

    @keyframes ob-card-fade {
        from {
            opacity: 0;
            transform: translateY(-6px);
        }
    }

    @keyframes ob-bar-fill {
        from {
            transform: scaleX(0);
        }
    }

    /* ---- Library ---- */

    .ob-library-card {
        width: min(100%, 470px);
        padding: 16px;
        border-radius: var(--radius-xl);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        gap: 14px;
        animation: ob-card-drop 320ms var(--ease-out-quart) 60ms both;
    }

    .ob-lib-head {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 12px;
        animation: ob-card-fade 260ms var(--ease-out-quart) 120ms both;
    }

    .ob-lib-count {
        display: flex;
        align-items: baseline;
        gap: 5px;
        font-size: 12px;
        color: var(--text-muted);
    }

    .ob-lib-count strong {
        font-size: 18px;
        font-weight: 600;
        color: var(--text-primary);
    }

    .ob-grid {
        display: grid;
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 9px;
    }

    .ob-grid-tile {
        min-width: 0;
    }

    .ob-grid > .ob-grid-tile,
    .ob-grid > .ob-demo-cover {
        animation: ob-tile-in 280ms var(--ease-out-quart) both;
        animation-delay: calc(140ms + var(--i, 0) * 36ms);
    }

    @keyframes ob-tile-in {
        from {
            opacity: 0;
            transform: translateY(-10px) scale(0.97);
        }
    }

    .ob-grid-tile :global(.cover-art) {
        width: 100%;
        border-radius: var(--cover-radius-md, var(--radius-md));
    }

    .ob-demo-cover.grid-tile {
        box-shadow: none;
    }

    .ob-folder-row {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        padding: 8px 10px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        color: var(--text-muted);
    }

    .ob-folder-path {
        flex: 1;
        min-width: 0;
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .ob-icon {
        width: 28px;
        height: 28px;
        margin-right: -4px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        color: var(--text-muted);
    }

    .ob-icon:hover:not(:disabled) {
        background: var(--bg-hover);
        color: var(--color-danger-text);
    }

    .ob-scan {
        display: flex;
        flex-direction: column;
        gap: 7px;
    }

    .ob-scan-line {
        display: flex;
        align-items: center;
        gap: 7px;
        min-width: 0;
        font-size: 12px;
        color: var(--text-secondary);
    }

    .ob-scan-line span {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ob-spin {
        flex-shrink: 0;
        animation: ob-spin 900ms linear infinite;
    }

    @keyframes ob-spin {
        to {
            transform: rotate(360deg);
        }
    }

    .ob-scanbar {
        position: relative;
        height: 4px;
        border-radius: 999px;
        overflow: hidden;
        background: var(--bg-active);
    }

    .ob-scanbar span {
        position: absolute;
        inset: 0;
        width: 38%;
        border-radius: 999px;
        background: var(--accent-color);
        animation: ob-scan 1.2s ease-in-out infinite;
    }

    @keyframes ob-scan {
        0% {
            transform: translateX(-110%);
        }
        100% {
            transform: translateX(360%);
        }
    }

    .ob-library-note {
        font-size: 12px;
        color: var(--text-muted);
    }

    /* ---- Audio console ---- */

    .ob-console-card {
        width: min(100%, 450px);
        padding: 20px;
        border-radius: var(--radius-xl);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        animation: ob-card-drop 320ms var(--ease-out-quart) 60ms both;
    }

    .ob-console-head {
        display: flex;
        align-items: center;
        gap: 12px;
        min-width: 0;
    }

    .ob-console-icon {
        width: 38px;
        height: 38px;
        border-radius: 10px;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        background: var(--bg-input);
        color: var(--text-secondary);
    }

    .ob-console-meta {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
        flex: 1;
    }

    .ob-console-meta strong {
        font-size: 14.5px;
        font-weight: 600;
        letter-spacing: -0.01em;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ob-console-state {
        font-size: 11.5px;
        color: var(--text-muted);
        white-space: nowrap;
    }

    /* Static meter: a readout of the signal, not a dancing equalizer. */
    .ob-meter {
        display: flex;
        align-items: flex-end;
        gap: 3px;
        height: 94px;
        padding-top: 18px;
        margin-top: 2px;
    }

    .ob-meter span {
        flex: 1;
        min-width: 2px;
        border-radius: 2px;
        background: linear-gradient(
            to top,
            var(--accent-color),
            color-mix(in srgb, var(--accent-color) 26%, transparent)
        );
        opacity: 0.5;
        transform-origin: bottom center;
        animation: ob-meter-rise 300ms var(--ease-out-quart) both;
        animation-delay: calc(140ms + var(--i, 0) * 16ms);
    }

    @keyframes ob-meter-rise {
        from {
            transform: scaleY(0);
        }
    }

    .ob-console-foot {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 6px;
        padding-top: 14px;
        border-top: 1px solid var(--border-subtle);
    }

    .ob-console-tag {
        padding: 3px 9px;
        border-radius: 999px;
        background: var(--bg-input);
        border: 1px solid var(--border-subtle);
        font-size: 11.5px;
        color: var(--text-secondary);
    }

    .ob-console-hint {
        margin-left: auto;
        font-size: 12px;
        color: var(--text-muted);
    }

    .ob-xfade {
        margin-top: 15px;
        padding-top: 14px;
        border-top: 1px solid var(--border-subtle);
    }

    .ob-xfade-head {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 12px;
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .ob-xfade-head strong {
        font-weight: 600;
        color: var(--text-primary);
    }

    .ob-xfade-visual {
        --overlap-scale: 0.33;
        position: relative;
        height: 30px;
        margin-top: 10px;
        border-radius: 7px;
        background: var(--bg-input);
        overflow: hidden;
    }

    .ob-xfade-a,
    .ob-xfade-b {
        position: absolute;
        top: 0;
        bottom: 0;
        width: 62%;
        background: var(--bg-active);
    }

    .ob-xfade-a {
        left: 0;
        border-right: 1px solid var(--border-subtle);
    }

    .ob-xfade-b {
        right: 0;
    }

    .ob-xfade-a span,
    .ob-xfade-b span {
        position: absolute;
        top: 50%;
        transform: translateY(-50%);
        font-size: 11px;
        font-weight: 600;
        color: var(--text-muted);
    }

    .ob-xfade-a span {
        left: 10px;
    }

    .ob-xfade-b span {
        right: 10px;
    }

    .ob-xfade-window {
        position: absolute;
        top: 0;
        bottom: 0;
        left: 50%;
        width: 26%;
        transform: translateX(-50%) scaleX(var(--overlap-scale));
        background:
            linear-gradient(var(--accent-color), var(--accent-color)) left / 1px 100% no-repeat,
            linear-gradient(var(--accent-color), var(--accent-color)) right / 1px 100% no-repeat,
            var(--accent-soft);
        transition:
            transform 180ms var(--ease-out-quart),
            opacity 180ms var(--ease-out-quart);
    }

    .ob-xfade-visual.off .ob-xfade-window {
        opacity: 0;
    }

    .ob-xfade-hint {
        margin-top: 8px;
        font-size: 12px;
        color: var(--text-muted);
    }

    /* ---- Letras e integraciones ---- */

    .ob-xp {
        width: min(100%, 480px);
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .ob-xp-tabs {
        display: flex;
        flex-wrap: wrap;
        justify-content: center;
        gap: 2px;
        padding: 2px;
        border-radius: var(--radius-sm);
        background: var(--bg-input);
    }

    .ob-xp-tab {
        height: 32px;
        padding: 0 12px;
        border-radius: calc(var(--radius-sm) - 2px);
        display: inline-flex;
        align-items: center;
        gap: 5px;
        font-size: 12.5px;
        color: var(--text-secondary);
        white-space: nowrap;
    }

    .ob-xp-tab.on {
        background: var(--bg-active);
        color: var(--text-primary);
        font-weight: 500;
    }

    .ob-xp-lock {
        padding: 1px 5px;
        border-radius: 999px;
        background: var(--bg-active);
        color: var(--text-muted);
        font-size: 9px;
        font-weight: 600;
        letter-spacing: 0.06em;
    }

    .ob-xp-card {
        border-radius: var(--radius-xl);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-lg);
        overflow: hidden;
    }

    .ob-xp-engine {
        display: flex;
        flex-direction: column;
    }

    .ob-xp-int {
        display: flex;
        flex-direction: column;
        animation: ob-xp-in 200ms var(--ease-out-quart) both;
    }

    @keyframes ob-xp-in {
        from {
            opacity: 0;
            transform: translateY(4px);
        }
    }

    .ob-xp-intro {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 8px;
        padding: 12px 16px;
        border-bottom: 1px solid var(--border-subtle);
        animation: ob-xp-in 200ms var(--ease-out-quart) both;
    }

    .ob-xp-name {
        font-size: 13px;
        font-weight: 600;
    }

    .ob-xp-text {
        flex: 1;
        min-width: 0;
        font-size: 12.5px;
        line-height: 1.4;
        color: var(--text-secondary);
    }

    .ob-live-pill {
        margin-left: auto;
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--accent-soft);
        color: var(--accent-text);
        font-size: 11px;
        font-weight: 600;
        white-space: nowrap;
    }

    .ob-xp-player-head {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 12px 16px 10px;
        border-bottom: 1px solid var(--border-subtle);
    }

    .ob-xp-player-head .ob-demo-cover.small {
        width: 28px;
        height: 28px;
    }

    .ob-xp-player-head .ob-demo-cover {
        animation: ob-drop 320ms var(--ease-out-quart) 100ms both;
    }

    .ob-xp-player-head .ob-now-copy {
        animation: ob-land 280ms var(--ease-out-quart) 180ms both;
    }

    .ob-xp-play {
        width: 26px;
        height: 26px;
        border-radius: 50%;
        flex-shrink: 0;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
        animation: ob-pop 240ms var(--ease-out-quart) 260ms both;
    }

    .ob-lyric-body {
        height: 150px;
    }

    .ob-lyric-body :global(.lyrics-root) {
        height: 100%;
    }

    .ob-lyric-body :global(.synced-viewport) {
        padding: 8px 16px 0;
        gap: 10px;
        justify-content: center;
        -webkit-mask-image: none;
        mask-image: none;
        /* The component fades its viewport on mount; here its units land instead. */
        animation: none !important;
    }

    .ob-lyric-body :global(.lyric-line) {
        font-size: 15px;
        line-height: 1.45;
        letter-spacing: -0.01em;
        padding: 2px 0;
    }

    .ob-lyric-body :global(.lyrics-spacer) {
        height: 0;
    }

    /* Lite lands whole lines; Turbo lands the first line's words; Studio lands the panel. */
    .eng-lite .ob-lyric-body :global(.lyric-line) {
        animation: ob-drop-line 300ms var(--ease-out-quart) both;
    }

    .eng-lite .ob-lyric-body :global([data-line-index='0']) {
        animation-delay: 300ms;
    }

    .eng-lite .ob-lyric-body :global([data-line-index='1']) {
        animation-delay: 380ms;
    }

    .eng-lite .ob-lyric-body :global([data-line-index='2']) {
        animation-delay: 460ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] .word) {
        animation: ob-drop-word 240ms var(--ease-out-quart) both;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='0']) {
        animation-delay: 300ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='1']) {
        animation-delay: 340ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='2']) {
        animation-delay: 380ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='3']) {
        animation-delay: 420ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='4']) {
        animation-delay: 460ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='5']) {
        animation-delay: 500ms;
    }

    .eng-turbo .ob-lyric-body :global([data-line-index='0'] [data-word-index='6']) {
        animation-delay: 540ms;
    }

    .eng-studio .ob-lyric-body {
        animation: ob-drop-panel 340ms var(--ease-out-quart) 280ms both;
    }

    @keyframes ob-drop {
        from {
            opacity: 0;
            transform: translateY(-16px);
        }
    }

    @keyframes ob-land {
        from {
            opacity: 0;
            transform: translateY(-8px);
        }
    }

    @keyframes ob-pop {
        from {
            opacity: 0;
            transform: scale(0.82);
        }
    }

    @keyframes ob-drop-line {
        from {
            transform: translateY(-12px);
        }
    }

    @keyframes ob-drop-word {
        from {
            opacity: 0;
            transform: translateY(-8px);
        }
    }

    @keyframes ob-drop-panel {
        from {
            opacity: 0;
            transform: translateY(-18px);
        }
    }

    /* Integraciones */

    .ob-int-row {
        display: flex;
        align-items: center;
        gap: 11px;
        padding: 12px 16px;
        min-width: 0;
        box-shadow: inset 0 -1px 0 var(--border-subtle);
    }

    .ob-int-icon {
        width: 34px;
        height: 34px;
        border-radius: 10px;
        display: grid;
        place-items: center;
        flex-shrink: 0;
        background: var(--bg-input);
        color: var(--text-secondary);
    }

    .ob-int-icon svg {
        width: 17px;
        height: 17px;
    }

    .ob-int-icon.discord {
        color: #5865f2;
    }

    .ob-int-copy {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        flex: 1;
    }

    .ob-int-title {
        font-size: 13px;
        font-weight: 600;
    }

    .ob-int-text {
        font-size: 12px;
        line-height: 1.45;
        color: var(--text-muted);
    }

    .ob-int-chip {
        flex-shrink: 0;
        padding: 2px 8px;
        border-radius: 999px;
        background: var(--bg-input);
        color: var(--text-muted);
        font-size: 10.5px;
        font-weight: 600;
    }

    .ob-int-chip.on {
        background: var(--accent-soft);
        color: var(--accent-text);
    }

    .ob-int-sync {
        padding: 14px 16px 16px;
    }

    .ob-int-sync .ob-int-row {
        padding: 0 0 12px;
        box-shadow: none;
    }

    .ob-int-sync-body {
        display: flex;
        align-items: center;
        gap: 14px;
    }

    .ob-int-sync-copy {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 8px;
    }

    .ob-int-url {
        width: 100%;
        max-width: 100%;
        padding: 6px 8px;
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-subtle);
        background: var(--bg-input);
        color: var(--text-secondary);
        font-family: var(--font-mono);
        font-size: 10.5px;
        user-select: text;
        -webkit-user-select: text;
    }

    .ob-int-note {
        font-size: 11px;
        color: var(--text-muted);
    }

    .ob-int-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 30px;
        padding: 0 12px;
        border-radius: var(--radius-sm);
        background: var(--accent-color);
        color: var(--color-on-accent);
        font-size: 12px;
        font-weight: 500;
    }

    .ob-int-btn:disabled {
        opacity: 0.5;
    }

    .ob-int-qr {
        width: 116px;
        flex-shrink: 0;
        padding: 8px;
        border-radius: var(--radius-md);
        background: #fff;
        display: grid;
        place-items: center;
    }

    .ob-int-qr :global(svg) {
        display: block;
        width: 100%;
        height: auto;
    }

    .ob-int-qr-ghost {
        min-height: 116px;
        background: var(--bg-input);
        border: 1px dashed var(--border-strong);
        color: var(--text-muted);
    }

    /* ---- Plans ---- */

    .ob-plan-list {
        border-radius: var(--radius-lg);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        overflow: hidden;
    }

    .ob-plan {
        display: grid;
        grid-template-columns: 18px minmax(0, 1fr) auto;
        align-items: center;
        gap: 11px;
        width: 100%;
        padding: 10px 14px;
        text-align: left;
        color: var(--text-primary);
        box-shadow: inset 0 -1px 0 var(--border-subtle);
        transition: background-color var(--dur-fast) var(--ease-out-quart);
    }

    .ob-plan:last-child {
        box-shadow: none;
    }

    .ob-plan:hover:not(:disabled) {
        background: var(--bg-hover);
    }

    .ob-plan.active {
        background: color-mix(in srgb, var(--accent-color) 7%, transparent);
    }

    .ob-plan.locked {
        opacity: 0.55;
    }

    .ob-plan:disabled {
        cursor: default;
    }

    .ob-radio {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 16px;
        height: 16px;
        border-radius: 50%;
        box-shadow: inset 0 0 0 1.5px var(--border-strong);
    }

    .ob-radio.checked {
        box-shadow: inset 0 0 0 1.5px var(--accent-color);
    }

    .ob-radio.checked::after {
        content: '';
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background: var(--accent-color);
    }

    .ob-plan-copy {
        display: flex;
        flex-direction: column;
        gap: 1px;
        min-width: 0;
    }

    .ob-plan-name {
        font-size: 13.5px;
        font-weight: 600;
    }

    .ob-plan-purpose {
        font-size: 12.5px;
        color: var(--text-secondary);
    }

    .ob-plan-specs {
        font-size: 11.5px;
        color: var(--text-muted);
    }

    .ob-plan-state {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        flex-shrink: 0;
        font-size: 11.5px;
        font-weight: 500;
        color: var(--text-muted);
    }

    .ob-plan.active .ob-plan-state {
        color: var(--accent-text);
    }

    /* ---- Summary / teaser ---- */

    .ob-summary {
        border-radius: var(--radius-lg);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        overflow: hidden;
    }

    .ob-summary-row {
        display: grid;
        grid-template-columns: 74px minmax(0, 1fr) auto;
        align-items: center;
        gap: 10px;
        padding: 10px 14px;
        box-shadow: inset 0 -1px 0 var(--border-subtle);
    }

    .ob-summary-row:last-child {
        box-shadow: none;
    }

    .ob-summary-term {
        font-size: 12px;
        color: var(--text-muted);
    }

    .ob-summary-value {
        font-size: 12.5px;
        color: var(--text-primary);
        min-width: 0;
        overflow-wrap: anywhere;
    }

    .ob-summary-edit {
        font-size: 12px;
        font-weight: 500;
        color: var(--accent-text);
        padding: 4px 2px;
    }

    .ob-summary-edit:hover {
        color: var(--accent-color-hover);
    }

    .ob-teaser {
        width: min(100%, 460px);
        padding: 14px;
        border-radius: var(--radius-xl);
        border: 1px solid var(--border-subtle);
        background: var(--bg-elevated);
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        gap: 12px;
        overflow: hidden;
        animation: ob-card-drop 320ms var(--ease-out-quart) 60ms both;
    }

    .ob-teaser-chrome {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        min-width: 0;
        animation: ob-card-fade 260ms var(--ease-out-quart) 120ms both;
    }

    .ob-teaser-brand {
        display: inline-flex;
        align-items: center;
        gap: 0;
        font-size: 12.5px;
        font-weight: 600;
    }

    /* Same optical pull as the header lockup, scaled down to the teaser's mark. */
    .ob-teaser-word {
        margin-left: -1px;
    }

    .ob-teaser-tabs {
        display: flex;
        gap: 10px;
        font-size: 11px;
        color: var(--text-muted);
    }

    .ob-teaser-tabs .on {
        color: var(--text-primary);
        font-weight: 500;
    }

    .ob-teaser-hero {
        position: relative;
        display: flex;
        align-items: center;
        gap: 13px;
        min-width: 0;
        padding: 12px;
        border-radius: var(--radius-lg);
        background: var(--bg-input);
        overflow: hidden;
        animation: ob-card-fade 300ms var(--ease-out-quart) 180ms both;
    }

    .ob-teaser-wash {
        position: absolute;
        inset: 0;
        background: radial-gradient(
            120% 140% at 10% 0%,
            color-mix(in oklab, var(--accent-color) 18%, transparent),
            transparent 65%
        );
        pointer-events: none;
    }

    .ob-teaser-copy {
        position: relative;
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        flex: 1;
    }

    .ob-teaser-state {
        font-size: 11px;
        letter-spacing: 0.06em;
        text-transform: uppercase;
        color: var(--accent-text);
    }

    .ob-teaser-copy strong {
        font-size: 16px;
        font-weight: 600;
        letter-spacing: -0.01em;
    }

    .ob-teaser-copy > span:not(.ob-teaser-state):not(.ob-teaser-play) {
        font-size: 12px;
        color: var(--text-muted);
    }

    .ob-teaser-play {
        width: 30px;
        height: 30px;
        margin-top: 6px;
        border-radius: 50%;
        display: grid;
        place-items: center;
        background: var(--accent-color);
        color: var(--color-on-accent);
    }

    .ob-teaser-shelf {
        display: grid;
        grid-template-columns: repeat(5, minmax(0, 1fr));
        gap: 6px;
    }

    .ob-teaser-shelf :global(.cover-art) {
        width: 100%;
    }

    .ob-shelf-slot {
        min-width: 0;
        animation: ob-tile-in 280ms var(--ease-out-quart) both;
        animation-delay: calc(300ms + var(--i, 0) * 40ms);
    }

    .ob-demo-cover.shelf-cover {
        border-radius: var(--cover-radius-sm, var(--radius-sm));
        box-shadow: none;
    }

    .ob-teaser-player {
        display: flex;
        align-items: center;
        gap: 8px;
        min-width: 0;
        padding-top: 10px;
        border-top: 1px solid var(--border-subtle);
        animation: ob-card-fade 280ms var(--ease-out-quart) 460ms both;
    }

    .ob-teaser-player :global(.playing-bars) {
        flex-shrink: 0;
    }

    .ob-teaser-player :global(.play-glyph) {
        flex-shrink: 0;
        color: var(--text-secondary);
    }

    .ob-demo-cover.mini-cover {
        width: 26px;
        height: 26px;
        border-radius: var(--cover-radius-sm, var(--radius-sm));
        box-shadow: none;
    }

    .ob-teaser-mini-title {
        min-width: 0;
        flex: 1;
        font-size: 11.5px;
        color: var(--text-secondary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ob-teaser-time {
        font-size: 11px;
        color: var(--text-muted);
    }

    /* ---- Footer ---- */

    .ob-footer {
        /* Grow into the Android navigation bar so the primary action stays tappable. */
        flex: 0 0 calc(76px + var(--safe-bottom));
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 20px;
        padding: 0 clamp(20px, 3.5vw, 48px) var(--safe-bottom);
        border-top: 1px solid var(--border-subtle);
        background: color-mix(in srgb, var(--bg-primary) 70%, transparent);
        backdrop-filter: blur(16px);
    }

    .ob-footer-meta {
        min-width: 0;
        font-size: 12.5px;
        color: var(--text-muted);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .ob-actions {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-shrink: 0;
    }

    .tabular-num {
        font-variant-numeric: tabular-nums;
    }

    @media (max-width: 980px) {
        .ob-step {
            grid-template-columns: minmax(0, 1fr);
            gap: 28px;
            padding: 24px 22px 40px;
            align-items: start;
        }

        .ob-copy {
            max-width: 36rem;
            width: 100%;
            margin: 0 auto;
        }

        .ob-title {
            font-size: clamp(2.2rem, 7vw, 3.2rem);
        }

        .ob-title.hero {
            max-width: none;
            font-size: clamp(2.5rem, 9vw, 3.8rem);
        }

        .ob-stage {
            width: 100%;
            min-height: 0;
            padding-bottom: 8px;
        }

        .ob-welcome-stage {
            min-height: 360px;
        }

        .ob-wl-field {
            height: 260px;
        }

        .ob-inline {
            grid-template-columns: minmax(0, 1fr);
            gap: 14px;
        }

        .ob-player-card,
        .ob-library-card,
        .ob-console-card,
        .ob-xp,
        .ob-preview-wrap,
        .ob-teaser {
            width: min(100%, 460px);
        }

        .ob-progress {
            width: clamp(90px, 24vw, 170px);
        }
    }

    @media (max-width: 600px) {
        .ob-chrome {
            flex-basis: calc(52px + var(--safe-top));
            gap: 12px;
            padding: var(--safe-top) 16px 0;
        }

        .ob-brand span {
            display: none;
        }

        .ob-step-count {
            display: none;
        }

        .ob-step {
            padding: 18px 16px 32px;
            gap: 22px;
        }

        .ob-copy {
            gap: 18px;
        }

        /* No eyebrow on the phone: the headline carries the step. */
        .ob-eyebrow {
            display: none;
        }

        .ob-title,
        .ob-title.hero {
            font-family: var(--font-display);
            font-weight: 500;
            letter-spacing: -0.02em;
        }

        .ob-label,
        .ob-color-title,
        .ob-xp-lock,
        .ob-teaser-state {
            font-size: 11.5px;
            font-weight: 500;
            letter-spacing: 0;
            text-transform: none;
            color: var(--text-secondary);
        }

        .ob-lede {
            margin-top: -6px;
        }

        .ob-footer {
            flex-basis: calc(68px + var(--safe-bottom));
            gap: 10px;
            padding: 0 16px var(--safe-bottom);
        }

        /* Flat bars: a 16px backdrop blur over scrolling content re-blurs every frame. */
        .ob-chrome,
        .ob-footer {
            background: var(--bg-primary);
            backdrop-filter: none;
            -webkit-backdrop-filter: none;
        }

        .ob-footer-meta {
            display: none;
        }

        .ob-actions {
            width: 100%;
            justify-content: flex-end;
        }

        /* The primary action owns the remaining thumb width; Atrás stays compact. */
        .ob-btn-primary {
            flex: 1 1 auto;
            justify-content: center;
        }

        .ob-btn-ghost {
            padding: 0 14px;
        }

        .ob-segmented button {
            min-height: 44px;
            height: auto;
            white-space: normal;
            line-height: 1.2;
        }

        /* 44px hit areas on the first screens a phone user meets. */
        .ob-btn,
        .ob-btn-primary {
            min-height: 44px;
        }

        .ob-dot {
            width: 44px;
            height: 44px;
        }

        .ob-dot span {
            width: 21px;
            height: 21px;
        }

        .ob-dot-sm,
        .ob-dot-more {
            width: 44px;
            height: 44px;
        }

        .ob-dot-sm span {
            width: 21px;
            height: 21px;
        }

        .ob-xp-tab {
            height: 44px;
            padding: 0 10px;
        }

        .ob-int-sync-body {
            flex-direction: column-reverse;
            align-items: flex-start;
        }

        .ob-int-qr {
            align-self: center;
        }

        .ob-player-controls {
            gap: 18px;
        }

        .ob-wl-field {
            height: 220px;
        }

        .ob-library-card {
            padding: 12px;
        }

        .ob-grid {
            gap: 7px;
        }

        .ob-plan {
            grid-template-columns: 18px minmax(0, 1fr);
        }

        .ob-plan-state {
            grid-column: 2;
            margin-top: 2px;
        }

        .ob-summary-row {
            grid-template-columns: 64px minmax(0, 1fr) auto;
            padding: 10px 12px;
        }

        .ob-teaser-tabs {
            display: none;
        }

        .ob-live-pill {
            margin-left: 0;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .ob-scanbar span,
        .ob-spin {
            animation-duration: 0.01ms;
            animation-iteration-count: 1;
        }

        /* Entrances are from-only; without them the base CSS is the final frame. */
        .ob-wl-drop,
        .ob-wl-lyric,
        .ob-wl-row,
        .ob-wl-play-fill,
        .ob-xp-int,
        .ob-xp-intro,
        .ob-xp-player-head .ob-demo-cover,
        .ob-xp-player-head .ob-now-copy,
        .ob-xp-play,
        .ob-lyric-body,
        .ob-lyric-body :global(.synced-viewport),
        .ob-lyric-body :global(.lyric-line),
        .ob-lyric-body :global(.word),
        .ob-fan,
        .ob-player-card,
        .ob-player-head > :global(.cover-art),
        .ob-player-head > .ob-demo-cover,
        .ob-player-progress span,
        .ob-player-controls,
        .ob-library-card,
        .ob-lib-head,
        .ob-grid > .ob-grid-tile,
        .ob-grid > .ob-demo-cover,
        .ob-console-card,
        .ob-meter span,
        .ob-teaser,
        .ob-teaser-chrome,
        .ob-teaser-hero,
        .ob-shelf-slot,
        .ob-teaser-player,
        .ob-color-panel,
        .ob-color-grid .ob-dot-sm,
        .ob-dot.on span {
            animation: none !important;
        }
    }
</style>
