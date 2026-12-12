import './app.css';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { mount } from 'svelte';
import App from './App.svelte';
import FloatingPlayer from './lib/components/FloatingPlayer.svelte';
import { isTauriRuntime } from './lib/api';

// Auxiliary windows load the same bundle; the label picks the root component.
const windowLabel = isTauriRuntime() ? getCurrentWindow().label : 'main';
const target = document.getElementById('app')!;

if (windowLabel === 'floating-player') {
    document.documentElement.dataset.window = 'floating-player';
}

const app =
    windowLabel === 'floating-player'
        ? mount(FloatingPlayer, { target })
        : mount(App, { target });

export default app;
