//! Always-on-top floating player window (desktop only).

use tauri::{AppHandle, Manager};

pub const FLOATING_LABEL: &str = "floating-player";

#[cfg(not(target_os = "android"))]
const FLOATING_WIDTH: f64 = 360.0;
#[cfg(not(target_os = "android"))]
const FLOATING_HEIGHT: f64 = 440.0;
#[cfg(not(target_os = "android"))]
const MIN_FLOATING_WIDTH: f64 = 300.0;
#[cfg(not(target_os = "android"))]
const MIN_FLOATING_HEIGHT: f64 = 380.0;

#[derive(serde::Deserialize)]
pub struct FloatingBounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[tauri::command]
pub async fn open_floating_player(
    app: AppHandle,
    bounds: Option<FloatingBounds>,
) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        open_window(&app, bounds)
    }
    #[cfg(target_os = "android")]
    {
        let _ = (app, bounds);
        Err("El reproductor flotante solo está disponible en escritorio".to_string())
    }
}

#[tauri::command]
pub fn close_floating_player(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(FLOATING_LABEL) {
        window.close().map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn focus_main_window(app: AppHandle) {
    #[cfg(not(target_os = "android"))]
    crate::show_main_window(&app);
    #[cfg(target_os = "android")]
    let _ = app;
}

/// Transport from the floating window. Reuses the paired-phone path so the event
/// wakes the suspended main WebView and runs on its real queue.
#[tauri::command]
pub fn aux_player_control(action: String, position_ms: Option<u64>, volume: Option<f32>) {
    crate::emit_sync_control(crate::sync::server::SyncControlCommand {
        action,
        position_ms,
        volume,
        source_path: None,
    });
}

#[cfg(not(target_os = "android"))]
fn open_window(app: &AppHandle, bounds: Option<FloatingBounds>) -> Result<(), String> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    if let Some(window) = app.get_webview_window(FLOATING_LABEL) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }

    // Restore the user's last rectangle, clamped so a stale or corrupt value
    // cannot produce a degenerate window.
    let restored = bounds.and_then(|b| {
        (b.x.is_finite() && b.y.is_finite() && b.width.is_finite() && b.height.is_finite())
            .then_some((
                b.x,
                b.y,
                b.width.clamp(MIN_FLOATING_WIDTH, 1_600.0),
                b.height.clamp(MIN_FLOATING_HEIGHT, 1_600.0),
            ))
    });

    // A second WebView2 on the same data directory must reuse the main window's
    // browser args; differing args fail with HRESULT(0x8007139F).
    let main_browser_args = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .and_then(|window| window.additional_browser_args.clone());

    let mut builder =
        WebviewWindowBuilder::new(app, FLOATING_LABEL, WebviewUrl::App("index.html".into()))
            .title("Ciacco — Reproductor")
            .inner_size(FLOATING_WIDTH, FLOATING_HEIGHT)
            .min_inner_size(MIN_FLOATING_WIDTH, MIN_FLOATING_HEIGHT)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(true)
            .focused(false)
            .visible(false)
            // A transparent undecorated window draws its own rounded card and shadow.
            .shadow(false)
            // Avoids the white flash before the first paint (Windows).
            .no_redirection_bitmap(true);
    if let Some((x, y, width, height)) = restored {
        builder = builder.inner_size(width, height).position(x, y);
    }
    if let Some(args) = main_browser_args.as_deref() {
        builder = builder.additional_browser_args(args);
    }
    let window = builder.build().map_err(|err| err.to_string())?;

    window.on_window_event(|event| {
        if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
            crate::emit_floating_player_closed();
        }
    });

    // Saved bounds may point at a monitor that is no longer connected.
    let off_screen = restored.is_some_and(|(x, y, _, _)| !visible_on_monitor(&window, x, y));
    if restored.is_none() || off_screen {
        if off_screen {
            let _ = window.set_size(tauri::LogicalSize::new(FLOATING_WIDTH, FLOATING_HEIGHT));
        }
        position_bottom_right(&window);
    }
    window.show().map_err(|err| err.to_string())?;
    Ok(())
}

/// True when the saved top-left corner still lands on a connected monitor.
#[cfg(not(target_os = "android"))]
fn visible_on_monitor(window: &tauri::WebviewWindow, x: f64, y: f64) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return true;
    };
    if monitors.is_empty() {
        return true;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = x * scale;
    let py = y * scale;
    monitors.iter().any(|monitor| {
        let origin = monitor.position();
        let size = monitor.size();
        let left = f64::from(origin.x);
        let top = f64::from(origin.y);
        let right = left + f64::from(size.width);
        let bottom = top + f64::from(size.height);
        px + 48.0 >= left && px <= right - 48.0 && py + 24.0 >= top && py <= bottom - 24.0
    })
}

#[cfg(not(target_os = "android"))]
fn position_bottom_right(window: &tauri::WebviewWindow) {
    use tauri::LogicalPosition;

    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let scale = monitor.scale_factor();
    let monitor_size = monitor.size().to_logical::<f64>(scale);
    let monitor_pos = monitor.position().to_logical::<f64>(scale);
    // Monitor bounds include the taskbar; leave room for it.
    let margin = 24.0;
    let taskbar = 76.0;
    let x = monitor_pos.x + monitor_size.width - FLOATING_WIDTH - margin;
    let y = monitor_pos.y + monitor_size.height - FLOATING_HEIGHT - taskbar;
    let _ = window.set_position(LogicalPosition::new(
        x.max(monitor_pos.x),
        y.max(monitor_pos.y),
    ));
}
