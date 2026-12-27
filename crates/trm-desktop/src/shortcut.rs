//! Globales Tastenkürzel für die Schnellansicht. Wayland lässt Programme keine Kürzel belegen; dort legt man es in den
//! Systemeinstellungen auf „TRM-Craft: Schnellansicht“ (`trm-craft --flyout`).

use crate::popups::{self, View};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use trm_app::App;

static NOW: Mutex<String> = Mutex::new(String::new());

pub fn wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Belegt das eingestellte Kürzel. Ungültige oder schon belegte werden protokolliert.
pub fn apply(app: &AppHandle) {
    let Some(core) = app.try_state::<Arc<App>>() else { return };
    if wayland() {
        return;
    }
    let want = core.setting("tray")["shortcut"].as_str().unwrap_or_default().to_string();
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    if *now == want {
        return;
    }
    if !now.is_empty() {
        let _ = app.global_shortcut().unregister(now.as_str());
    }
    now.clear();
    if want.is_empty() {
        return;
    }
    let done = app.global_shortcut().on_shortcut(want.as_str(), |app, _, e| {
        if e.state == ShortcutState::Pressed {
            let app = app.clone();
            std::thread::spawn(move || popups::toggle(&app, View::Flyout, None));
        }
    });
    match done {
        Ok(()) => *now = want,
        Err(e) => core.warn(&format!("Tastenkürzel {want} lässt sich nicht belegen: {e}")),
    }
}
