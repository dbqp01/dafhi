<script lang="ts">
    import { Disc3, House, Tag, UserRound } from 'lucide-svelte';
    import { appStore } from '../stores/app.svelte';
    import type { NavSection } from '../types';

    // Four destinations only; the rest (playlists, folders, search, settings) is reached from Inicio.
    const tabs = [
        { id: 'home', label: 'Inicio', icon: House },
        { id: 'albums', label: 'Álbumes', icon: Disc3 },
        { id: 'artists', label: 'Artistas', icon: UserRound },
        { id: 'genres', label: 'Géneros', icon: Tag },
    ] satisfies { id: NavSection; label: string; icon: unknown }[];

    // Sections opened from Inicio keep Inicio lit; tapping it still goes home (not view-back).
    const underHome = new Set<NavSection>([
        'home',
        'highlights',
        'tracks',
        'folders',
        'playlists',
        'now-playing',
        'settings',
    ]);
</script>

<nav class="mobile-bottom-nav" aria-label="Navegación principal">
    {#each tabs as tab (tab.id)}
        {@const selected = appStore.activeSection === tab.id}
        {@const isActive = tab.id === 'home' ? underHome.has(appStore.activeSection) : selected}
        {@const Icon = tab.icon}
        <button
            class="m-nav-item"
            class:active={isActive}
            aria-current={isActive ? 'page' : undefined}
            onclick={() => {
                if (selected) {
                    appStore.runViewBack();
                } else {
                    appStore.setSection(tab.id);
                }
            }}
        >
            <span class="m-nav-icon">
                <Icon size={21} strokeWidth={isActive ? 2.2 : 1.7} />
            </span>
            <span class="m-nav-label">{tab.label}</span>
        </button>
    {/each}
</nav>

<style>
    .mobile-bottom-nav {
        display: none;
    }

    @media (max-width: 768px) {
        .mobile-bottom-nav {
            position: relative;
            display: grid;
            grid-template-columns: repeat(4, minmax(0, 1fr));
            height: calc(var(--mobile-nav-height) + var(--safe-bottom));
            padding-bottom: var(--safe-bottom);
            /* Opaque by default: touch devices would re-run a blur over the
               animating bloom every frame (see PlaybackBar for the same trade). */
            background: var(--bg-footer);
            border-top: 1px solid var(--border-subtle);
            flex-shrink: 0;
            z-index: 50;
        }

        @media (hover: hover) and (pointer: fine) {
            .mobile-bottom-nav {
                background: color-mix(in oklab, var(--bg-footer) 82%, transparent);
                backdrop-filter: blur(18px) saturate(1.2);
                -webkit-backdrop-filter: blur(18px) saturate(1.2);
            }
        }

        :global(:root[data-lite='true']) .mobile-bottom-nav {
            backdrop-filter: none;
            -webkit-backdrop-filter: none;
            background: var(--bg-footer);
        }

        .m-nav-item {
            position: relative;
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            gap: 3px;
            min-height: 48px;
            /* 11.5px muted text was 3.2:1 on the light footer. */
            color: var(--text-secondary);
            transition: color var(--dur-fast) var(--ease-out-quart);
        }

        .m-nav-item.active {
            color: var(--text-primary);
        }

        .m-nav-icon {
            display: grid;
            place-items: center;
            transition:
                transform 180ms var(--ease-out-quart),
                color var(--dur-fast) var(--ease-out-quart);
        }

        .m-nav-item.active .m-nav-icon {
            color: var(--accent-text);
        }

        .m-nav-item:active .m-nav-icon {
            transform: scale(0.9);
        }

        .m-nav-item:focus-visible {
            outline: 2px solid var(--accent-ring);
            outline-offset: -6px;
            border-radius: 12px;
        }

        .m-nav-label {
            font-size: 11.5px;
            font-weight: 500;
            letter-spacing: 0;
            transition: opacity var(--dur-fast) var(--ease-out-quart);
        }

        .m-nav-item.active .m-nav-label {
            font-weight: 600;
        }

        .m-nav-item:active .m-nav-label {
            opacity: 0.78;
        }

        @media (prefers-reduced-motion: reduce) {
            .m-nav-icon,
            .m-nav-label {
                transition: none;
            }

            .m-nav-item:active .m-nav-icon {
                transform: none;
            }
        }
    }
</style>
