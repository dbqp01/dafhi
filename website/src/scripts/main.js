import { animate } from 'animejs';
import { tracks } from '../data/tracks.js';

const root = document.documentElement;
const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
const clamp = (v, min, max) => Math.min(max, Math.max(min, v));

/* ---------------------------------------------------------------- accent
   The app paints its logo from the cover that plays. The page does the same:
   the base is mono, and the current track lends its colour to the accent. */
let currentAccent = [237, 237, 237];
let accentToken = 0;

function hexToRgb(hex) {
    const clean = hex.replace('#', '');
    return [0, 2, 4].map((i) => parseInt(clean.slice(i, i + 2), 16));
}

function setAccent(hex, duration = 900) {
    const target = hexToRgb(hex);
    const start = currentAccent.slice();
    const token = ++accentToken;
    if (reduced) {
        currentAccent = target;
        root.style.setProperty('--accent', `rgb(${target[0]} ${target[1]} ${target[2]})`);
        return;
    }
    const state = { p: 0 };
    animate(state, {
        p: 1,
        duration,
        ease: 'inOutQuad',
        onUpdate: () => {
            if (token !== accentToken) return;
            const next = start.map((v, i) => Math.round(v + (target[i] - v) * state.p));
            currentAccent = next;
            root.style.setProperty('--accent', `rgb(${next[0]} ${next[1]} ${next[2]})`);
        },
    });
}

const now = document.querySelector('[data-now]');
if (now) {
    const cover = now.querySelector('[data-now-cover]');
    const titleEl = now.querySelector('[data-now-title]');
    const artistEl = now.querySelector('[data-now-artist]');
    let index = 0;

    function showTrack(nextIndex) {
        const track = tracks[nextIndex];
        cover.src = track.cover;
        titleEl.textContent = track.title;
        artistEl.textContent = track.artist;
        if (!reduced) {
            animate(now, { opacity: [0.55, 1], duration: 460, ease: 'outQuad' });
            animate(cover, { scale: [0.94, 1], duration: 460, ease: 'outQuad' });
        }
        setAccent(track.accent);
    }

    if (!reduced) {
        setTimeout(() => setAccent(tracks[0].accent), 700);
        setInterval(() => {
            index = (index + 1) % tracks.length;
            showTrack(index);
        }, 10000);
    } else {
        setAccent(tracks[0].accent, 0);
    }
}

/* ---------------------------------------------------------------- equalizer */
const eq = document.querySelector('[data-eq]');
if (eq) {
    const bands = [...eq.querySelectorAll('.eq__band')];
    const presetButtons = [...eq.querySelectorAll('[data-eq-preset]')];
    const readout = eq.querySelector('[data-eq-readout]');
    const bypass = eq.querySelector('[data-eq-bypass]');
    const presets = {
        plano: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        calido: [3.5, 3, 2, 1, 0, -0.5, -1, -0.5, 0.5, 1.5],
        vocal: [-3, -2, -1, 0.5, 2, 3.5, 3, 1.5, 0, -1],
        noche: [4, 3, 2, 0.5, -1, -2, -2.5, -1.5, 0, 1],
    };
    const names = { plano: 'Plano', calido: 'Cálido', vocal: 'Vocal', noche: 'Nocturno', custom: 'A tu gusto' };
    let values = bands.map(() => 0);
    let activePreset = 'plano';
    let presetToken = 0;

    function paintBand(i) {
        const gain = values[i];
        const thumb = ((12 - gain) / 24) * 100;
        const fillTop = gain >= 0 ? thumb : 50;
        const fillHeight = (Math.abs(gain) / 24) * 100;
        const el = bands[i];
        el.style.setProperty('--thumb', `${thumb}%`);
        el.style.setProperty('--fill-top', `${fillTop}%`);
        el.style.setProperty('--fill-h', `${fillHeight}%`);
        el.setAttribute('aria-valuenow', String(Math.round(gain * 10) / 10));
        el.setAttribute('aria-valuetext', `${gain.toFixed(1)} decibelios`);
    }

    function paint() {
        bands.forEach((_, i) => paintBand(i));
        const peak = Math.max(...values.map((v) => Math.abs(v)));
        readout.textContent = peak > 0 ? `${names[activePreset]}, ${peak.toFixed(1)} dB máx` : `${names[activePreset]}, 0 dB`;
    }

    function markPreset() {
        presetButtons.forEach((button) => button.setAttribute('aria-pressed', String(button.dataset.eqPreset === activePreset)));
    }

    function applyPreset(id) {
        activePreset = id;
        markPreset();
        const target = presets[id];
        const start = values.slice();
        const token = ++presetToken;
        const state = { p: 0 };
        if (reduced) {
            values = target.slice();
            paint();
            return;
        }
        animate(state, {
            p: 1,
            duration: 420,
            ease: 'outQuad',
            onUpdate: () => {
                if (token !== presetToken) return;
                values = start.map((v, i) => v + (target[i] - v) * state.p);
                paint();
            },
        });
    }

    function setBypass(on) {
        eq.classList.toggle('is-bypassed', on);
        bypass.setAttribute('aria-pressed', String(on));
        bypass.textContent = on ? 'Activar' : 'Desactivar';
    }

    bands.forEach((band, i) => {
        const track = band.querySelector('.eq__track');

        const setFromPointer = (event) => {
            const rect = track.getBoundingClientRect();
            const gain = clamp(12 - ((event.clientY - rect.top) / rect.height) * 24, -12, 12);
            values[i] = Math.round(gain * 2) / 2;
            activePreset = 'custom';
            markPreset();
            paint();
        };

        band.addEventListener('pointerdown', (event) => {
            event.preventDefault();
            band.setPointerCapture(event.pointerId);
            presetToken++;
            setFromPointer(event);
        });
        band.addEventListener('pointermove', (event) => {
            if (!band.hasPointerCapture(event.pointerId)) return;
            setFromPointer(event);
        });
        band.addEventListener('pointerup', (event) => {
            if (band.hasPointerCapture(event.pointerId)) band.releasePointerCapture(event.pointerId);
        });

        band.addEventListener('keydown', (event) => {
            const step = event.shiftKey ? 3 : 1;
            if (event.key === 'ArrowUp' || event.key === 'ArrowRight') values[i] = clamp(values[i] + step, -12, 12);
            else if (event.key === 'ArrowDown' || event.key === 'ArrowLeft') values[i] = clamp(values[i] - step, -12, 12);
            else if (event.key === 'Home') values[i] = 0;
            else return;
            event.preventDefault();
            presetToken++;
            activePreset = 'custom';
            markPreset();
            paint();
        });
    });

    presetButtons.forEach((button) => {
        button.addEventListener('click', () => applyPreset(button.dataset.eqPreset));
    });
    bypass.addEventListener('click', () => setBypass(bypass.getAttribute('aria-pressed') !== 'true'));

    paint();
}

/* ---------------------------------------------------------------- lyrics */
const lyr = document.querySelector('[data-lyrics]');
if (lyr) {
    const lines = [...lyr.querySelectorAll('.lyric-line')];
    const toggle = lyr.querySelector('[data-lyr-toggle]');
    const restart = lyr.querySelector('[data-lyr-restart]');
    const range = lyr.querySelector('[data-lyr-progress]');
    const status = lyr.querySelector('[data-status]');
    const engineReadout = lyr.querySelector('[data-engine-readout]');
    const engines = [...lyr.querySelectorAll('[data-engine]')];
    const total = lyr.querySelectorAll('.lyric-word').length;
    const DURATION = 24000;
    let progress = 0.22;
    let playing = false;
    let raf = 0;
    let last = 0;

    function paint() {
        const lit = Math.round(progress * total);
        let offset = 0;
        lines.forEach((line, li) => {
            const words = [...line.querySelectorAll('.lyric-word')];
            const start = offset;
            const end = offset + words.length;
            const isActive = lit === 0 ? li === 0 : lit >= total ? li === lines.length - 1 : lit > start && lit <= end;
            words.forEach((word, wi) => word.classList.toggle('is-lit', start + wi < lit));
            line.classList.toggle('is-active', isActive);
            line.classList.toggle('is-past', end <= lit && !isActive);
            offset = end;
        });
        range.value = String(Math.round(progress * 1000));
        range.style.setProperty('--range-fill', `${progress * 100}%`);
    }

    function stop() {
        playing = false;
        cancelAnimationFrame(raf);
        toggle.textContent = 'Reproducir';
    }

    function frame(time) {
        if (!last) last = time;
        const delta = time - last;
        last = time;
        progress = Math.min(1, progress + delta / DURATION);
        paint();
        if (progress >= 1) {
            stop();
            status.textContent = 'Alineado';
            toggle.textContent = 'Reproducir';
            return;
        }
        raf = requestAnimationFrame(frame);
    }

    function play() {
        if (progress >= 1) progress = 0;
        playing = true;
        last = 0;
        status.textContent = 'Alineando';
        toggle.textContent = 'Pausar';
        raf = requestAnimationFrame(frame);
    }

    toggle.addEventListener('click', () => {
        if (playing) {
            stop();
            status.textContent = 'Pausado';
        } else {
            play();
        }
    });

    restart.addEventListener('click', () => {
        stop();
        progress = 0;
        paint();
        status.textContent = 'Listo';
    });

    range.addEventListener('input', () => {
        stop();
        progress = Number(range.value) / 1000;
        paint();
        status.textContent = 'Pausado';
    });

    engines.forEach((engine) => {
        engine.addEventListener('click', () => {
            engines.forEach((other) => other.setAttribute('aria-pressed', String(other === engine)));
            engineReadout.textContent = `${engine.dataset.engine}, ${engine.dataset.engine === 'Studio' ? 'GPU' : 'en tu equipo'}`;
            stop();
            progress = 0.22;
            paint();
            status.textContent = 'Alineando';
            setTimeout(() => {
                if (!playing) status.textContent = 'Listo';
            }, 700);
        });
    });

    paint();
}

/* ---------------------------------------------------------------- sync */
const send = document.querySelector('[data-sync-send]');
if (send) {
    const status = document.querySelector('[data-sync-status]');
    const packet = document.querySelector('[data-sync-packet]');
    const rows = [...document.querySelectorAll('[data-sync-row]')];
    const state = document.querySelector('[data-sync-state]');
    let busy = false;

    send.addEventListener('click', () => {
        if (busy) return;
        busy = true;
        send.disabled = true;
        status.textContent = 'Emparejando con el móvil.';

        if (packet) {
            const rail = packet.parentElement;
            const width = rail.getBoundingClientRect().width;
            animate(packet, { x: [0, Math.max(0, width - 8)], opacity: [0, 1, 1, 0], duration: 1500, ease: 'inOutSine' });
        }

        setTimeout(() => {
            status.innerHTML = '<b>Emparejado.</b> La cola ya viajó al móvil.';
            state.textContent = 'En vivo';
            send.textContent = 'Emparejado';
            rows.forEach((row, i) => setTimeout(() => row.classList.add('is-done'), i * 200));
        }, 1500);

        setTimeout(() => {
            send.disabled = false;
            send.textContent = 'Emparejar Ciacco';
            status.textContent = 'Listo para otro equipo.';
            state.textContent = 'Listo';
            rows.forEach((row) => row.classList.remove('is-done'));
            busy = false;
        }, 7000);
    });
}

/* ---------------------------------------------------------------- themes */
const mini = document.querySelector('[data-theme-mini]');
if (mini) {
    const chips = [...document.querySelectorAll('[data-theme-id]')];
    chips.forEach((chip) => {
        chip.addEventListener('click', () => {
            chips.forEach((other) => other.setAttribute('aria-pressed', String(other === chip)));
            mini.style.setProperty('--mini-bg', chip.dataset.themeBg);
            mini.style.setProperty('--mini-ink', chip.dataset.themeInk);
            mini.style.setProperty('--mini-accent', chip.dataset.themeAccent);
            mini.style.setProperty('--mini-muted', `color-mix(in srgb, ${chip.dataset.themeInk} 66%, ${chip.dataset.themeBg})`);
        });
    });
}

/* ---------------------------------------------------------------- nav sheet */
const navToggle = document.querySelector('[data-nav-toggle]');
const navMenu = document.querySelector('#nav-menu');
if (navToggle && navMenu) {
    const setOpen = (open) => {
        navMenu.classList.toggle('is-open', open);
        navToggle.setAttribute('aria-expanded', String(open));
        navToggle.setAttribute('aria-label', open ? 'Cerrar menú' : 'Abrir menú');
    };
    navToggle.addEventListener('click', () => setOpen(navToggle.getAttribute('aria-expanded') !== 'true'));
    navMenu.querySelectorAll('a').forEach((link) => link.addEventListener('click', () => setOpen(false)));
    document.addEventListener('keydown', (event) => {
        if (event.key === 'Escape' && navMenu.classList.contains('is-open')) setOpen(false);
    });
}

/* the nav marks the section on screen */
if (navMenu) {
    const targets = [...navMenu.querySelectorAll('a[href^="#"]')]
        .map((link) => ({ link, section: document.querySelector(link.getAttribute('href')) }))
        .filter((item) => item.section);
    if (targets.length) {
        let queued = false;
        const mark = () => {
            queued = false;
            const line = scrollY + innerHeight * 0.35;
            let active = null; // nothing marked while the hero is on screen
            for (const item of targets) {
                if (item.section.getBoundingClientRect().top + scrollY <= line) active = item;
            }
            for (const item of targets) {
                if (item === active) item.link.setAttribute('aria-current', 'location');
                else item.link.removeAttribute('aria-current');
            }
        };
        addEventListener(
            'scroll',
            () => {
                if (queued) return;
                queued = true;
                requestAnimationFrame(mark);
            },
            { passive: true },
        );
        mark();
    }
}

/* ---------------------------------------------------------------- floating player */
const floatToggle = document.querySelector('[data-float-toggle]');
if (floatToggle) {
    const bar = document.querySelector('[data-float-bar]');
    floatToggle.addEventListener('click', () => {
        const hidden = bar.classList.toggle('is-hidden');
        floatToggle.setAttribute('aria-pressed', String(hidden));
        floatToggle.textContent = hidden ? 'Mostrar barra de Ciacco' : 'Ocultar barra de Ciacco';
    });
}
