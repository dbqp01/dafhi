(() => {
    'use strict';

    const TAU = Math.PI * 2;
    const PARAMS = new URLSearchParams(location.search);
    const DEMO = PARAMS.has('demo');
    const REDUCED = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const clamp01 = (value) => Math.max(0, Math.min(1, Number(value) || 0));
    const byId = (id) => document.getElementById(id);

    const el = {
        stage: byId('stage'),
        grain: byId('grain'),
        field: byId('field'),
        brandRotor: byId('brand-rotor'),
        brandMark: byId('brand-mark'),
        aura: byId('aura'),
        cStage: byId('c-stage'),
        cRotor: byId('c-rotor'),
        cInnerRotor: byId('c-inner-rotor'),
        spindle: byId('spindle'),
        cRibbon: byId('c-ribbon'),
        cHit: byId('c-hit'),
        cProgressGroup: byId('c-progress-group'),
        cProgress: byId('c-progress'),
        cProgressGlow: byId('c-progress-glow'),
        cProgressUnder: byId('c-progress-under'),
        cDot: byId('c-dot'),
        cHalo: byId('c-halo'),
        ribbonA: byId('ribbon-a'),
        ribbonB: byId('ribbon-b'),
        cStop1: byId('c-stop-1'),
        cStop2: byId('c-stop-2'),
        cStop3: byId('c-stop-3'),
        coverBtn: byId('cover-btn'),
        cover: byId('cover'),
        sleeveSheen: byId('sleeve-sheen'),
        title: byId('title'),
        artist: byId('artist'),
        meta: byId('meta'),
        trackIndex: byId('track-index'),
        trackQuality: byId('track-quality'),
        song: byId('song'),
        lyrics: byId('lyrics'),
        lyricWindow: byId('lyric-window'),
    };

    const rotors = [
        { el: el.cRotor, duration: 8_000, direction: 1, spin: null, settle: null },
        { el: el.cInnerRotor, duration: 13_000, direction: -1, spin: null, settle: null },
    ];

    // ---------- colour ----------

    const palette = { c1: '#c96a3f', c2: '#2c7b74', c3: '#caa96a', accent: '#e8c18f' };

    function hexToRgb(hex) {
        if (typeof hex !== 'string') return null;
        let value = hex.trim().replace(/^#/, '');
        if (value.length === 8) value = value.slice(-6);
        if (value.length === 3) {
            value = value
                .split('')
                .map((part) => part + part)
                .join('');
        }
        if (!/^[0-9a-f]{6}$/i.test(value)) return null;
        return {
            r: parseInt(value.slice(0, 2), 16),
            g: parseInt(value.slice(2, 4), 16),
            b: parseInt(value.slice(4, 6), 16),
        };
    }

    function rgbToHex({ r, g, b }) {
        const part = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0');
        return `#${part(r)}${part(g)}${part(b)}`;
    }

    function mixHex(a, b, amount) {
        const ca = hexToRgb(a);
        const cb = hexToRgb(b);
        if (!ca || !cb) return a;
        return rgbToHex({
            r: ca.r + (cb.r - ca.r) * amount,
            g: ca.g + (cb.g - ca.g) * amount,
            b: ca.b + (cb.b - ca.b) * amount,
        });
    }

    function rgbToHsl(c) {
        const r = c.r / 255;
        const g = c.g / 255;
        const b = c.b / 255;
        const max = Math.max(r, g, b);
        const min = Math.min(r, g, b);
        const l = (max + min) / 2;
        if (max === min) return [0, 0, l];
        const d = max - min;
        const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
        let h;
        if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
        else if (max === g) h = ((b - r) / d + 2) / 6;
        else h = ((r - g) / d + 4) / 6;
        return [h * 360, s, l];
    }

    function hslToRgb(h, s, l) {
        const hue = (((h % 360) + 360) % 360) / 360;
        if (s === 0) {
            const v = Math.round(l * 255);
            return { r: v, g: v, b: v };
        }
        const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
        const p = 2 * l - q;
        const channel = (t) => {
            let value = t;
            if (value < 0) value += 1;
            if (value > 1) value -= 1;
            if (value < 1 / 6) return p + (q - p) * 6 * value;
            if (value < 1 / 2) return q;
            if (value < 2 / 3) return p + (q - p) * (2 / 3 - value) * 6;
            return p;
        };
        return {
            r: Math.round(channel(hue + 1 / 3) * 255),
            g: Math.round(channel(hue) * 255),
            b: Math.round(channel(hue - 1 / 3) * 255),
        };
    }

    /** Cover colour with a hue turn — the app's synesthesia spreads each band. */
    function tint(colour, hueShift, satBoost, lightBoost) {
        const [h, s, l] = rgbToHsl(colour);
        if (s < 0.06) return colour;
        return hslToRgb(
            h + hueShift,
            Math.min(0.92, Math.max(0.42, s * satBoost)),
            Math.min(0.64, Math.max(0.36, l * lightBoost)),
        );
    }

    function rgba(hex, alpha) {
        const rgb = hexToRgb(hex);
        if (!rgb) return `rgba(255, 255, 255, ${alpha})`;
        return `rgba(${rgb.r}, ${rgb.g}, ${rgb.b}, ${alpha})`;
    }

    function luminance(hex) {
        const rgb = hexToRgb(hex);
        if (!rgb) return 0;
        return (rgb.r * 0.2126 + rgb.g * 0.7152 + rgb.b * 0.0722) / 255;
    }

    function usableColor(hex) {
        const rgb = hexToRgb(hex);
        if (!rgb) return null;
        if (rgb.r + rgb.g + rgb.b < 18) return null;
        return rgbToHex(rgb);
    }

    function readableAccent(hex) {
        let colour = hex;
        for (let i = 0; i < 7 && luminance(colour) < 0.5; i += 1) {
            colour = mixHex(colour, '#ffffff', 0.24);
        }
        return colour;
    }

    function setPalette(c1, c2, c3) {
        palette.c1 = usableColor(c1) || palette.c1;
        palette.c2 = usableColor(c2) || palette.c2;
        palette.c3 = usableColor(c3) || palette.c3;
        palette.accent = readableAccent(palette.c1);

        const style = document.documentElement.style;
        style.setProperty('--c1', palette.c1);
        style.setProperty('--c2', palette.c2);
        style.setProperty('--c3', palette.c3);
        style.setProperty('--accent', palette.accent);

        const rgb1 = hexToRgb(palette.c1);
        const rgb2 = hexToRgb(palette.c2);
        const rgbAccent = hexToRgb(palette.accent);
        if (rgb1) style.setProperty('--c1-rgb', `${rgb1.r} ${rgb1.g} ${rgb1.b}`);
        if (rgb2) style.setProperty('--c2-rgb', `${rgb2.r} ${rgb2.g} ${rgb2.b}`);
        if (rgbAccent) style.setProperty('--accent-rgb', `${rgbAccent.r} ${rgbAccent.g} ${rgbAccent.b}`);

        // The SVG gradient cannot read the custom properties in every WebView:
        // write the stops directly too.
        if (el.cStop1) el.cStop1.setAttribute('stop-color', palette.c2);
        if (el.cStop2) el.cStop2.setAttribute('stop-color', palette.c1);
        if (el.cStop3) el.cStop3.setAttribute('stop-color', palette.accent);

        view.fieldColours.target = [
            hexToRgb(palette.c2) || view.fieldColours.target[0],
            hexToRgb(palette.c1) || view.fieldColours.target[1],
            hexToRgb(palette.accent) || view.fieldColours.target[2],
        ];
    }

    function setPaletteFrom(colors) {
        const usable = colors.map(usableColor).filter(Boolean);
        if (!usable.length) return false;
        const first = usable[0];
        const second = usable[1] || mixHex(first, '#ffffff', 0.18);
        const third = usable[2] || mixHex(first, '#000000', 0.34);
        setPalette(first, second, third);
        return true;
    }

    function bridgeAccent(hex) {
        if (view.coloursFromCover) return;
        const colour = usableColor(hex);
        if (!colour) return;
        const rgb = hexToRgb(colour);
        const spread = Math.max(rgb.r, rgb.g, rgb.b) - Math.min(rgb.r, rgb.g, rgb.b);
        if (spread < 20) return;
        setPalette(colour, palette.c2, palette.c3);
    }

    // ---------- state ----------

    const view = {
        media: { title: '', artist: '', albumTitle: '', albumArtist: '', genres: [] },
        bridge: null,
        bridgeAt: 0,
        coloursFromCover: false,
        we: { playback: 0, position: 0, duration: 0, at: 0 },
        demo: null,
        track: null,
        trackKey: '',
        lyrics: null,
        lyricsKey: '',
        lyricsMiss: new Set(),
        wantLyrics: null,
        lyricsGen: 0,
        lyricsTries: 0,
        lastLyricsProbe: 0,
        rendered: [],
        activeLine: -2,
        audio: new Float32Array(128),
        audioSeen: false,
        levels: { low: 0, mid: 0, high: 0, kick: 0, pan: 0 },
        kick: 0,
        kickBase: 0,
        lastKickAt: 0,
        audioAt: 0,
        coverSrc: '',
        coverGen: 0,
        ribbonLayer: 0,
        lastState: '',
        lastSeal: -1,
        progressOn: false,
        lastElapsed: '',
        lastDuration: '',
        lastVolume: -1,
        lastMuted: null,
        lastPlaying: null,
        lastControls: null,
        isPlaying: false,
        lastStyleAt: 0,
        lastFieldAt: 0,
        lastAuraAt: 0,
        energy: 0,
        boostUntil: 0,
        rotorRate: 1,
        brandLive: false,
        brandSpin: null,
        brandSettle: null,
        fieldColours: {
            current: [
                { r: 44, g: 123, b: 116 },
                { r: 201, g: 106, b: 63 },
                { r: 232, g: 193, b: 143 },
            ],
            target: [
                { r: 44, g: 123, b: 116 },
                { r: 201, g: 106, b: 63 },
                { r: 232, g: 193, b: 143 },
            ],
        },
        seekAriaMax: -1,
        seekAriaNow: -1,
        seeking: false,
        seekMs: 0,
        volumeDrag: false,
        pendingSeek: null,
        pendingPlay: null,
        pendingVolume: null,
        rememberedVolume: 0.8,
        swapTimer: 0,
    };

    const wave = {
        w: 0,
        h: 0,
        dpr: 1,
        phase: 0,
        level: 0,
        hover: false,
        drag: false,
    };

    const pointer = { x: 0, y: 0, tx: 0, ty: 0 };
    const field = { parX: 0, parY: 0, axisX: 0, axisY: 0, particles: [] };

    const BG_STORAGE_KEY = 'ciacco.wp.bg';
    const initialBg = (() => {
        const fromUrl = PARAMS.get('bg');
        if (fromUrl === 'rorschach' || fromUrl === 'synesthesia') return fromUrl;
        try {
            const saved = localStorage.getItem(BG_STORAGE_KEY);
            if (saved === 'rorschach' || saved === 'synesthesia') return saved;
        } catch {
            // Private/restricted WebView storage.
        }
        return 'synesthesia';
    })();

    const cfg = {
        fxIntensity: Math.max(0.2, Math.min(2, Number(PARAMS.get('intensity')) || 1)),
        fxSpeed: Math.max(0.2, Math.min(2.5, Number(PARAMS.get('speed')) || 1)),
        audioReactivity: Math.max(0, Math.min(2, Number(PARAMS.get('reactivity') ?? 1))),
        fpsLimit: Math.max(0, Number(PARAMS.get('fps')) || 0),
        mouseParallax: PARAMS.get('mouse') === '1' || PARAMS.get('mouse') === 'true',
        lyricsBlur: PARAMS.get('blur') !== '0',
        showAura: PARAMS.get('aura') !== '0',
        pausedByWe: false,
    };

    function applyConfigToDom() {
        el.stage.dataset.lyricsBlur = cfg.lyricsBlur ? 'true' : 'false';
        el.stage.dataset.showAura = cfg.showAura ? 'true' : 'false';
        if (!cfg.mouseParallax) {
            pointer.tx = 0;
            pointer.ty = 0;
        }
    }

    function applyUserProperties(properties) {
        if (!properties) return;
        const rawBg = properties.bg_mode?.value ?? properties.background_mode?.value;
        if (rawBg === 'rorschach' || rawBg === 'synesthesia') {
            setBgMode(rawBg, false);
        }
        if (properties.fx_intensity?.value != null) {
            cfg.fxIntensity = Math.max(0.2, Math.min(2, Number(properties.fx_intensity.value) || 1));
        }
        if (properties.fx_speed?.value != null) {
            cfg.fxSpeed = Math.max(0.2, Math.min(2.5, Number(properties.fx_speed.value) || 1));
        }
        if (properties.audio_reactivity?.value != null) {
            cfg.audioReactivity = Math.max(0, Math.min(2, Number(properties.audio_reactivity.value)));
        }
        if (properties.fps_limit?.value != null) {
            cfg.fpsLimit = Math.max(0, Number(properties.fps_limit.value) || 0);
        }
        if (properties.mouse_parallax?.value != null) {
            cfg.mouseParallax = Boolean(properties.mouse_parallax.value);
        }
        if (properties.lyrics_blur?.value != null) {
            cfg.lyricsBlur = Boolean(properties.lyrics_blur.value);
        }
        if (properties.show_aura?.value != null) {
            cfg.showAura = Boolean(properties.show_aura.value);
        }
        applyConfigToDom();
    }

    window.wallpaperPropertyListener = {
        applyUserProperties,
        setPaused(isPaused) {
            cfg.pausedByWe = Boolean(isPaused);
            if (!cfg.pausedByWe) lastFrame = 0;
        },
    };

    const bgState = {
        mode: initialBg,
        mix: initialBg === 'rorschach' ? 1 : 0, // 0 = synesthesia, 1 = rorschach
        targetMix: initialBg === 'rorschach' ? 1 : 0,
        time: 0,
        morphTime: 0,
        bassDuck: 0,
        ambientGain: 0.85,
        orbs: [],
        sustainedVoice: null,
        bandCeiling: [0.22, 0.2, 0.16],
        liveNorm: [0, 0, 0],
        fastBase: [0, 0, 0],
        cooldown: [0, 0, 0],
        kickEnv: 0,
        prevRawKick: 0,
        sleeveKick: 0,
        rulePhase: 0,
    };

    function setBgMode(mode, persist = true) {
        if (mode !== 'synesthesia' && mode !== 'rorschach') return;
        bgState.mode = mode;
        bgState.targetMix = mode === 'rorschach' ? 1 : 0;
        if (REDUCED) bgState.mix = bgState.targetMix;
        el.stage.dataset.bg = mode;
        if (persist) {
            try {
                localStorage.setItem(BG_STORAGE_KEY, mode);
            } catch {
                // Ignore storage errors in sandboxed embeds.
            }
        }
    }

    function triggerSheen() {
        if (REDUCED || !el.sleeveSheen) return;
        el.sleeveSheen.classList.remove('is-sweeping');
        void el.sleeveSheen.offsetWidth;
        el.sleeveSheen.classList.add('is-sweeping');
    }

    function nudgeCtrl(btn, cls) {
        if (REDUCED || !btn) return;
        btn.classList.remove(cls);
        void btn.offsetWidth;
        btn.classList.add(cls);
    }

    function spawnPlayRing() {
        if (REDUCED || !el.play) return;
        const ring = document.createElement('span');
        ring.className = 'play-beat-ring';
        ring.setAttribute('aria-hidden', 'true');
        el.play.appendChild(ring);
        const cleanup = () => ring.remove();
        ring.addEventListener('animationend', cleanup, { once: true });
        setTimeout(cleanup, 900);
    }

    // ---------- demo ----------

    const DEMO_TEXTS = [
        'La ciudad se derrite en color',
        'el bajo dibuja mi habitación',
        'cada luz tiene un sabor',
        'y cada sombra una canción',
        'no sé si es la noche o tu voz',
        'pintando el silencio de neón',
        'la luna en la ventana, de cobre',
        'un tren que no llega a la estación',
        'los platos se enfrían en la mesa',
        'y el tiempo se derrama en el café',
        'los cables cantan en la esquina',
        'la noche se descose por el borde',
        'tu voz en la radio del vecino',
        'las persianas filtran el compás',
        'la lluvia marca el contratiempo',
        'el barrio duerme con un ojo abierto',
        'y el mundo gira un poco más lento',
        'hasta que el sol nos pida la hora',
    ];

    function createDemo() {
        const duration = 322_000;
        const lines = [];
        let start = 30_000;
        let index = 0;
        while (start < duration - 4_000) {
            const text = DEMO_TEXTS[index % DEMO_TEXTS.length];
            const words = text.split(' ').filter(Boolean);
            const step = 11_500 / words.length;
            lines.push({
                t: start,
                text,
                words: words.map((word, wordIndex) => ({
                    t: start + wordIndex * step,
                    e: start + (wordIndex + 1) * step - 180,
                    w: word,
                    synthetic: false,
                })),
            });
            start += 15_500;
            index += 1;
        }
        return {
            duration,
            position: 37_000,
            playing: true,
            volume: 0.82,
            track: {
                title: 'Luz de sodio',
                artistLine: 'Ciacco',
                album: 'Maqueta 04',
                genres: ['ambient', 'neoclásico'],
                year: 2026,
                trackNumber: 4,
                trackCount: 9,
                discNumber: 1,
                discCount: 1,
                durationMs: duration,
                bitRate: 1411,
                sampleRate: 96000,
                mimeType: 'audio/flac',
                fileName: '04 luz de sodio.flac',
            },
            lyrics: {
                trackKey: 'demo',
                synced: true,
                source: 'maqueta',
                hasWordTiming: true,
                text: lines.map((line) => line.text).join('\n'),
                lines,
            },
        };
    }

    if (DEMO) {
        view.demo = createDemo();
        setPalette('#d97a43', '#2f7d78', '#caa96a');
    }

    // ---------- cover art ----------

    function makeCoverArt() {
        const size = 900;
        const canvas = document.createElement('canvas');
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });

        const sky = ctx.createLinearGradient(0, 0, 0, size);
        sky.addColorStop(0, mixHex(palette.c2, '#000000', 0.74));
        sky.addColorStop(0.46, mixHex(palette.c2, '#000000', 0.36));
        sky.addColorStop(0.72, mixHex(palette.c1, '#000000', 0.38));
        sky.addColorStop(1, mixHex(palette.c1, '#000000', 0.74));
        ctx.fillStyle = sky;
        ctx.fillRect(0, 0, size, size);

        const sunX = size * 0.62;
        const sunY = size * 0.58;
        const sun = ctx.createRadialGradient(sunX, sunY, size * 0.01, sunX, sunY, size * 0.44);
        sun.addColorStop(0, mixHex(palette.accent, '#ffffff', 0.72));
        sun.addColorStop(0.16, palette.accent);
        sun.addColorStop(0.38, palette.c1);
        sun.addColorStop(0.68, rgba(palette.c1, 0.5));
        sun.addColorStop(1, rgba(palette.c1, 0));
        ctx.fillStyle = sun;
        ctx.fillRect(0, 0, size, size);

        ctx.save();
        for (let i = 0; i < 5; i += 1) {
            ctx.beginPath();
            ctx.arc(sunX, sunY, size * (0.28 + i * 0.052), 0, TAU);
            ctx.strokeStyle = rgba(i === 0 ? palette.accent : palette.c3, 0.28 - i * 0.04);
            ctx.lineWidth = size * (i === 0 ? 0.006 : 0.0016);
            ctx.stroke();
        }
        ctx.beginPath();
        ctx.arc(sunX, sunY, size * 0.4, Math.PI * 1.06, Math.PI * 1.8);
        ctx.strokeStyle = rgba(palette.accent, 0.9);
        ctx.lineWidth = size * 0.008;
        ctx.lineCap = 'round';
        ctx.stroke();
        ctx.restore();

        const horizon = size * 0.73;
        ctx.fillStyle = rgba(mixHex(palette.c2, '#000000', 0.78), 0.94);
        ctx.beginPath();
        ctx.moveTo(0, size);
        ctx.lineTo(0, horizon);
        ctx.bezierCurveTo(size * 0.22, horizon - size * 0.055, size * 0.48, horizon + size * 0.045, size * 0.7, horizon - size * 0.01);
        ctx.bezierCurveTo(size * 0.85, horizon - size * 0.045, size, horizon - size * 0.015, size, horizon - size * 0.025);
        ctx.lineTo(size, size);
        ctx.closePath();
        ctx.fill();

        ctx.save();
        ctx.globalCompositeOperation = 'lighter';
        for (let i = 0; i < 8; i += 1) {
            const y = horizon + size * (0.035 + i * 0.024);
            ctx.beginPath();
            ctx.moveTo(sunX - size * (0.16 - i * 0.016), y);
            ctx.lineTo(sunX + size * (0.16 - i * 0.016), y);
            ctx.strokeStyle = rgba(palette.accent, 0.2 - i * 0.02);
            ctx.lineWidth = size * 0.002;
            ctx.stroke();
        }
        ctx.restore();

        ctx.fillStyle = rgba('#f6f1e6', 0.94);
        ctx.font = '400 74px "Palatino Linotype", "Book Antiqua", Georgia, serif';
        ctx.textBaseline = 'alphabetic';
        ctx.fillText('Luz de sodio', size * 0.075, size * 0.17);
        ctx.fillStyle = rgba('#f6f1e6', 0.55);
        ctx.font = '400 22px "Segoe UI", system-ui, sans-serif';
        ctx.fillText('Ciacco', size * 0.078, size * 0.215);

        const vignette = ctx.createRadialGradient(size / 2, size / 2, size * 0.32, size / 2, size / 2, size * 0.8);
        vignette.addColorStop(0, rgba('#000000', 0));
        vignette.addColorStop(1, rgba('#000000', 0.38));
        ctx.fillStyle = vignette;
        ctx.fillRect(0, 0, size, size);

        const noise = document.createElement('canvas');
        noise.width = 180;
        noise.height = 180;
        const noiseCtx = noise.getContext('2d');
        const data = noiseCtx.createImageData(180, 180);
        for (let i = 0; i < data.data.length; i += 4) {
            const value = Math.random() * 255;
            data.data[i] = value;
            data.data[i + 1] = value;
            data.data[i + 2] = value;
            data.data[i + 3] = 18;
        }
        noiseCtx.putImageData(data, 0, 0);
        ctx.fillStyle = ctx.createPattern(noise, 'repeat');
        ctx.fillRect(0, 0, size, size);

        return canvas.toDataURL('image/jpeg', 0.92);
    }

    // Bake the SVG blur/saturation once per track: a live SVG filter inside the
    // rotating C is re-rasterized every frame and costs ~6 ms at 1080p.
    function ribbonTexture(img) {
        const size = 1024;
        const off = document.createElement('canvas');
        off.width = size;
        off.height = size;
        const ctx = off.getContext('2d');
        if (!ctx) return null;
        try {
            ctx.filter = 'blur(3px) saturate(1.9) brightness(1.22)';
            ctx.drawImage(img, 0, 0, size, size);
        } catch {
            return null;
        }
        return off.toDataURL('image/jpeg', 0.9);
    }

    function setRibbonImage(src) {
        if (!src) {
            el.ribbonA.classList.remove('is-on');
            el.ribbonB.classList.remove('is-on');
            return;
        }
        const next = view.ribbonLayer === 0 ? el.ribbonB : el.ribbonA;
        const prev = view.ribbonLayer === 0 ? el.ribbonA : el.ribbonB;
        let settled = false;
        const show = () => {
            if (settled) return;
            settled = true;
            next.classList.add('is-on');
            prev.classList.remove('is-on');
            view.ribbonLayer = view.ribbonLayer === 0 ? 1 : 0;
        };
        const fail = () => {
            settled = true;
            next.classList.remove('is-on');
        };
        next.addEventListener('load', show, { once: true });
        next.addEventListener('error', fail, { once: true });
        next.setAttribute('href', src);
        next.setAttributeNS('http://www.w3.org/1999/xlink', 'href', src);
        // Data URLs can already be decoded before the listener is attached.
        setTimeout(() => {
            if (!settled) show();
        }, 900);
    }

    function extractCoverPalette(img) {
        try {
            const S = 40;
            const off = document.createElement('canvas');
            off.width = S;
            off.height = S;
            const ctx = off.getContext('2d', { willReadFrequently: true });
            if (!ctx) return null;
            ctx.drawImage(img, 0, 0, S, S);
            const data = ctx.getImageData(0, 0, S, S).data;
            const buckets = Array.from({ length: 24 }, () => ({
                score: 0,
                hSin: 0,
                hCos: 0,
                sSum: 0,
                lSum: 0,
            }));
            let colorful = 0;
            let opaque = 0;
            for (let i = 0; i < data.length; i += 4) {
                if (data[i + 3] < 128) continue;
                opaque += 1;
                const r = data[i];
                const g = data[i + 1];
                const b = data[i + 2];
                const spread = (Math.max(r, g, b) - Math.min(r, g, b)) / 255;
                const [h, s, l] = rgbToHsl({ r, g, b });
                if (l < 0.06 || l > 0.94 || spread < 0.14) continue;
                colorful += 1;
                const idx = Math.floor(h / 15) % 24;
                const weight = (0.35 + s * 1.45) * (1 - Math.abs(l - 0.5) * 0.85);
                const rad = (h * Math.PI) / 180;
                const bkt = buckets[idx];
                bkt.score += weight;
                bkt.hSin += Math.sin(rad) * weight;
                bkt.hCos += Math.cos(rad) * weight;
                bkt.sSum += s * weight;
                bkt.lSum += l * weight;
            }
            if (colorful < 16 || colorful * 100 < opaque * 5) return null;
            const candidates = buckets
                .filter((b) => b.score > 0.4)
                .map((b) => {
                    let h = (Math.atan2(b.hSin, b.hCos) * 180) / Math.PI;
                    if (h < 0) h += 360;
                    const s = Math.min(0.94, Math.max(0.32, b.sSum / b.score));
                    const l = Math.min(0.62, Math.max(0.36, b.lSum / b.score));
                    return { h, s, l, score: b.score };
                })
                .sort((a, b) => b.score - a.score);
            const picked = [];
            for (const c of candidates) {
                const tooClose = picked.some((p) => {
                    const diff = Math.abs(p.h - c.h);
                    return Math.min(diff, 360 - diff) < 24;
                });
                if (!tooClose) picked.push(c);
                if (picked.length >= 3) break;
            }
            if (!picked.length) return null;
            return picked.map((p) => rgbToHex(hslToRgb(p.h, p.s, p.l)));
        } catch {
            return null;
        }
    }

    function setCover(src) {
        if (src === view.coverSrc) return;
        view.coverSrc = src;
        const generation = ++view.coverGen;

        if (!src) {
            el.cover.classList.remove('is-on');
            el.cover.removeAttribute('src');
            setRibbonImage('');
            uploadCoverTexture(null);
            return;
        }

        const loader = new Image();
        loader.onload = () => {
            if (generation !== view.coverGen) return;
            el.cover.src = src;
            requestAnimationFrame(() => {
                if (generation !== view.coverGen) return;
                el.cover.classList.add('is-on');
                triggerSheen();
            });
            setRibbonImage(ribbonTexture(loader) || src);
            uploadCoverTexture(loader);
            const extracted = extractCoverPalette(loader);
            if (extracted && extracted.length) {
                setPaletteFrom(extracted);
                view.coloursFromCover = true;
            }
        };
        loader.onerror = () => {
            if (generation !== view.coverGen) return;
            el.cover.classList.remove('is-on');
        };
        loader.src = src;
    }

    if (DEMO) setCover(makeCoverArt());

    // ---------- Wallpaper Engine ----------

    function toGenres(raw) {
        if (Array.isArray(raw)) return raw.filter(Boolean).map(String);
        if (typeof raw === 'string') {
            return raw
                .split(/[,/]/)
                .map((part) => part.trim())
                .filter(Boolean);
        }
        return [];
    }

    function onMediaProperties(properties) {
        if (!properties) return;
        view.media = {
            title: properties.title || '',
            artist: properties.artist || '',
            albumTitle: properties.albumTitle || '',
            albumArtist: properties.albumArtist || '',
            genres: toGenres(properties.genres),
        };
    }

    function onThumbnail(thumbnail) {
        if (!thumbnail) return;
        if (thumbnail.thumbnail) setCover(thumbnail.thumbnail);
        const applied = setPaletteFrom([
            thumbnail.primaryColor,
            thumbnail.secondaryColor,
            thumbnail.tertiaryColor,
        ]);
        if (applied) view.coloursFromCover = true;
    }

    function onPlayback(playback) {
        const next = playback && typeof playback.state === 'number' ? playback.state : 0;
        if (view.we.playback === 1) {
            view.we.position += performance.now() - view.we.at;
        }
        view.we.playback = next;
        view.we.at = performance.now();
    }

    function onTimeline(timeline) {
        if (!timeline) return;
        view.we.position = Math.max(0, (Number(timeline.position) || 0) * 1000);
        view.we.duration = Math.max(0, (Number(timeline.duration) || 0) * 1000);
        view.we.at = performance.now();
    }

    function onAudio(data) {
        const values = Array.isArray(data) ? data : data && data.audio;
        if (!values || !values.length) return;
        const count = Math.min(128, values.length);
        for (let i = 0; i < count; i += 1) {
            view.audio[i] = Math.max(0, Number(values[i]) || 0);
        }
        view.audioSeen = true;
        view.audioAt = performance.now();
    }

    function registerWallpaperEngine() {
        if (typeof window.wallpaperRegisterMediaPropertiesListener === 'function') {
            window.wallpaperRegisterMediaPropertiesListener(onMediaProperties);
        }
        if (typeof window.wallpaperRegisterMediaThumbnailListener === 'function') {
            window.wallpaperRegisterMediaThumbnailListener(onThumbnail);
        }
        if (typeof window.wallpaperRegisterMediaPlaybackListener === 'function') {
            window.wallpaperRegisterMediaPlaybackListener(onPlayback);
        }
        if (typeof window.wallpaperRegisterMediaTimelineListener === 'function') {
            window.wallpaperRegisterMediaTimelineListener(onTimeline);
        }
        if (typeof window.wallpaperRegisterAudioListener === 'function') {
            window.wallpaperRegisterAudioListener(onAudio);
        }
    }

    // ---------- bridge ----------

    function freshLive() {
        const live = view.bridge;
        if (!live) return null;
        if (Date.now() - (Number(live.updatedAt) || 0) > 8000) return null;
        if (performance.now() - view.bridgeAt > 8000) return null;
        return live;
    }

    function fromLive(track) {
        return {
            title: track.title || track.fileName || '',
            artistLine: (track.artists || []).filter(Boolean).join(', ') || 'Artista desconocido',
            album: track.album || '',
            genres: toGenres(track.genres),
            year: Number(track.year) || 0,
            trackNumber: Number(track.trackNumber) || 0,
            trackCount: Number(track.trackCount) || 0,
            discNumber: Number(track.discNumber) || 0,
            discCount: Number(track.discCount) || 0,
            durationMs: Number(track.durationMs) || 0,
            bitRate: Number(track.bitRate) || 0,
            sampleRate: Number(track.sampleRate) || 0,
            mimeType: track.mimeType || '',
            fileName: track.fileName || '',
        };
    }

    function mediaTrack() {
        const media = view.media;
        return {
            title: media.title || '',
            artistLine: media.artist || media.albumArtist || '',
            album: media.albumTitle || '',
            genres: media.genres,
            year: 0,
            trackNumber: 0,
            trackCount: 0,
            discNumber: 0,
            discCount: 0,
            durationMs: 0,
            bitRate: 0,
            sampleRate: 0,
            mimeType: '',
            fileName: '',
        };
    }

    function mediaKey(track) {
        return `we:${track.title}|${track.artistLine}|${track.album}`;
    }

    function computeSnapshot(now) {
        if (view.demo) {
            const demo = view.demo;
            return {
                track: demo.track,
                playing: demo.playing,
                paused: !demo.playing,
                position: demo.position,
                duration: demo.duration,
                volume: demo.volume,
                key: 'demo',
            };
        }

        const live = freshLive();
        if (live) {
            if (!live.track) {
                return {
                    track: null,
                    playing: false,
                    paused: false,
                    position: 0,
                    duration: 0,
                    volume: Number(live.volume) || 0,
                    key: 'live:idle',
                };
            }
            const track = fromLive(live.track);
            const duration = Number(live.durationMs) || track.durationMs || 0;
            let position = Number(live.positionMs) || 0;
            if (live.playing) position += now - view.bridgeAt;
            if (duration > 0) position = Math.min(position, duration);
            return {
                track,
                playing: Boolean(live.playing),
                paused: Boolean(live.paused),
                position: Math.max(0, position),
                duration,
                volume: Number(live.volume) || 0,
                key: live.trackKey || 'live:unknown',
                artwork: live.artwork || '',
            };
        }

        const track = mediaTrack();
        const playing = view.we.playback === 1;
        const duration = view.we.duration || 0;
        let position = view.we.position + (playing ? now - view.we.at : 0);
        if (duration > 0) position = Math.min(position, duration);
        const hasTrack = Boolean(track.title || track.album);
        return {
            track: hasTrack ? track : null,
            playing,
            paused: view.we.playback === 2,
            position: Math.max(0, position),
            duration,
            volume: 0.8,
            key: hasTrack ? mediaKey(track) : 'we:idle',
        };
    }

    function snapshot(now) {
        const snap = computeSnapshot(now);
        const at = performance.now();
        if (view.pendingSeek && at < view.pendingSeek.until && view.pendingSeek.key === snap.key) {
            snap.position = Math.max(
                0,
                Math.min(view.pendingSeek.position, snap.duration || view.pendingSeek.position),
            );
        }
        if (view.pendingPlay && at < view.pendingPlay.until && view.pendingPlay.key === snap.key) {
            snap.playing = view.pendingPlay.playing;
            snap.paused = !view.pendingPlay.playing;
        }
        if (view.pendingVolume && at < view.pendingVolume.until) {
            snap.volume = view.pendingVolume.volume;
        }
        return snap;
    }

    function remoteInfo() {
        const live = freshLive();
        const remote = live && live.remote;
        if (!remote || !remote.port || !remote.token) return null;
        return remote;
    }

    function controlsEnabled() {
        return DEMO || Boolean(remoteInfo());
    }

    function send(action, extra) {
        const remote = remoteInfo();
        if (!remote) return false;
        const payload = JSON.stringify({ token: remote.token, action, ...extra });
        fetch(`http://127.0.0.1:${remote.port}/wallpaper`, {
            method: 'POST',
            mode: 'no-cors',
            headers: { 'Content-Type': 'text/plain' },
            body: payload,
        }).catch(() => {});
        return true;
    }

    function requestLyrics(key) {
        if (!key || view.wantLyrics === key || view.lyricsKey === key || view.lyricsMiss.has(key)) {
            return;
        }
        view.wantLyrics = key;
        view.lyricsTries = 0;
        view.lastLyricsProbe = performance.now();
        view.lyricsGen += 1;
        loadLyricsScript(key, view.lyricsGen);
    }

    function loadLyricsScript(key, generation) {
        if (generation !== view.lyricsGen) return;
        const script = document.createElement('script');
        script.src = `ciacco-lyrics.js?t=${Date.now()}`;
        script.onload = () => {
            script.remove();
            if (generation !== view.lyricsGen) return;
            const data = window.CIACCO_LYRICS;
            if (data && data.trackKey === key) {
                view.wantLyrics = null;
                if (view.trackKey === key) applyLyrics(data);
                return;
            }
            view.lyricsTries += 1;
            if (view.lyricsTries < 10) {
                setTimeout(() => loadLyricsScript(key, generation), 1200);
            } else {
                view.wantLyrics = null;
                if (view.trackKey === key) renderMessage('Sin letra para esta canción.', 'Sin letra');
            }
        };
        script.onerror = () => {
            script.remove();
            if (generation !== view.lyricsGen) return;
            view.lyricsTries += 1;
            if (view.lyricsTries < 6) {
                setTimeout(() => loadLyricsScript(key, generation), 2000);
            } else {
                view.wantLyrics = null;
            }
        };
        document.head.appendChild(script);
    }

    function startBridgePoll() {
        if (DEMO) return;
        const tick = () => {
            const script = document.createElement('script');
            script.src = `ciacco-live.js?t=${Date.now()}`;
            script.onload = () => {
                script.remove();
                const live = window.CIACCO_LIVE;
                if (!live || typeof live !== 'object') return;
                view.bridge = live;
                view.bridgeAt = performance.now();
                if (live.accent) bridgeAccent(live.accent);
                if (
                    live.trackKey &&
                    live.trackKey === view.trackKey &&
                    view.lyricsKey !== live.trackKey &&
                    !view.lyricsMiss.has(live.trackKey) &&
                    view.wantLyrics !== live.trackKey &&
                    performance.now() - view.lastLyricsProbe > 2500
                ) {
                    requestLyrics(live.trackKey);
                }
            };
            script.onerror = () => script.remove();
            document.head.appendChild(script);
        };
        tick();
        setInterval(tick, 1000);
    }

    // ---------- text ----------

    function setText(node, value) {
        if (node && node.textContent !== value) node.textContent = value;
    }

    function formatTime(ms) {
        const total = Math.max(0, Math.floor(ms / 1000));
        const hours = Math.floor(total / 3600);
        const minutes = Math.floor((total % 3600) / 60);
        const seconds = total % 60;
        if (hours > 0) {
            return `${hours}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
        }
        return `${minutes}:${String(seconds).padStart(2, '0')}`;
    }

    function qualityLabel(track) {
        const dot = track.fileName.lastIndexOf('.');
        const extension = dot >= 0 ? track.fileName.slice(dot + 1).toUpperCase() : '';
        let format = /^[A-Z0-9]{2,5}$/.test(extension) ? extension : '';
        if (!format) {
            const source = `${track.mimeType} ${track.fileName}`;
            if (/flac/i.test(source)) format = 'FLAC';
            else if (/mp3|mpeg/i.test(source)) format = 'MP3';
            else if (/aac|m4a|mp4/i.test(source)) format = 'AAC';
            else if (/ogg|opus/i.test(source)) format = 'Opus';
            else if (/wav/i.test(source)) format = 'WAV';
        }
        const parts = [];
        if (format) parts.push(format);
        if (track.sampleRate > 0) {
            const khz = track.sampleRate / 1000;
            parts.push(`${Number.isInteger(khz) ? khz : khz.toFixed(1)} kHz`);
        }
        if (track.bitRate > 0) parts.push(`${Math.round(track.bitRate)} kbps`);
        return parts.join(' ') || '';
    }

    function trackLabel(track) {
        const parts = [];
        if (track.discCount > 1) parts.push(`D${track.discNumber || 1}`);
        if (track.trackNumber > 0) {
            parts.push(
                track.trackCount > 0
                    ? `${track.trackNumber} / ${track.trackCount}`
                    : String(track.trackNumber),
            );
        }
        return parts.join(' ');
    }

    function sourceLabel(data) {
        if (!data || (!data.lines?.length && !data.text)) return 'Sin letra';
        if (!data.synced) return 'Letra sin sincronizar';
        const source = String(data.source || '').toLowerCase();
        if (source.includes('lrclib')) return 'Letra vía LRCLIB';
        if (source.includes('local') || source.includes('sidecar')) return 'Letra local';
        if (source.includes('align')) return 'Letra alineada en Ciacco';
        if (source.includes('maqueta') || source.includes('demo')) return 'Letra de la maqueta';
        return 'Letra sincronizada';
    }

    function restartSwap() {
        el.song.classList.remove('is-swapping');
        void el.song.offsetWidth;
        el.song.classList.add('is-swapping');
        boostRotors();
        triggerSheen();
        clearTimeout(view.swapTimer);
        view.swapTimer = setTimeout(() => el.song.classList.remove('is-swapping'), 760);
    }

    function applyTrack(snap) {
        view.trackKey = snap.key;
        view.track = snap.track;
        if (typeof snap.artwork === 'string') setCover(snap.artwork);
        view.lyricsGen += 1;
        view.wantLyrics = null;
        view.lyricsKey = '';
        view.lastLyricsProbe = 0;

        el.stage.dataset.idle = snap.track ? 'false' : 'true';

        if (!snap.track) {
            setText(el.title, 'Sin reproducción');
            setText(el.artist, 'Abrí Ciacco para escuchar tu biblioteca');
            setText(el.meta, '');
            setText(el.trackIndex, '');
            setText(el.trackQuality, '');
            el.title.classList.remove('is-long', 'is-xlong');
            el.title.removeAttribute('title');
            el.cover.alt = '';
            el.coverBtn.setAttribute('aria-label', 'Reproducir o pausar');
            setCover('');
            renderMessage('La letra de la canción aparece acá.', 'Sin letra');
            restartSwap();
            return;
        }

        const track = snap.track;
        const title = track.title || 'Sin título';
        setText(el.title, title);
        el.title.title = title;
        setText(el.artist, track.artistLine || 'Artista desconocido');
        setText(el.trackIndex, trackLabel(track) ? `Pista ${trackLabel(track)}` : 'En reproducción');
        setText(el.trackQuality, qualityLabel(track));
        const meta = [
            track.album,
            track.year > 0 ? String(track.year) : '',
            track.genres.filter(Boolean).slice(0, 2).join(', '),
        ]
            .filter(Boolean)
            .join(', ');
        setText(el.meta, meta);
        el.title.classList.toggle('is-long', title.length > 26 && title.length <= 48);
        el.title.classList.toggle('is-xlong', title.length > 48);
        el.cover.alt = track.album || title;

        if (view.demo) {
            applyLyrics(view.demo.lyrics);
        } else if (freshLive()) {
            if (view.lyricsMiss.has(snap.key)) {
                renderMessage('Sin letra para esta canción.', 'Sin letra');
            } else {
                renderMessage('Buscando letra…', 'Sin letra');
                requestLyrics(snap.key);
            }
        } else {
            renderMessage('Abrí Ciacco para ver la letra.', 'Sin letra');
        }

        restartSwap();
    }

    // ---------- lyrics ----------

    function clearLyrics() {
        cancelLyricSpring();
        view.lyrics = null;
        view.rendered = [];
        view.activeLine = -2;
        el.lyricWindow.innerHTML = '';
        el.lyricWindow.style.transform = 'translateY(0)';
    }

    function renderMessage(text, source) {
        clearLyrics();
        const line = document.createElement('p');
        line.className = 'lyric-line is-message';
        line.textContent = text;
        el.lyricWindow.appendChild(line);
        setText(el.source, source || 'Sin letra');
    }

    function renderPlain(text) {
        clearLyrics();
        const lines = text
            .split(/\r?\n/)
            .map((line) => line.trim())
            .filter(Boolean)
            .slice(0, 16);
        lines.forEach((line) => {
            const node = document.createElement('p');
            node.className = 'lyric-line is-plain';
            node.textContent = line;
            el.lyricWindow.appendChild(node);
        });
        if (!lines.length) {
            renderMessage('Sin letra para esta canción.', 'Sin letra');
        }
    }

    // CJK has no spaces between characters; keep Latin spacing, drop it for CJK
    // and before closing punctuation.
    const CJK_CHAR = /[⺀-鿿豈-﫿︰-﹏＀-￯]/;
    const CLOSING_PUNCT = /^[,.;:!?%)\]}>»”’…、。，！？」』】]/;

    function wordGap(previous, next) {
        if (!previous || !next) return '';
        const last = previous[previous.length - 1];
        if (CJK_CHAR.test(last) || CJK_CHAR.test(next[0]) || CLOSING_PUNCT.test(next)) return '';
        return ' ';
    }

    // Same spring as the app's SyncedLyrics: one short vertical wave per letter.
    const CHAR_SPRING = (() => {
        const frames = [];
        const total = 0.48;
        const step = 1 / 120;
        let y = 0;
        let velocity = -50;
        const stiffness = 150;
        const damping = 16;
        for (let time = 0; time <= total + step / 2; time += step) {
            frames.push({
                transform: `translateY(${y.toFixed(2)}px)`,
                offset: Math.min(1, time / total),
            });
            velocity += (-stiffness * y - damping * velocity) * step;
            y += velocity * step;
        }
        frames.push({ transform: 'translateY(0)', offset: 1 });
        return frames;
    })();

    let lyricAnims = [];

    function cancelLyricSpring() {
        for (const animation of lyricAnims) animation.cancel();
        lyricAnims = [];
    }

    function charFragment(text) {
        const fragment = document.createDocumentFragment();
        for (const char of [...text]) {
            const span = document.createElement('span');
            span.className = 'char';
            span.textContent = char;
            fragment.appendChild(span);
        }
        return fragment;
    }

    /** Words with timings: real A2 timings, or a deterministic spread across the line. */
    function linePieces(line, nextTime) {
        const words = Array.isArray(line.words) ? line.words : [];
        const real = words.filter((word) => word && word.w);
        if (real.length > 0 && !real.every((word) => word.synthetic === true)) {
            return real.map((word) => ({
                text: String(word.w),
                t: Number(word.t) || 0,
                e: word.e == null ? null : Number(word.e),
                synthetic: word.synthetic === true,
            }));
        }
        const text = (line.text || real.map((word) => word.w).join(' ')).trim();
        if (!text) return [];
        const tokens = text.split(/\s+/).filter(Boolean);
        const start = Number(line.t) || 0;
        const end = Math.max(start + 500, Math.min(nextTime ?? start + 6000, start + 8000));
        const span = Math.max(1, end - start);
        const weights = tokens.map((token) => Math.max(1, [...token].length));
        const total = weights.reduce((sum, weight) => sum + weight, 0);
        let cumulative = 0;
        return tokens.map((token, index) => {
            const t = start + Math.round((span * cumulative) / total);
            cumulative += weights[index];
            const e = start + Math.round((span * cumulative) / total);
            return { text: token, t, e, synthetic: true };
        });
    }

    function renderSynced(data) {
        clearLyrics();
        const lines = data.lines.filter(
            (line) =>
                (line.text && line.text.trim().length > 0) ||
                (line.words && line.words.length > 0),
        );
        view.lyrics = data;
        view.rendered = [];

        lines.forEach((line, index) => {
            const node = document.createElement('p');
            node.className = 'lyric-line';
            const t = Number(line.t) || 0;
            node.dataset.t = String(Math.round(t));
            const pieces = linePieces(line, Number(lines[index + 1]?.t) || null);
            const pieceRefs = [];
            if (pieces.length === 0) {
                node.textContent = line.text || '♪';
            } else {
                pieces.forEach((piece, wordIndex) => {
                    const word = document.createElement('span');
                    word.className = 'word';
                    word.dataset.t = String(Math.round(piece.t));
                    word.dataset.wordIndex = String(wordIndex);
                    const base = document.createElement('span');
                    base.className = 'word-base';
                    base.appendChild(charFragment(piece.text));
                    const lit = document.createElement('span');
                    lit.className = 'word-lit';
                    lit.setAttribute('aria-hidden', 'true');
                    lit.appendChild(charFragment(piece.text));
                    word.append(base, lit);
                    node.appendChild(word);
                    const gap = wordGap(piece.text, pieces[wordIndex + 1]?.text || '');
                    if (gap) node.appendChild(document.createTextNode(gap));
                    pieceRefs.push({
                        ...piece,
                        word,
                        lit,
                        litChars: Array.from(lit.querySelectorAll('.char')),
                    });
                });
            }
            el.lyricWindow.appendChild(node);
            view.rendered.push({
                el: node,
                t,
                pieces: pieceRefs,
                state: 'future',
                activeWord: -1,
                text: (line.text || pieces.map((piece) => piece.text).join(' ')).trim(),
            });
        });

        // A render that lands mid-song must start at the real line, not at 0:
        // jumping there marks every earlier line past at once (white flash).
        const position = displayPosition(snapshot(performance.now()));
        let active = -1;
        for (let i = 0; i < view.rendered.length; i += 1) {
            if (view.rendered[i].t <= position) active = i;
            else break;
        }
        view.activeLine = active;
        const note = !data.synced
            ? 'Letra sin sincronizar'
            : data.hasWordTiming
              ? 'Letra alineada palabra por palabra'
              : 'Letra sincronizada por línea';
        setText(el.source, note);
        updateLyricStates(active);
        centerLine(active >= 0 ? active : 0, true);
    }

    function applyLyrics(data) {
        if (!data || data.trackKey !== view.trackKey) return;
        view.lyricsKey = data.trackKey;
        const lines = Array.isArray(data.lines) ? data.lines : [];
        const hasLines = lines.some(
            (line) =>
                (line.text && line.text.trim().length > 0) ||
                (line.words && line.words.length > 0),
        );
        if (data.synced && hasLines) {
            renderSynced(data);
            return;
        }
        const text = (data.text || '').trim();
        if (text) {
            renderPlain(text);
            setText(el.source, sourceLabel(data));
            return;
        }
        view.lyricsMiss.add(data.trackKey);
        renderMessage('Sin letra para esta canción.', 'Sin letra');
    }

    function updateLyricStates(active) {
        view.rendered.forEach((line, index) => {
            const isActive = index === active;
            const isPast = active >= 0 && index < active;
            const isNear = !isActive && Math.abs(index - active) === 1;
            line.el.classList.toggle('active', isActive);
            line.el.classList.toggle('near', isNear);
            line.el.classList.toggle('past', isPast);
            if (!isActive && line.activeWord >= 0) {
                for (const piece of line.pieces) {
                    piece.word.classList.remove('word-current', 'word-past');
                    piece.lit.style.removeProperty('--word-a');
                    piece.lit.style.removeProperty('--word-b');
                }
                line.activeWord = -1;
            }
        });
    }

    function centerLine(index, instant) {
        const line = view.rendered[index];
        if (!line) return;
        const height = el.lyrics.clientHeight;
        const y = height * 0.36 - (line.el.offsetTop + line.el.offsetHeight / 2);
        if (instant) {
            el.lyricWindow.style.transition = 'none';
            el.lyricWindow.style.transform = `translateY(${y.toFixed(1)}px)`;
            requestAnimationFrame(() => {
                el.lyricWindow.style.transition = '';
            });
        } else {
            el.lyricWindow.style.transform = `translateY(${y.toFixed(1)}px)`;
        }
    }

    function updateLyrics(position) {
        if (!view.lyrics || !view.rendered.length) return;
        let active = -1;
        for (let i = 0; i < view.rendered.length; i += 1) {
            if (view.rendered[i].t <= position) active = i;
            else break;
        }

        if (active !== view.activeLine) {
            view.activeLine = active;
            updateLyricStates(active);
            centerLine(active >= 0 ? active : 0);
        }

        if (active < 0) return;
        const line = view.rendered[active];
        let wordIndex = -1;
        for (let i = 0; i < line.pieces.length; i += 1) {
            if (line.pieces[i].t <= position) wordIndex = i;
            else break;
        }

        if (wordIndex !== line.activeWord) {
            line.pieces.forEach((piece, index) => {
                const isPastWord = index < wordIndex;
                const isCurrentWord = index === wordIndex;
                piece.word.classList.toggle('word-past', isPastWord);
                piece.word.classList.toggle('word-current', isCurrentWord);
                if (!isCurrentWord) {
                    piece.lit.style.removeProperty('--word-a');
                    piece.lit.style.removeProperty('--word-b');
                }
            });
            line.activeWord = wordIndex;
            if (wordIndex >= 0 && !REDUCED) {
                const piece = line.pieces[wordIndex];
                const delta = position - piece.t;
                const next =
                    line.pieces[wordIndex + 1]?.t ??
                    view.rendered[active + 1]?.t ??
                    piece.t + 600;
                const span = Math.min(600, Math.max(1, next - piece.t));
                if (delta <= 160 && delta >= -120 && span >= 140) {
                    lyricAnims = lyricAnims.filter(
                        (animation) => animation.playState === 'running',
                    );
                    const step = span / Math.max(1, piece.litChars.length);
                    piece.litChars.forEach((charEl, index) => {
                        lyricAnims.push(
                            charEl.animate(CHAR_SPRING, {
                                duration: 480,
                                delay: Math.max(-470, index * step - delta),
                                easing: 'linear',
                            }),
                        );
                    });
                } else {
                    cancelLyricSpring();
                }
            } else if (wordIndex < 0) {
                cancelLyricSpring();
            }
        }

        if (wordIndex < 0) return;
        const piece = line.pieces[wordIndex];
        const nextWord = line.pieces[wordIndex + 1]?.t;
        const nextLine = view.rendered[active + 1]?.t;
        const fallbackEnd = nextWord ?? Math.min(nextLine ?? piece.t + 600, piece.t + 600);
        const end = piece.e ?? fallbackEnd;
        const maxSpan = piece.synthetic ? 600 : 4000;
        const span = Math.max(1, Math.min(end - piece.t, maxSpan));
        const fill = clamp01((position - piece.t) / span);
        const pct = (fill * 100).toFixed(1);
        const shift = (fill * 2 - 1) * 8;
        piece.lit.style.setProperty('--word-a', `calc(${pct}% + ${(shift - 8).toFixed(1)}px)`);
        piece.lit.style.setProperty('--word-b', `calc(${pct}% + ${(shift + 8).toFixed(1)}px)`);
    }

    // ---------- transport ----------

    function displayPosition(snap) {
        if (view.seeking) return view.seekMs;
        return snap.position;
    }

    function togglePlay() {
        if (!controlsEnabled()) return;
        const snap = snapshot(performance.now());
        if (!snap.track) return;
        const next = !(snap.playing && !snap.paused);
        if (view.demo) {
            view.demo.playing = next;
            return;
        }
        view.pendingPlay = { playing: next, until: performance.now() + 1600, key: snap.key };
        send(next ? 'play' : 'pause');
    }

    function commitSeek(ms) {
        const snap = snapshot(performance.now());
        if (!snap.duration) return;
        const target = Math.max(0, Math.min(ms, snap.duration));
        if (view.demo) {
            view.demo.position = target;
            return;
        }
        view.pendingSeek = { position: target, until: performance.now() + 1600, key: snap.key };
        send('seek', { positionMs: Math.round(target) });
    }

    function step(direction) {
        if (!controlsEnabled()) return;
        const snap = snapshot(performance.now());
        if (!snap.track) return;
        if (view.demo) {
            if (direction === 'next') {
                view.demo.position = Math.min(view.demo.duration, view.demo.position + 30_000);
            } else {
                view.demo.position = Math.max(0, view.demo.position - 15_000);
            }
            return;
        }
        send(direction);
    }

    function commitVolume(value) {
        const volume = clamp01(value);
        if (view.demo) {
            view.demo.volume = volume;
            return;
        }
        view.pendingVolume = { volume, until: performance.now() + 1600 };
        send('volume', { volume });
    }

    function toggleMute() {
        if (!controlsEnabled()) return;
        const snap = snapshot(performance.now());
        if (snap.volume > 0.005) {
            view.rememberedVolume = snap.volume;
            commitVolume(0);
        } else {
            commitVolume(view.rememberedVolume || 0.8);
        }
    }

    function seekFromEvent(event) {
        const rect = el.cStage.getBoundingClientRect();
        if (!rect.width) return null;
        const x = event.clientX - rect.left - rect.width / 2;
        const y = event.clientY - rect.top - rect.height / 2;
        const theta = (Math.atan2(y, x) * 180) / Math.PI - rotorAngle(rotors[0]);
        let swept = -45 - theta;
        swept = ((swept % 360) + 360) % 360;
        if (swept > 270) return null;
        return swept / 270;
    }

    function waveRatioFromEvent(clientX) {
        const rect = el.seek.getBoundingClientRect();
        if (rect.width <= 0) return 0;
        return clamp01((clientX - rect.left) / rect.width);
    }

    let ringDragging = false;

    function capturePointer(node, id) {
        try {
            node.setPointerCapture?.(id);
        } catch {
            // Synthetic pointers (tests, some embeds) have nothing to capture.
        }
    }

    function releasePointer(node, id) {
        try {
            node.releasePointerCapture?.(id);
        } catch {
            // The pointer was never captured.
        }
    }

    function bindTransport() {
        el.play.addEventListener('click', togglePlay);
        el.prev.addEventListener('click', () => {
            nudgeCtrl(el.prev, 'is-nudge-prev');
            step('previous');
        });
        el.next.addEventListener('click', () => {
            nudgeCtrl(el.next, 'is-nudge-next');
            step('next');
        });
        el.mute.addEventListener('click', toggleMute);
        el.coverBtn.addEventListener('click', togglePlay);

        el.seek.addEventListener('pointerenter', () => {
            wave.hover = true;
        });
        el.seek.addEventListener('pointerleave', () => {
            wave.hover = false;
        });
        el.seek.addEventListener('pointerdown', (event) => {
            if (!controlsEnabled()) return;
            const snap = snapshot(performance.now());
            if (snap.duration <= 0) return;
            wave.drag = true;
            view.seeking = true;
            view.seekMs = waveRatioFromEvent(event.clientX) * snap.duration;
            capturePointer(el.seek, event.pointerId);
            event.preventDefault();
        });
        el.seek.addEventListener('pointermove', (event) => {
            if (!wave.drag) return;
            const snap = snapshot(performance.now());
            view.seekMs = waveRatioFromEvent(event.clientX) * snap.duration;
        });
        const endWave = (event, commit) => {
            if (!wave.drag) return;
            wave.drag = false;
            releasePointer(el.seek, event.pointerId);
            if (commit) {
                const snap = snapshot(performance.now());
                view.seekMs = waveRatioFromEvent(event.clientX) * snap.duration;
                commitSeek(view.seekMs);
            }
            view.seeking = false;
        };
        el.seek.addEventListener('pointerup', (event) => endWave(event, true));
        el.seek.addEventListener('pointercancel', (event) => endWave(event, false));
        el.seek.addEventListener('keydown', (event) => {
            const snap = snapshot(performance.now());
            if (!snap.duration) return;
            if (event.key === 'ArrowRight') {
                commitSeek(snap.position + 5000);
                event.preventDefault();
            } else if (event.key === 'ArrowLeft') {
                commitSeek(snap.position - 5000);
                event.preventDefault();
            } else if (event.key === 'Home') {
                commitSeek(0);
                event.preventDefault();
            } else if (event.key === 'End') {
                commitSeek(snap.duration);
                event.preventDefault();
            }
        });

        el.volume.addEventListener('pointerdown', () => {
            view.volumeDrag = true;
        });
        el.volume.addEventListener('input', () => {
            view.volumeDrag = true;
            el.volume.style.setProperty('--vol-fill', `${el.volume.value}%`);
        });
        el.volume.addEventListener('change', () => {
            commitVolume((Number(el.volume.value) || 0) / 100);
            view.volumeDrag = false;
        });

        el.cHit.addEventListener('pointerdown', (event) => {
            if (!controlsEnabled()) return;
            const ratio = seekFromEvent(event);
            if (ratio == null) return;
            const snap = snapshot(performance.now());
            if (snap.duration <= 0) return;
            ringDragging = true;
            view.seeking = true;
            view.seekMs = ratio * snap.duration;
            updateRibbon(view.seekMs, snap.duration);
            capturePointer(el.cHit, event.pointerId);
            event.preventDefault();
        });
        el.cHit.addEventListener('pointermove', (event) => {
            if (!ringDragging) return;
            const ratio = seekFromEvent(event);
            if (ratio == null) return;
            const snap = snapshot(performance.now());
            view.seekMs = ratio * snap.duration;
            updateRibbon(view.seekMs, snap.duration);
        });
        const endRing = (event) => {
            if (!ringDragging) return;
            ringDragging = false;
            view.seeking = false;
            commitSeek(view.seekMs);
            releasePointer(el.cHit, event.pointerId);
        };
        el.cHit.addEventListener('pointerup', endRing);
        el.cHit.addEventListener('pointercancel', endRing);

        el.lyricWindow.addEventListener('click', (event) => {
            if (!controlsEnabled() || !view.lyrics) return;
            const word = event.target.closest?.('.word[data-t]');
            const line = event.target.closest?.('.lyric-line[data-t]');
            const time = Number(word?.dataset.t ?? line?.dataset.t);
            if (Number.isFinite(time)) commitSeek(time);
        });

        window.addEventListener('keydown', (event) => {
            if (!controlsEnabled()) return;
            if (event.target.closest?.('button, input, .wavy')) return;
            if (event.code === 'Space') {
                togglePlay();
                event.preventDefault();
            } else if (event.code === 'ArrowRight') {
                const snap = snapshot(performance.now());
                commitSeek(snap.position + 5000);
            } else if (event.code === 'ArrowLeft') {
                const snap = snapshot(performance.now());
                commitSeek(snap.position - 5000);
            }
        });
    }

    function updateRibbon(position, duration) {
        const ratio = duration > 0 ? clamp01(position / duration) : 0;
        const on = duration > 0;
        if (on !== view.progressOn) {
            view.progressOn = on;
            el.cProgressGroup.style.opacity = on ? '1' : '0';
        }
        if (!on) return;
        if (Math.abs(ratio - view.lastSeal) < 0.0008) return;
        view.lastSeal = ratio;

        const offset = (100 * (1 - ratio)).toFixed(3);
        el.cProgress.style.strokeDashoffset = offset;
        el.cProgressGlow.style.strokeDashoffset = offset;
        el.cProgressUnder.style.strokeDashoffset = offset;

        const angle = ((-45 - ratio * 270) * Math.PI) / 180;
        const x = 500 + 387 * Math.cos(angle);
        const y = 500 + 387 * Math.sin(angle);
        el.cDot.setAttribute('cx', x.toFixed(2));
        el.cDot.setAttribute('cy', y.toFixed(2));
        el.cHalo.setAttribute('cx', x.toFixed(2));
        el.cHalo.setAttribute('cy', y.toFixed(2));
    }

    function fitWave() {
        const rect = el.seek.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) return;
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const w = Math.max(1, Math.round(rect.width * dpr));
        const h = Math.max(1, Math.round(rect.height * dpr));
        if (el.seekCanvas.width !== w || el.seekCanvas.height !== h) {
            el.seekCanvas.width = w;
            el.seekCanvas.height = h;
        }
        wave.w = w;
        wave.h = h;
        wave.dpr = dpr;
    }

    function drawWave(position, duration, playing) {
        if (!wave.w || !wave.h) return;
        const ctx = el.seekCanvas.getContext('2d');
        if (!ctx) return;
        const w = wave.w;
        const h = wave.h;
        const dpr = wave.dpr;
        const mid = h / 2;
        const ratio = duration > 0 ? clamp01(position / duration) : 0;
        const progressX = Math.max(0, Math.min(w, w * ratio));

        ctx.clearRect(0, 0, w, h);

        ctx.beginPath();
        ctx.strokeStyle = 'rgba(242, 239, 232, 0.13)';
        ctx.lineWidth = 1.2 * dpr;
        ctx.moveTo(progressX, mid);
        ctx.lineTo(w, mid);
        ctx.stroke();

        const level = clamp01(view.levels.low * 0.65 + view.levels.mid * 0.45 + view.levels.kick * 0.3);
        wave.level += (level - wave.level) * 0.14;
        const animating = playing && !REDUCED;
        const amp = (animating ? 1.5 + wave.level * 4.1 : 0) * dpr;

        if (amp > 0.2 * dpr && progressX > 4 * dpr) {
            // Secondary harmonic wave driven by mids + highs.
            const overtoneAmp = (0.7 + (view.levels.mid * 0.6 + view.levels.high * 0.5) * 2.4) * dpr;
            const overtoneLen = 13.5 * dpr;
            const step = 2.5 * dpr;
            ctx.beginPath();
            ctx.strokeStyle = rgba(palette.c2, 0.38 + view.levels.high * 0.28);
            ctx.lineWidth = 1.3 * dpr;
            ctx.lineCap = 'round';
            for (let x = 0; x <= progressX; x += step) {
                const edge = Math.min(1, Math.min(x, progressX - x) / (12 * dpr));
                const y = mid + Math.sin((x / overtoneLen) * TAU + wave.phase * 1.45) * overtoneAmp * edge;
                if (x === 0) ctx.moveTo(x, y);
                else ctx.lineTo(x, y);
            }
            ctx.stroke();
        }

        ctx.beginPath();
        ctx.strokeStyle = palette.accent;
        ctx.lineWidth = (wave.drag || wave.hover ? 2.6 : 2.1) * dpr;
        ctx.lineCap = 'round';

        if (amp > 0.2 * dpr && progressX > 4 * dpr) {
            const wavelength = 22 * dpr;
            const step = 2.5 * dpr;
            for (let x = 0; x <= progressX; x += step) {
                const edge = Math.min(1, Math.min(x, progressX - x) / (12 * dpr));
                const y = mid + Math.sin((x / wavelength) * TAU - wave.phase) * amp * edge;
                if (x === 0) ctx.moveTo(x, y);
                else ctx.lineTo(x, y);
            }
        } else if (progressX > 0) {
            ctx.moveTo(0, mid);
            ctx.lineTo(progressX, mid);
        }
        ctx.stroke();

        const radius = (wave.drag ? 5.2 : wave.hover ? 4.2 : 3.1) * dpr;
        const dotX = Math.max(radius, Math.min(w - radius, progressX));
        const haloR = radius * (2.1 + view.kick * 1.3 + (wave.hover || wave.drag ? 0.6 : 0));
        const dotGlow = ctx.createRadialGradient(dotX, mid, radius * 0.3, dotX, mid, haloR);
        dotGlow.addColorStop(0, rgba(palette.accent, 0.42 + view.kick * 0.3));
        dotGlow.addColorStop(1, rgba(palette.accent, 0));
        ctx.fillStyle = dotGlow;
        ctx.beginPath();
        ctx.arc(dotX, mid, haloR, 0, TAU);
        ctx.fill();

        ctx.beginPath();
        ctx.fillStyle = palette.accent;
        ctx.arc(dotX, mid, radius, 0, TAU);
        ctx.fill();
    }

    function updateTransport(snap) {
        const playing = snap.playing && !snap.paused;
        if (playing !== view.lastPlaying) {
            view.lastPlaying = playing;
            el.stage.dataset.playing = playing ? 'true' : 'false';
            setBrandLive(playing);
        }
        const duration = Math.max(0, snap.duration);
        updateRibbon(displayPosition(snap), duration);
    }

    // ---------- canvas ----------

    const auraCanvas = { width: 0, height: 0 };
    const fieldCanvas = { width: 0, height: 0 };
    const auraState = {
        rings: [],
        lastRingAt: 0,
        phase: 0,
        bars: new Float32Array(64),
        peaks: new Float32Array(64),
    };

    const MAX_ORBS = 20;
    const VS_QUAD = `#version 300 es
        precision highp float;
        out vec2 vUv;
        void main() {
            vec2 pos = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
            vUv = pos;
            gl_Position = vec4(pos * 2.0 - 1.0, 0.0, 1.0);
        }
    `;

    const FS_BG = `#version 300 es
        precision highp float;
        in vec2 vUv;
        out vec4 fragColor;

        const int MAX_ORBS = ${MAX_ORBS};

        uniform float uTime;
        uniform float uAspect;
        uniform float uModeMix;   // 0 = synesthesia, 1 = rorschach
        uniform float uPresence;
        uniform vec4 uBands;      // x: kick, y: low, z: mid, w: high
        uniform vec2 uMorph;      // x: beat-accelerated ink morph time, y: turbulence disorder
        uniform vec2 uPar;        // -1..1 pointer parallax
        uniform vec3 uC0;
        uniform vec3 uC1;
        uniform vec3 uC2;
        uniform vec3 uC3;
        uniform sampler2D uCoverTex;
        uniform float uHasCover;
        uniform float uBassDuck;
        uniform int uOrbCount;
        uniform vec4 uOrbPos[MAX_ORBS];   // x, y, radius, softness
        uniform vec4 uOrbColor[MAX_ORBS]; // r, g, b, alpha
        uniform vec4 uOrbMeta[MAX_ORBS];  // band (0/1/2), isAmbient (0/1), 0, 0

        float hash12(vec2 p) {
            vec3 p3 = fract(vec3(p.xyx) * 0.1031);
            p3 += dot(p3, p3.yzx + 33.33);
            return fract((p3.x + p3.y) * p3.z);
        }

        float vnoise(vec2 p) {
            vec2 i = floor(p);
            vec2 f = fract(p);
            vec2 u = f * f * (3.0 - 2.0 * f);
            float a = hash12(i);
            float b = hash12(i + vec2(1.0, 0.0));
            float c = hash12(i + vec2(0.0, 1.0));
            float d = hash12(i + vec2(1.0, 1.0));
            return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
        }

        float fbm(vec2 p) {
            float v = 0.0;
            float a = 0.5;
            mat2 rot = mat2(0.8, 0.6, -0.6, 0.8);
            for (int i = 0; i < 3; i++) {
                v += a * vnoise(p);
                p = rot * p * 2.03 + vec2(1.7, 9.2);
                a *= 0.5;
            }
            return v;
        }

        vec3 samplePocket(vec2 uv) {
            vec2 c = clamp(uv, 0.06, 0.94);
            vec3 acc = texture(uCoverTex, c).rgb * 0.52;
            acc += texture(uCoverTex, clamp(c + vec2( 0.032,  0.022), 0.04, 0.96)).rgb * 0.12;
            acc += texture(uCoverTex, clamp(c + vec2(-0.032,  0.022), 0.04, 0.96)).rgb * 0.12;
            acc += texture(uCoverTex, clamp(c + vec2( 0.022, -0.032), 0.04, 0.96)).rgb * 0.12;
            acc += texture(uCoverTex, clamp(c + vec2(-0.022, -0.032), 0.04, 0.96)).rgb * 0.12;
            return acc;
        }

        vec3 toneMap(vec3 col, float ceiling, float vibrance) {
            float maxC = max(col.r, max(col.g, col.b));
            if (maxC < 1e-4) return vec3(0.0);
            float compressedMax = (maxC * ceiling) / (maxC + 0.56);
            vec3 mapped = col * (compressedMax / max(maxC, 1e-5));
            float lum = dot(mapped, vec3(0.2126, 0.7152, 0.0722));
            mapped = mix(vec3(lum), mapped, vibrance);
            return pow(clamp(mapped, 0.0, ceiling), vec3(1.04));
        }

        vec3 evalSynesthesia(vec2 uv, vec2 p) {
            // Pure Ciacco BloomCanvas bokeh deconstruction: deep dark canvas where
            // bass kicks, sustained mid vocals/chords, and crisp high sparks each
            // illuminate their own spatial point with real bass-ducking.
            vec3 bassAcc = vec3(0.0);
            vec3 midAcc  = vec3(0.0);
            vec3 highAcc = vec3(0.0);
            vec3 ambAcc  = vec3(0.0);

            vec2 parUv = uv - uPar * vec2(0.03, 0.025);

            for (int i = 0; i < MAX_ORBS; i++) {
                if (i >= uOrbCount) break;
                vec4 pos = uOrbPos[i];
                vec4 col = uOrbColor[i];
                vec4 meta = uOrbMeta[i];
                if (col.a <= 0.001) continue;

                vec2 d = parUv - pos.xy;
                d.x *= uAspect;
                float radius = max(0.008, pos.z);
                float bound = radius * 2.5;
                if (abs(d.x) > bound || abs(d.y) > bound) continue;

                float rNorm = length(d) / radius;
                float k = pos.w;
                float core = exp(-rNorm * rNorm * k);
                float halo = exp(-rNorm * rNorm * (k * 0.36)) * 0.36;
                vec3 contrib = col.rgb * (core * 0.84 + halo) * col.a;

                if (meta.y > 0.5) ambAcc += contrib;
                else if (meta.x < 0.5) bassAcc += contrib;
                else if (meta.x < 1.5) midAcc += contrib;
                else highAcc += contrib;
            }

            float duckMid  = mix(1.0, 0.64, uBassDuck);
            float duckHigh = mix(1.0, 0.74, uBassDuck);
            float duckAmb  = mix(1.0, 0.68, uBassDuck);
            vec3 sum =
                bassAcc * (1.0 + uBassDuck * 0.34) +
                midAcc * duckMid +
                highAcc * duckHigh +
                ambAcc * duckAmb;

            // Deep, calm cover-tinted base so the canvas never strobes pitch-black between beats.
            float baseGlow = exp(-dot(p, p) * 0.9);
            vec3 base = vec3(0.015, 0.013, 0.020) + mix(uC0, uC1, 0.45) * 0.09 * baseGlow;
            vec3 combined = base + sum * uPresence;
            return toneMap(combined, 0.90, 1.22);
        }

        vec3 evalRorschach(vec2 uv, vec2 p) {
            float low  = uBands.y;
            float mid  = uBands.z;
            float high = uBands.w;
            float mt   = uMorph.x;

            // Smooth C-infinity bilateral symmetry across x=0 (eliminates center cut/seam!).
            float px = p.x - uPar.x * 0.06 * uAspect;
            float py = p.y - uPar.y * 0.05;
            float ax = sqrt(px * px + 0.014);
            vec2 sp = vec2(ax, py);

            // Unidirectional upward/outward advected FBM (flows forward smoothly, never reverses).
            vec2 flowA = vec2(ax * 1.45 - mt * 0.11, py * 1.45 + mt * 0.18);
            vec2 flowB = vec2(ax * 1.45 + 4.3 - mt * 0.08, py * 1.45 + 1.9 + mt * 0.14);
            vec2 q = vec2(fbm(flowA), fbm(flowB));

            vec2 flowC = vec2(ax * 1.85 + q.x * 1.65 - mt * 0.14, py * 1.85 + q.y * 1.65 + mt * 0.22);
            vec2 flowD = vec2(ax * 1.85 + q.y * 1.65 + 6.7, py * 1.85 - q.x * 1.65 + 3.1 + mt * 0.16);
            vec2 r = vec2(fbm(flowC), fbm(flowD));

            vec2 wp = sp + (r - 0.5) * (0.42 + mid * 0.28);

            // Calm central ink spine (always present even in quiet passages).
            float spine = 0.26 * exp(-wp.x * wp.x * 9.5 - wp.y * wp.y * 2.2);
            float density = spine;
            vec3 burstColor = uC0 * 0.35;
            float burstWeight = 0.25;
            float sparkEdge = 0.0;

            // Audio-deconstructed explosions (bass kicks, mid swells, high sparks) paint
            // symmetric inkburst clouds directly into the Rorschach fluid!
            for (int i = 0; i < MAX_ORBS; i++) {
                if (i >= uOrbCount) break;
                vec4 pos = uOrbPos[i];
                vec4 col = uOrbColor[i];
                vec4 meta = uOrbMeta[i];
                if (col.a <= 0.002) continue;

                // Mirror each sound event smoothly onto the positive half-plane.
                vec2 center = vec2(abs(pos.x - 0.5) * uAspect * 0.92 + 0.05, pos.y - 0.5);
                vec2 d = wp - center;
                float rad = max(0.05, pos.z * (meta.x < 0.5 ? 1.55 : meta.x < 1.5 ? 1.35 : 0.95));
                float g = exp(-dot(d, d) / (rad * rad * 0.72));
                float contrib = g * col.a;

                if (meta.x > 1.5 && meta.y < 0.5) {
                    // High-frequency sparks illuminate crisp symmetric filaments on the ink.
                    sparkEdge += contrib * 1.15;
                } else {
                    // Bass explosions & mid clouds physically expand and reshape the inkblot.
                    float weight = (meta.y > 0.5 ? 0.55 : meta.x < 0.5 ? 1.05 : 0.78) * contrib;
                    density += weight;
                    burstColor += col.rgb * weight;
                    burstWeight += weight;
                }
            }

            // Organic ink erosion with smooth screen-edge falloff.
            float nField = 0.5 * (r.x + r.y);
            float edgeFalloff = smoothstep(0.98 * uAspect, 0.22 * uAspect, length(sp * vec2(0.74, 1.08)));
            density = density * (0.76 + 0.58 * nField) + (nField - 0.46) * (0.28 + low * 0.16) * edgeFalloff;

            vec3 avgCol = burstColor / max(burstWeight, 0.001);
            vec3 backdrop = mix(vec3(0.014, 0.012, 0.018), uC0 * 0.18, edgeFalloff * (0.45 + low * 0.35));

            // Velvety dark Rorschach ink body with marbled cover-color currents.
            float inkBody = smoothstep(0.28, 0.44, density);
            float inkCore = smoothstep(0.42, 0.80, density);
            float contour = pow(0.5 + 0.5 * sin(length(r) * 14.0 + density * 7.5 - mt * 1.4), 2.8);

            vec3 inkCol = mix(uC0 * 0.15, avgCol * (0.72 + mid * 0.35), 0.35 + 0.65 * contour);
            inkCol = mix(inkCol, uC0 * 0.06, inkCore * 0.52);

            // Soft wet-ink chromatic edge + high-frequency spark filaments.
            float wetEdge = smoothstep(0.22, 0.35, density) * (1.0 - smoothstep(0.35, 0.54, density));
            vec3 fringe = mix(avgCol, uC3, 0.5) * wetEdge * (0.40 + high * 0.38);
            vec3 sparks = uC3 * sparkEdge * smoothstep(0.14, 0.42, density) * 0.85;

            vec3 col = mix(backdrop, inkCol, inkBody) + fringe + sparks;
            return toneMap(col * uPresence, 0.90, 1.24);
        }

        void main() {
            vec2 uv = vec2(vUv.x, 1.0 - vUv.y);
            vec2 p = (uv - 0.5) * vec2(uAspect, 1.0);

            vec3 col;
            if (uModeMix <= 0.001) {
                col = evalSynesthesia(uv, p);
            } else if (uModeMix >= 0.999) {
                col = evalRorschach(uv, p);
            } else {
                col = mix(evalSynesthesia(uv, p), evalRorschach(uv, p), smoothstep(0.0, 1.0, uModeMix));
            }

            // Triangular dither prevents 8-bit color banding on dark monitors.
            float n1 = hash12(gl_FragCoord.xy + fract(uTime * 13.7));
            float n2 = hash12(gl_FragCoord.xy + fract(uTime * 29.3) + 17.1);
            col = max(vec3(0.0), col + (n1 + n2 - 1.0) / 255.0);

            fragColor = vec4(col, 1.0);
        }
    `;

    let fieldGl = null;
    let pendingCoverImg = null;
    const orbPosData = new Float32Array(MAX_ORBS * 4);
    const orbColorData = new Float32Array(MAX_ORBS * 4);
    const orbMetaData = new Float32Array(MAX_ORBS * 4);

    function initFieldGl() {
        if (fieldGl) return fieldGl;
        const gl = el.field.getContext('webgl2', {
            alpha: false,
            antialias: false,
            depth: false,
            stencil: false,
            powerPreference: 'default',
            preserveDrawingBuffer: false,
        });
        if (!gl) return null;

        const compile = (type, src) => {
            const sh = gl.createShader(type);
            gl.shaderSource(sh, src);
            gl.compileShader(sh);
            if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
                console.warn('[Ciacco Wallpaper] Shader compile failed:', gl.getShaderInfoLog(sh));
                gl.deleteShader(sh);
                return null;
            }
            return sh;
        };

        const vs = compile(gl.VERTEX_SHADER, VS_QUAD);
        const fs = compile(gl.FRAGMENT_SHADER, FS_BG);
        if (!vs || !fs) return null;

        const prog = gl.createProgram();
        gl.attachShader(prog, vs);
        gl.attachShader(prog, fs);
        gl.linkProgram(prog);
        gl.deleteShader(vs);
        gl.deleteShader(fs);
        if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
            console.warn('[Ciacco Wallpaper] Program link failed:', gl.getProgramInfoLog(prog));
            gl.deleteProgram(prog);
            return null;
        }

        const vao = gl.createVertexArray();
        const coverTex = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, coverTex);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.texImage2D(
            gl.TEXTURE_2D,
            0,
            gl.RGBA,
            1,
            1,
            0,
            gl.RGBA,
            gl.UNSIGNED_BYTE,
            new Uint8Array([18, 16, 22, 255]),
        );

        const loc = (name) => gl.getUniformLocation(prog, name);
        fieldGl = {
            gl,
            prog,
            vao,
            coverTex,
            hasCover: 0,
            u: {
                time: loc('uTime'),
                aspect: loc('uAspect'),
                modeMix: loc('uModeMix'),
                presence: loc('uPresence'),
                bands: loc('uBands'),
                morph: loc('uMorph'),
                par: loc('uPar'),
                c0: loc('uC0'),
                c1: loc('uC1'),
                c2: loc('uC2'),
                c3: loc('uC3'),
                coverTex: loc('uCoverTex'),
                hasCover: loc('uHasCover'),
                bassDuck: loc('uBassDuck'),
                orbCount: loc('uOrbCount'),
                orbPos: loc('uOrbPos[0]'),
                orbColor: loc('uOrbColor[0]'),
                orbMeta: loc('uOrbMeta[0]'),
            },
        };

        if (pendingCoverImg) {
            uploadCoverTexture(pendingCoverImg);
            pendingCoverImg = null;
        }
        return fieldGl;
    }

    function uploadCoverTexture(img) {
        if (!fieldGl) {
            pendingCoverImg = img;
            return;
        }
        const { gl, coverTex } = fieldGl;
        if (!img) {
            fieldGl.hasCover = 0;
            return;
        }
        try {
            gl.bindTexture(gl.TEXTURE_2D, coverTex);
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
            fieldGl.hasCover = 1;
        } catch {
            // Tainted cross-origin artwork: fall back to extracted palette colors.
            fieldGl.hasCover = 0;
        }
    }

    // Ported from Ciacco's BloomCanvas.svelte: spatial separation + 3-band deconstruction.
    function pickSynPos(pan, band, yBias) {
        let bestX = 0.5;
        let bestY = yBias;
        let bestScore = -1;
        const pull = Math.abs(pan) > 0.06 ? Math.min(1, Math.abs(pan) * 1.45) : 0;
        for (let i = 0; i < 6; i += 1) {
            let cx = 0.1 + Math.random() * 0.8;
            let cy = 0.12 + Math.random() * 0.76;
            if (band === 0) {
                cx = 0.22 + Math.random() * 0.56;
                cy = 0.22 + Math.random() * 0.56;
            } else {
                if (pull > 0.02) {
                    const side = pan < 0 ? 0.08 + Math.random() * 0.34 : 0.58 + Math.random() * 0.34;
                    cx = cx * (1 - pull) + side * pull;
                }
                cy = cy * 0.55 + (0.16 + yBias * 0.68) * 0.45;
            }
            let minD = Infinity;
            for (const o of bgState.orbs) {
                if (o.kind === 'ambient') continue;
                const dx = cx - o.x;
                const dy = cy - o.y;
                const d = dx * dx + dy * dy;
                if (d < minD) minD = d;
            }
            const score = minD * (0.7 + Math.random() * 0.6);
            if (score > bestScore) {
                bestScore = score;
                bestX = cx;
                bestY = cy;
            }
        }
        return { x: bestX, y: bestY };
    }

    function pushSynOrb(orb) {
        bgState.orbs.push(orb);
        if (bgState.orbs.length > MAX_ORBS) {
            let dropIdx = -1;
            let worst = -1;
            for (let i = 0; i < bgState.orbs.length; i += 1) {
                const o = bgState.orbs[i];
                if (o.kind === 'sustained' || o.kind === 'ambient') continue;
                const p = o.age / o.life;
                if (p > worst) {
                    worst = p;
                    dropIdx = i;
                }
            }
            if (dropIdx >= 0) bgState.orbs.splice(dropIdx, 1);
            else bgState.orbs.shift();
        }
    }

    function synColor(colours, band, toneShift) {
        const base = colours[band % 3] || colours[0];
        const spread = band === 0 ? 18 : band === 1 ? 46 : 72;
        const col = tint(base, toneShift * spread, 1.16, band === 2 ? 1.18 : 1.04);
        return [col.r / 255, col.g / 255, col.b / 255];
    }

    function updateSynOrbs(now, dt, colours, playing) {
        // Seed 3 ambient orbs for paused/idle state (recedes to 0 during active playback).
        let ambientCount = 0;
        for (const o of bgState.orbs) if (o.kind === 'ambient') ambientCount += 1;
        for (let i = ambientCount; i < 3; i += 1) {
            const band = i % 3;
            const [r, g, b] = synColor(colours, band, (Math.random() - 0.5) * 0.5);
            pushSynOrb({
                x: 0.16 + i * 0.32 + (Math.random() - 0.5) * 0.12,
                y: 0.24 + (i % 2) * 0.46 + (Math.random() - 0.5) * 0.12,
                vx: (Math.random() - 0.5) * 0.016,
                vy: (Math.random() - 0.5) * 0.012,
                rStart: 0.24,
                rEnd: 0.36,
                radius: 0.28,
                softness: 1.7,
                r,
                g,
                b,
                peakAlpha: 0.34,
                alpha: 0.3,
                band,
                kind: 'ambient',
                age: Math.random() * 3,
                life: 8.5 + Math.random() * 3.0,
                silentTime: 0,
            });
        }

        if (REDUCED || !playing || dt <= 0) return;

        const rawBands = [view.levels.low, view.levels.mid, view.levels.high];
        const rawKick = view.kick;
        const pan = view.levels.pan || 0;
        const floors = [0.08, 0.07, 0.05];
        const contrast = [1.35, 1.25, 1.4];
        const release = [0.1, 0.13, 0.065];

        if (rawKick > bgState.kickEnv) bgState.kickEnv = rawKick;
        else bgState.kickEnv *= Math.exp(-dt / 0.11);

        for (let b = 0; b < 3; b += 1) {
            bgState.bandCeiling[b] = Math.max(floors[b], bgState.bandCeiling[b] * Math.exp(-dt / 12.0));
            if (rawBands[b] > bgState.bandCeiling[b]) {
                bgState.bandCeiling[b] += (rawBands[b] - bgState.bandCeiling[b]) * (1 - Math.exp(-dt / 0.22));
            }
            const linear = Math.min(1, rawBands[b] / bgState.bandCeiling[b]);
            const target = Math.pow(linear, contrast[b]);
            const tau = target > bgState.liveNorm[b] ? 0.008 : release[b];
            bgState.liveNorm[b] += (target - bgState.liveNorm[b]) * (1 - Math.exp(-dt / tau));
            bgState.fastBase[b] += (bgState.liveNorm[b] - bgState.fastBase[b]) * (1 - Math.exp(-dt / (b === 0 ? 0.11 : 0.14)));
            bgState.cooldown[b] = Math.max(0, bgState.cooldown[b] - dt);
        }

        const liveNorm = bgState.liveNorm;
        const fastBase = bgState.fastBase;
        const targetAmbient = playing ? 0.24 : 0.82;
        bgState.ambientGain += (targetAmbient - bgState.ambientGain) * (1 - Math.exp(-dt / 0.55));

        // 1) BASS KICKS: large, creamy blooms with smooth bass-ducking (zero harsh strobe).
        const kickEdge = rawKick > 0.18 && rawKick - bgState.prevRawKick > 0.05;
        const kickJump = Math.max(0, liveNorm[0] - fastBase[0]);
        const kickTriggered = kickEdge || rawKick > 0.32 || (kickJump > 0.1 && liveNorm[0] > 0.26);
        if (kickTriggered && bgState.cooldown[0] <= 0) {
            const strength = Math.min(1.2, Math.max(0.35, rawKick * 1.05, liveNorm[0] * 0.75 + kickJump * 1.1));
            const pos = pickSynPos(pan * 0.25, 0, 0.46);
            const [r, g, b] = synColor(colours, 0, (Math.random() - 0.5) * 1.1);
            const peak = 0.52 + Math.min(1, strength) * 0.48;
            pushSynOrb({
                x: pos.x,
                y: pos.y,
                vx: (Math.random() - 0.5) * 0.014,
                vy: (Math.random() - 0.5) * 0.014,
                rStart: 0.08,
                rEnd: 0.26 + Math.min(1, strength) * 0.2,
                radius: 0.08,
                softness: 1.45,
                r,
                g,
                b,
                peakAlpha: peak,
                alpha: 0,
                band: 0,
                kind: 'kick',
                age: 0,
                life: 1.1 + Math.min(1, strength) * 0.45,
                silentTime: 0,
            });
            bgState.cooldown[0] = 0.28;
        }
        const duckTarget = clamp01(bgState.kickEnv * 0.65 + liveNorm[0] * 0.3);
        const duckRate = duckTarget > bgState.bassDuck ? 7.5 : 3.2;
        bgState.bassDuck += (duckTarget - bgState.bassDuck) * Math.min(1, dt * duckRate);
        bgState.prevRawKick = rawKick;

        // 2) MIDS: living sustained vocal/chord orb tracking stereo pan + tonal height.
        const tonalBias = Math.max(0.15, Math.min(0.85, 0.48 + (liveNorm[2] - liveNorm[0]) * 0.42));
        if (!bgState.sustainedVoice && liveNorm[1] > 0.14) {
            const pos = pickSynPos(pan, 1, tonalBias);
            const [r, g, b] = synColor(colours, 1, tonalBias - 0.5);
            bgState.sustainedVoice = {
                x: pos.x,
                y: pos.y,
                vx: 0,
                vy: 0,
                rStart: 0.06,
                rEnd: 0.18,
                radius: 0.06 + liveNorm[1] * 0.1,
                softness: 2.0,
                r,
                g,
                b,
                peakAlpha: 0.85,
                alpha: liveNorm[1] * 0.65,
                band: 1,
                kind: 'sustained',
                age: 0,
                life: 999,
                silentTime: 0,
            };
            pushSynOrb(bgState.sustainedVoice);
        } else if (bgState.sustainedVoice) {
            const sv = bgState.sustainedVoice;
            if (liveNorm[1] > 0.08) {
                sv.silentTime = 0;
                sv.age += dt;
                const tx = 0.5 + pan * 0.36;
                const ty = 0.24 + tonalBias * 0.54;
                const follow = 1 - Math.exp(-dt * 4.5 * cfg.fxSpeed);
                sv.x += (tx - sv.x) * follow;
                sv.y += (ty - sv.y) * follow;
                const envFollow = 1 - Math.exp(-dt * 14.0);
                sv.radius += (0.048 + liveNorm[1] * 0.15 - sv.radius) * envFollow;
                sv.alpha += (Math.min(0.92, liveNorm[1] * 0.9) - sv.alpha) * envFollow;
            } else {
                sv.silentTime += dt;
                sv.alpha *= Math.exp(-dt * 7.5);
                sv.radius *= Math.exp(-dt * 2.2);
                if (sv.alpha < 0.008 || sv.silentTime > 0.55) {
                    const idx = bgState.orbs.indexOf(sv);
                    if (idx >= 0) bgState.orbs.splice(idx, 1);
                    bgState.sustainedVoice = null;
                }
            }
        }

        // Melodic mid attack blooms
        const midJump = Math.max(0, liveNorm[1] - fastBase[1]);
        if (midJump > 0.09 && liveNorm[1] > 0.18 && bgState.cooldown[1] <= 0) {
            const strength = Math.min(1, midJump * 2.2 + liveNorm[1] * 0.4);
            const pos = pickSynPos(pan, 1, tonalBias);
            const [r, g, b] = synColor(colours, 1, (tonalBias - 0.5) * 1.2);
            const rad = 0.08 + strength * 0.08;
            const peak = 0.34 + strength * 0.42;
            pushSynOrb({
                x: pos.x,
                y: pos.y,
                vx: (Math.random() - 0.5) * 0.02,
                vy: (Math.random() - 0.5) * 0.018,
                rStart: rad * 0.75,
                rEnd: rad * 1.25,
                radius: rad * 0.75,
                softness: 1.65,
                r,
                g,
                b,
                peakAlpha: peak,
                alpha: 0,
                band: 1,
                kind: 'spark',
                age: 0,
                life: 0.85 + Math.random() * 0.4,
                silentTime: 0,
            });
            bgState.cooldown[1] = 0.32;
        }

        // 3) HIGHS: smooth, luminous stereo bokeh highlights (no abrupt strobe).
        const highJump = Math.max(0, liveNorm[2] - fastBase[2]);
        if (highJump > 0.085 && liveNorm[2] > 0.15 && bgState.cooldown[2] <= 0) {
            const strength = Math.min(1, highJump * 2.2 + liveNorm[2] * 0.45);
            const pos = pickSynPos(pan * 1.1, 2, tonalBias);
            const [r, g, b] = synColor(colours, 2, (tonalBias - 0.5) * 1.3 + (Math.random() - 0.5) * 0.6);
            const rad = 0.045 + strength * 0.055;
            const peak = 0.42 + strength * 0.44;
            pushSynOrb({
                x: pos.x,
                y: pos.y,
                vx: (Math.random() - 0.5) * 0.026,
                vy: (Math.random() - 0.5) * 0.024,
                rStart: rad * 0.72,
                rEnd: rad * 1.22,
                radius: rad * 0.72,
                softness: 2.0,
                r,
                g,
                b,
                peakAlpha: peak,
                alpha: 0,
                band: 2,
                kind: 'spark',
                age: 0,
                life: 0.58 + Math.random() * 0.28,
                silentTime: 0,
            });
            bgState.cooldown[2] = 0.2;
        }

        // Advance all active orbs with silky fade-in & fade-out curves (zero pop/flicker).
        const nextOrbs = [];
        for (const o of bgState.orbs) {
            if (o.kind === 'sustained') {
                nextOrbs.push(o);
                continue;
            }
            o.age += dt;
            if (o.age >= o.life) {
                if (o.kind === 'ambient') {
                    o.age = 0;
                    nextOrbs.push(o);
                }
                continue;
            }
            const p = o.age / o.life;
            o.x += o.vx * dt * cfg.fxSpeed;
            o.y += o.vy * dt * cfg.fxSpeed;
            if (o.x < 0.04 || o.x > 0.96) o.vx *= -1;
            if (o.y < 0.04 || o.y > 0.96) o.vy *= -1;
            o.radius = o.rStart + (o.rEnd - o.rStart) * Math.pow(p, o.kind === 'kick' ? 0.55 : 0.7);
            if (o.kind === 'kick') {
                const fadeIn = Math.min(1, p / 0.14);
                o.alpha = o.peakAlpha * fadeIn * Math.pow(Math.max(0, 1 - p), 1.5);
            } else if (o.kind === 'spark') {
                const fadeIn = Math.min(1, p / 0.2);
                o.alpha = o.peakAlpha * fadeIn * Math.pow(Math.max(0, 1 - p), 1.45);
            } else {
                const fadeIn = Math.min(1, p / 0.25);
                o.alpha = o.peakAlpha * fadeIn * Math.pow(Math.max(0, 1 - p), 1.15);
            }
            nextOrbs.push(o);
        }
        bgState.orbs = nextOrbs;
    }

    function fitCanvas(canvas, target, maxDpr = 2, scale = 1) {
        const rect = canvas.getBoundingClientRect();
        const dpr = Math.min(window.devicePixelRatio || 1, maxDpr) * scale;
        const width = Math.max(1, Math.round(rect.width * dpr));
        const height = Math.max(1, Math.round(rect.height * dpr));
        if (canvas.width !== width || canvas.height !== height) {
            canvas.width = width;
            canvas.height = height;
        }
        target.width = width;
        target.height = height;
    }

    function resizeCanvases() {
        fitCanvas(el.aura, auraCanvas, 1.25);
        const stageRect = el.stage.getBoundingClientRect();
        const stageMax = Math.max(stageRect.width, stageRect.height, 1);
        fitCanvas(el.field, fieldCanvas, 1, Math.min(0.5, 1024 / stageMax));
        fieldAxis();
        const active = view.activeLine;
        if (active >= 0) centerLine(active, true);
    }

    function fieldAxis() {
        const w = fieldCanvas.width;
        const h = fieldCanvas.height;
        if (!w || !h) return;
        field.axisX = w * 0.5;
        field.axisY = h * 0.5;
    }

    function drawGrain() {
        const size = 120;
        const canvas = document.createElement('canvas');
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext('2d');
        const data = ctx.createImageData(size, size);
        for (let i = 0; i < data.data.length; i += 4) {
            const value = 128 + (Math.random() - 0.5) * 160;
            data.data[i] = value;
            data.data[i + 1] = value;
            data.data[i + 2] = value;
            data.data[i + 3] = 26;
        }
        ctx.putImageData(data, 0, 0);
        el.grain.style.backgroundImage = `url(${canvas.toDataURL('image/png')})`;
    }

    // Minimal 2D fallback only when WebGL2 is unavailable.
    function drawFieldFallback2D(ctx, w, h, colours, presence) {
        const css = (c, a) => `rgba(${Math.round(c.r)}, ${Math.round(c.g)}, ${Math.round(c.b)}, ${a})`;
        ctx.clearRect(0, 0, w, h);
        ctx.globalCompositeOperation = 'lighter';
        const isRor = bgState.mix > 0.5;
        const t = bgState.time;
        for (let i = 0; i < 4; i += 1) {
            const angle = t * (0.22 + i * 0.06) + i * 1.57;
            const dx = Math.cos(angle) * w * (isRor ? 0.24 : 0.32);
            const dy = Math.sin(angle * 0.85) * h * 0.26;
            const r = Math.min(w, h) * (0.38 + view.levels.low * 0.14);
            const col = colours[i % 3];
            const centers = isRor
                ? [[w * 0.5 - Math.abs(dx), h * 0.5 + dy], [w * 0.5 + Math.abs(dx), h * 0.5 + dy]]
                : [[w * 0.5 + dx, h * 0.5 + dy]];
            for (const [cx, cy] of centers) {
                const g = ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
                g.addColorStop(0, css(col, (0.24 + view.kick * 0.16) * presence));
                g.addColorStop(1, css(col, 0));
                ctx.fillStyle = g;
                ctx.fillRect(0, 0, w, h);
            }
        }
        ctx.globalCompositeOperation = 'source-over';
    }

    function drawField(now, dt, playing) {
        const w = fieldCanvas.width;
        const h = fieldCanvas.height;
        if (!w || !h) return;

        const colours = view.fieldColours.current;
        const target = view.fieldColours.target;
        const ease = REDUCED ? 1 : 1 - Math.exp(-dt / 1.1);
        for (let i = 0; i < 3; i += 1) {
            const c = colours[i];
            const goal = target[i];
            c.r += (goal.r - c.r) * ease;
            c.g += (goal.g - c.g) * ease;
            c.b += (goal.b - c.b) * ease;
        }

        if (!REDUCED) {
            bgState.mix += (bgState.targetMix - bgState.mix) * (1 - Math.exp(-dt / 0.22));
            if (Math.abs(bgState.mix - bgState.targetMix) < 0.001) bgState.mix = bgState.targetMix;

            if (playing) {
                bgState.time += dt * cfg.fxSpeed * (0.85 + view.levels.low * 0.3 + view.levels.mid * 0.22);
                bgState.morphTime += dt * cfg.fxSpeed * (0.75 + view.levels.low * 0.65 + view.levels.mid * 0.45 + view.kick * 1.4);
            }
        }

        const presence = (view.track ? 1 : 0.62) * cfg.fxIntensity;
        updateSynOrbs(now, playing ? dt : 0, colours, playing);

        const pipe = initFieldGl();
        if (!pipe) {
            const ctx = el.field.getContext('2d');
            if (ctx) drawFieldFallback2D(ctx, w, h, colours, presence);
            return;
        }

        const { gl, prog, vao, coverTex, u } = pipe;
        gl.viewport(0, 0, w, h);
        gl.useProgram(prog);
        gl.bindVertexArray(vao);

        gl.uniform1f(u.time, REDUCED ? 0 : bgState.time);
        gl.uniform1f(u.aspect, w / Math.max(1, h));
        gl.uniform1f(u.modeMix, bgState.mix);
        gl.uniform1f(u.presence, presence);
        gl.uniform4f(
            u.bands,
            playing ? view.kick : 0,
            playing ? view.levels.low : 0,
            playing ? view.levels.mid : 0,
            playing ? view.levels.high : 0,
        );
        gl.uniform2f(u.morph, REDUCED ? 0 : bgState.morphTime, 0);
        gl.uniform2f(u.par, pointer.x, pointer.y);

        const c0 = colours[0];
        const c1 = colours[1];
        const c2 = colours[2];
        const c3 = tint(c2, 24, 1.18, 1.14);
        gl.uniform3f(u.c0, c0.r / 255, c0.g / 255, c0.b / 255);
        gl.uniform3f(u.c1, c1.r / 255, c1.g / 255, c1.b / 255);
        gl.uniform3f(u.c2, c2.r / 255, c2.g / 255, c2.b / 255);
        gl.uniform3f(u.c3, c3.r / 255, c3.g / 255, c3.b / 255);

        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, coverTex);
        gl.uniform1i(u.coverTex, 0);
        gl.uniform1f(u.hasCover, pipe.hasCover);
        gl.uniform1f(u.bassDuck, bgState.bassDuck);

        const orbCount = Math.min(MAX_ORBS, bgState.orbs.length);
        for (let i = 0; i < orbCount; i += 1) {
            const o = bgState.orbs[i];
            const k = i * 4;
            const isAmb = o.kind === 'ambient';
            orbPosData[k] = o.x;
            orbPosData[k + 1] = o.y;
            orbPosData[k + 2] = o.radius;
            orbPosData[k + 3] = o.softness;
            orbColorData[k] = o.r;
            orbColorData[k + 1] = o.g;
            orbColorData[k + 2] = o.b;
            orbColorData[k + 3] = isAmb ? o.alpha * bgState.ambientGain : o.alpha;
            orbMetaData[k] = o.band;
            orbMetaData[k + 1] = isAmb ? 1 : 0;
            orbMetaData[k + 2] = 0;
            orbMetaData[k + 3] = 0;
        }
        gl.uniform1i(u.orbCount, orbCount);
        gl.uniform4fv(u.orbPos, orbPosData);
        gl.uniform4fv(u.orbColor, orbColorData);
        gl.uniform4fv(u.orbMeta, orbMetaData);

        gl.drawArrays(gl.TRIANGLES, 0, 3);
    }

    function readLevels(now, dt) {
        if (REDUCED) {
            view.levels.low = 0;
            view.levels.mid = 0;
            view.levels.high = 0;
            view.levels.kick = 0;
            return;
        }

        const live = freshLive();
        if (live && !view.audioSeen) {
            view.levels.low = clamp01(live.low);
            view.levels.mid = clamp01(live.mid);
            view.levels.high = clamp01(live.high);
            const impulse = clamp01(live.kick);
            view.kick = Math.max(impulse, view.kick * Math.exp(-dt / 0.14));
            view.levels.kick = view.kick;
            return;
        }

        let low = 0;
        let mid = 0;
        let high = 0;
        let pan = 0;
        if (view.audioSeen && now - view.audioAt < 1500) {
            let leftSum = 0;
            let rightSum = 0;
            for (let i = 0; i < 10; i += 1) {
                const l = view.audio[i];
                const r = view.audio[64 + i];
                low += (l + r) * 0.5;
            }
            for (let i = 10; i < 32; i += 1) {
                const l = view.audio[i];
                const r = view.audio[64 + i];
                mid += (l + r) * 0.5;
                leftSum += l;
                rightSum += r;
            }
            for (let i = 32; i < 64; i += 1) {
                const l = view.audio[i];
                const r = view.audio[64 + i];
                high += (l + r) * 0.5;
                leftSum += l * 1.4;
                rightSum += r * 1.4;
            }
            low = clamp01((low / 10) * 1.35);
            mid = clamp01((mid / 22) * 1.2);
            high = clamp01((high / 32) * 1.1);
            pan = Math.max(-1, Math.min(1, ((rightSum - leftSum) / (rightSum + leftSum + 0.001)) * 1.8));
        }

        if (low > view.kickBase + 0.045 && now - view.lastKickAt > 220) {
            view.kick = Math.max(view.kick, Math.min(1, (low - view.kickBase) * 2.6 + 0.3));
            view.lastKickAt = now;
        }
        view.kickBase += (low - view.kickBase) * Math.min(1, dt * 3.2);
        view.kick *= Math.exp(-dt / 0.14);

        if (live) {
            view.kick = Math.max(view.kick, clamp01(live.kick));
        }

        const react = cfg.audioReactivity;
        view.levels.low = clamp01(low * react);
        view.levels.mid = clamp01(mid * react);
        view.levels.high = clamp01(high * react);
        view.levels.pan = pan;
        view.kick = clamp01(view.kick * react);
        view.levels.kick = view.kick;
    }

    function drawAura(snap, now, dt) {
        const canvas = el.aura;
        const width = auraCanvas.width;
        const height = auraCanvas.height;
        if (!width || !height) return;
        const ctx = canvas.getContext('2d');
        ctx.clearRect(0, 0, width, height);

        const level = view.levels;
        const presence = snap.track ? 1 : 0.4;
        const cx = width / 2;
        const cy = height / 2;
        const outer = width * 0.3645;
        const playing = snap.playing && !snap.paused;
        const pulse = level.low * 0.7 + level.kick * 0.3;

        const glow = ctx.createRadialGradient(cx, cy, outer * 0.2, cx, cy, outer * (1.16 + level.low * 0.08));
        glow.addColorStop(0, rgba(palette.accent, (0.07 + pulse * 0.11) * presence));
        glow.addColorStop(0.58, rgba(palette.c1, (0.055 + level.kick * 0.08) * presence));
        glow.addColorStop(1, rgba(palette.c1, 0));
        ctx.fillStyle = glow;
        ctx.fillRect(0, 0, width, height);

        ctx.beginPath();
        ctx.arc(cx, cy, outer + 1, 0, TAU);
        ctx.strokeStyle = rgba(palette.accent, 0.1 * presence);
        ctx.lineWidth = 1;
        ctx.stroke();

        const live = !REDUCED && view.audioSeen && now - view.audioAt < 1500;
        const hasAudio = live || (!REDUCED && playing && (level.low + level.mid + level.high > 0.02));
        if (hasAudio) {
            if (playing) auraState.phase += dt * (0.16 + level.low * 0.12);
            const count = 64;
            const scale = Math.max(0.55, width / 900);
            const decay = Math.exp(-dt / 0.16);
            const peakFall = dt * 0.42;
            const tSec = now / 1000;
            ctx.lineCap = 'round';
            for (let i = 0; i < count; i += 1) {
                const norm = i / count;
                let raw;
                if (live) {
                    raw = clamp01((view.audio[i] + view.audio[64 + i]) * 0.5);
                } else {
                    // Reactive envelope from Ciacco bridge levels when WE FFT is absent.
                    const bandVal = norm < 0.28 ? level.low : norm < 0.65 ? level.mid : level.high;
                    raw = clamp01(
                        bandVal * (0.55 + 0.45 * Math.sin(tSec * 4.2 + i * 0.55) * Math.cos(tSec * 1.9 - i * 0.22)) +
                            (norm < 0.18 ? level.kick * 0.35 : 0),
                    );
                }
                const prev = auraState.bars[i];
                const bar = raw > prev ? prev + (raw - prev) * 0.45 : prev * decay;
                auraState.bars[i] = bar;
                const peak = Math.max(bar, auraState.peaks[i] - peakFall);
                auraState.peaks[i] = peak;

                if (bar < 0.015 && peak < 0.02) continue;
                const angle = auraState.phase + norm * TAU - Math.PI / 2;
                const inner = outer + 2;
                const maxLen = (15 + level.high * 18 + level.kick * 8) * scale;
                const len = (2.5 + bar * maxLen);
                const cos = Math.cos(angle);
                const sin = Math.sin(angle);
                const barHex = norm < 0.3 ? palette.c1 : norm < 0.66 ? palette.c2 : palette.accent;
                const activeMul = playing ? 1 : 0.4;

                ctx.beginPath();
                ctx.moveTo(cx + cos * inner, cy + sin * inner);
                ctx.lineTo(cx + cos * (inner + len), cy + sin * (inner + len));
                ctx.strokeStyle = rgba(barHex, (0.18 + bar * 0.6) * activeMul);
                ctx.lineWidth = (1.0 + bar * 1.15) * scale;
                ctx.stroke();

                if (peak > 0.08) {
                    const pDist = inner + 4 * scale + peak * maxLen;
                    ctx.beginPath();
                    ctx.arc(cx + cos * pDist, cy + sin * pDist, (0.95 + peak * 0.8) * scale, 0, TAU);
                    ctx.fillStyle = rgba(palette.accent, (0.28 + peak * 0.55) * activeMul);
                    ctx.fill();
                }
            }
        }

        if (playing && level.kick > 0.5 && now - auraState.lastRingAt > 460) {
            auraState.lastRingAt = now;
            auraState.rings.push({ r: outer * 0.98, a: 0.26 });
            if (auraState.rings.length > 3) auraState.rings.shift();
        }
        auraState.rings = auraState.rings.filter((ring) => {
            ring.r += dt * outer * 0.5;
            ring.a *= Math.exp(-dt / 0.8);
            if (ring.a < 0.02) return false;
            ctx.beginPath();
            ctx.arc(cx, cy, ring.r, 0, TAU);
            ctx.strokeStyle = rgba(palette.accent, ring.a * presence);
            ctx.lineWidth = 1.1;
            ctx.stroke();
            return true;
        });
    }

    // ---------- motion ----------

    function rotorAngle(rotor) {
        const transform = getComputedStyle(rotor.el).transform;
        if (!transform || transform === 'none') return 0;
        const matrix = new DOMMatrixReadOnly(transform);
        const deg = (Math.atan2(matrix.b, matrix.a) * 180) / Math.PI;
        return deg < 0 ? deg + 360 : deg;
    }

    function startRotor(rotor, from) {
        rotor.settle?.cancel();
        rotor.settle = null;
        if (rotor.spin) return;
        rotor.spin = rotor.el.animate(
            [{ transform: 'rotate(0deg)' }, { transform: `rotate(${360 * rotor.direction}deg)` }],
            { duration: rotor.duration, iterations: Infinity, easing: 'linear' },
        );
        const fraction = rotor.direction > 0 ? from / 360 : 1 - from / 360;
        rotor.spin.currentTime = fraction * rotor.duration;
    }

    function settleRotor(rotor) {
        if (!rotor.spin) return;
        const from = rotorAngle(rotor);
        rotor.spin.cancel();
        rotor.spin = null;
        if (from < 0.5 || from > 359.5) {
            rotor.el.style.transform = 'rotate(0deg)';
            return;
        }
        const speed = 360 / rotor.duration;
        const duration = Math.min(1800, Math.max(420, (360 - from) / speed));
        rotor.settle = rotor.el.animate(
            [{ transform: `rotate(${from}deg)` }, { transform: 'rotate(360deg)' }],
            { duration, easing: 'cubic-bezier(0.4, 0.4, 0.2, 1)' },
        );
        rotor.settle.onfinish = () => {
            rotor.el.style.transform = 'rotate(0deg)';
            rotor.settle = null;
        };
    }

    function syncRotors(playing) {
        if (REDUCED) return;
        for (const rotor of rotors) {
            if (playing && !rotor.spin) {
                const from = rotor.settle ? rotorAngle(rotor) : 0;
                startRotor(rotor, from);
            } else if (!playing && rotor.spin) {
                settleRotor(rotor);
            }
        }
    }

    function boostRotors() {
        if (!rotors.some((rotor) => rotor.spin)) return;
        view.boostUntil = performance.now() + 1150;
    }

    // The header mark is the app's BrandMark: the C turns while music plays and
    // winds down to upright instead of snapping back.
    function brandAngle() {
        if (!el.brandRotor) return 0;
        const transform = getComputedStyle(el.brandRotor).transform;
        if (!transform || transform === 'none') return 0;
        const matrix = new DOMMatrixReadOnly(transform);
        const deg = (Math.atan2(matrix.b, matrix.a) * 180) / Math.PI;
        return deg < 0 ? deg + 360 : deg;
    }

    function setBrandLive(live) {
        if (!el.brandRotor || !el.brandMark || live === view.brandLive) return;
        view.brandLive = live;
        el.brandMark.classList.toggle('is-live', live);
        el.brandMark.classList.remove('is-settling');
        if (REDUCED) return;

        const from = brandAngle();
        view.brandSpin?.cancel();
        view.brandSpin = null;
        view.brandSettle?.cancel();
        view.brandSettle = null;

        if (live) {
            view.brandSpin = el.brandRotor.animate(
                [{ transform: 'rotate(0deg)' }, { transform: 'rotate(360deg)' }],
                { duration: 3000, iterations: Infinity, easing: 'linear' },
            );
            view.brandSpin.currentTime = (from / 360) * 3000;
        } else if (from > 1) {
            el.brandMark.classList.add('is-settling');
            const duration = Math.min(1500, Math.max(320, (360 - from) / 0.12));
            view.brandSettle = el.brandRotor.animate(
                [{ transform: `rotate(${from}deg)` }, { transform: 'rotate(360deg)' }],
                { duration, easing: 'cubic-bezier(0.4, 0.4, 0.2, 1)' },
            );
            view.brandSettle.onfinish = () => {
                el.brandMark.classList.remove('is-settling');
                view.brandSettle = null;
            };
        }
    }

    function updateStage(dt, playing, now) {
        const target = clamp01(view.levels.low * 0.7 + view.levels.mid * 0.3);
        view.energy += (target - view.energy) * (1 - Math.exp(-dt / 0.14));
        // Sleeve pulse lags slightly behind the C for physical depth.
        bgState.sleeveKick += (view.kick - bgState.sleeveKick) * (1 - Math.exp(-dt / 0.09));

        if (!REDUCED && playing) {
            bgState.rulePhase = (bgState.rulePhase + dt * (28 + view.levels.mid * 46)) % 100;
        }

        // The record and header mark follow the music: faster under bass, surge on kick.
        const boost = now < view.boostUntil ? 2.15 : 1;
        const wantRate = cfg.fxSpeed * boost * (1 + view.levels.low * 0.4 + view.kick * 0.6);
        view.rotorRate += (wantRate - view.rotorRate) * (1 - Math.exp(-dt / 0.16));
        for (const rotor of rotors) {
            if (rotor.spin) rotor.spin.playbackRate = view.rotorRate;
        }
        if (view.brandSpin) {
            view.brandSpin.playbackRate = view.rotorRate;
        }

        if (REDUCED || !cfg.mouseParallax) {
            pointer.x = 0;
            pointer.y = 0;
        } else {
            const ease = 1 - Math.exp(-dt / 0.32);
            pointer.x += (pointer.tx - pointer.x) * ease;
            pointer.y += (pointer.ty - pointer.y) * ease;
        }
        field.parX = pointer.x * 14;
        field.parY = pointer.y * 10;

        // These vars feed shadows and filters; 15 Hz looks identical and keeps
        // Chromium from repainting the C at the display's full refresh rate.
        if (!view.lastStyleAt || now - view.lastStyleAt >= 66) {
            view.lastStyleAt = now;
            const energyStr = view.energy.toFixed(3);
            const kickStr = view.kick.toFixed(3);
            const midStr = view.levels.mid.toFixed(3);
            const highStr = view.levels.high.toFixed(3);

            el.stage.style.setProperty('--energy', energyStr);
            el.stage.style.setProperty('--kick', kickStr);
            el.stage.style.setProperty('--mid', midStr);
            el.stage.style.setProperty('--high', highStr);

            el.cStage.style.setProperty('--energy', energyStr);
            el.cStage.style.setProperty('--kick', kickStr);
            el.coverBtn.style.setProperty('--sleeve-kick', bgState.sleeveKick.toFixed(3));
            el.brandRotor?.style.setProperty('--mark-energy', energyStr);
            if (playing) {
                el.stage.style.setProperty('--rule-pos', `${bgState.rulePhase.toFixed(1)}%`);
            }
            el.cStage.style.setProperty('--par-x', `${(pointer.x * 9).toFixed(2)}px`);
            el.cStage.style.setProperty('--par-y', `${(pointer.y * 7).toFixed(2)}px`);
            el.coverBtn.style.setProperty('--tilt-x', `${(-pointer.y * 5.2).toFixed(2)}deg`);
            el.coverBtn.style.setProperty('--tilt-y', `${(pointer.x * 5.2).toFixed(2)}deg`);
        }
    }

    function bindPointer() {
        const reset = () => {
            pointer.tx = 0;
            pointer.ty = 0;
        };
        window.addEventListener(
            'pointermove',
            (event) => {
                if (REDUCED || !cfg.mouseParallax) return;
                pointer.tx = clamp01(event.clientX / window.innerWidth) * 2 - 1;
                pointer.ty = clamp01(event.clientY / window.innerHeight) * 2 - 1;
                // Wake the idle frame cap so parallax stays responsive.
                if (!view.isPlaying) lastFrame = 0;
            },
            { passive: true },
        );
        window.addEventListener('pointerleave', reset);
    }

    // ---------- loop ----------

    function updateDemo(now, dt) {
        const demo = view.demo;
        if (demo.playing) {
            demo.position += dt * 1000;
            if (demo.position > demo.duration) demo.position = 30_000;
        }

        const seconds = now / 1000;
        const beat = Math.exp(-((seconds % 1.8) / 0.18));
        for (let i = 0; i < 64; i += 1) {
            let value =
                (0.5 + 0.5 * Math.sin(seconds * 2.05 - i * 0.42)) *
                Math.exp(-i * 0.055) *
                (0.55 + 0.45 * Math.sin(seconds * 0.17 + i * 0.09));
            if (i < 6) value += beat * 1.1;
            value = Math.max(0, value) * 0.85 * (demo.playing ? 1 : 0.35);
            view.audio[i] = value;
            view.audio[64 + i] = value * (0.85 + 0.15 * Math.sin(seconds * 0.7 + i * 0.13));
        }
        view.audioSeen = !REDUCED;
        view.audioAt = now;
    }

    let lastFrame = performance.now();

    function frame(now) {
        // Playing runs at the configured rate; idle is a static scene, so a few
        // frames per second are enough (pointer movement wakes it); paused stops.
        const paused = document.hidden || cfg.pausedByWe;
        const limit = paused
            ? 1
            : view.isPlaying
              ? cfg.fpsLimit || 60
              : Math.min(cfg.fpsLimit || 6, 6);
        if (limit > 0 && now - lastFrame < 1000 / limit - 1) {
            requestAnimationFrame(frame);
            return;
        }
        const dt = Math.min(0.05, Math.max(0, (now - lastFrame) / 1000));
        lastFrame = now;

        if (!paused) {
            if (view.demo) updateDemo(now, dt);
            const snap = snapshot(now);
            if (snap.key !== view.trackKey) applyTrack(snap);
            readLevels(now, dt);
            const playing = snap.playing && !snap.paused;
            view.isPlaying = playing;
            if (playing && !REDUCED) {
                wave.phase += dt * cfg.fxSpeed * (4.6 + view.levels.low * 2.6);
            }
            syncRotors(playing);
            updateStage(dt, playing, now);
            updateTransport(snap);
            updateLyrics(displayPosition(snap));

            const fieldDt = Math.min(0.05, Math.max(0, (now - view.lastFieldAt) / 1000));
            if (fieldDt >= 0.033) {
                view.lastFieldAt = now;
                drawField(now, fieldDt, playing);
            }
            const auraDt = Math.min(0.05, Math.max(0, (now - view.lastAuraAt) / 1000));
            if (cfg.showAura && auraDt >= 0.033) {
                view.lastAuraAt = now;
                drawAura(snap, now, auraDt);
            }
        }
        requestAnimationFrame(frame);
    }

    // ---------- boot ----------

    // The mask only serves the one-time draw-in; keeping it costs ~7 ms/frame.
    function releaseRibbonMask() {
        el.cRibbon.querySelectorAll('[mask]').forEach((group) => group.removeAttribute('mask'));
        byId('c-draw-mask')?.remove();
    }
    setTimeout(releaseRibbonMask, 3200);

    applyConfigToDom();
    setBgMode(bgState.mode, false);
    drawGrain();
    bindPointer();
    resizeCanvases();
    initFieldGl();
    if (typeof ResizeObserver === 'function') {
        const observer = new ResizeObserver(resizeCanvases);
        observer.observe(el.stage);
    } else {
        window.addEventListener('resize', resizeCanvases);
    }

    if (!DEMO) {
        registerWallpaperEngine();
        startBridgePoll();
    }
    document.addEventListener('visibilitychange', () => {
        if (!document.hidden) lastFrame = 0;
    });
    requestAnimationFrame(frame);
})();
