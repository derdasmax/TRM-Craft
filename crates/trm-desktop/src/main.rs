//! Tauri-Hülle: ein Fenster, ein Befehl (`trm_invoke`), alles Weitere erledigt `trm-app`.
//! Fensterbefehle (`window.*`) brauchen das Fenster und werden deshalb hier beantwortet.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{Emitter, Manager, State, WebviewWindow, WindowEvent};
use trm_app::App;
use trm_platform::{AppDirs, DirsInput, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

fn window_command(w: &WebviewWindow, command: &str) -> Option<Result<Value, ApiError>> {
    Some(match command {
        "window.uiReady" => Ok(Value::Null),
        "window.minimize" => w.minimize().map(|()| Value::Null).map_err(internal),
        "window.toggleMaximize" => {
            let max = w.is_maximized().map_err(internal);
            max.and_then(|m| if m { w.unmaximize() } else { w.maximize() }.map_err(internal))
                .and_then(|()| w.is_maximized().map(Value::Bool).map_err(internal))
        }
        "window.isMaximized" => w.is_maximized().map(Value::Bool).map_err(internal),
        "window.close" => w.close().map(|()| Value::Null).map_err(internal),
        _ => return None,
    })
}

#[tauri::command]
async fn trm_invoke(window: WebviewWindow, app: State<'_, Arc<App>>, command: String, args: Option<Value>) -> Result<Value, ApiError> {
    if let Some(r) = window_command(&window, &command) {
        return r;
    }
    let app = Arc::clone(&app);
    // Dateizugriffe gehören nicht auf den Oberflächen-Thread.
    tauri::async_runtime::spawn_blocking(move || app.handle(&command, args.unwrap_or(Value::Null)))
        .await
        .map_err(|e| internal(format!("Befehl abgebrochen: {e}")))?
}

fn main() {
    let dirs = match AppDirs::compute(Os::current(), &DirsInput::from_env()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("TRM-Craft kann seine Ordner nicht bestimmen: {e}");
            std::process::exit(1);
        }
    };
    let app = match App::new(dirs, env!("CARGO_PKG_VERSION"), !cfg!(debug_assertions)) {
        Ok(a) => Arc::new(a),
        Err(e) => {
            eprintln!("TRM-Craft konnte nicht starten: {}", e.error);
            std::process::exit(1);
        }
    };
    let result = tauri::Builder::default()
        .manage(app)
        .invoke_handler(tauri::generate_handler![trm_invoke])
        .on_window_event(|window, event| {
            if let WindowEvent::Resized(_) = event {
                if let Some(w) = window.app_handle().get_webview_window(window.label()) {
                    if let Ok(m) = w.is_maximized() {
                        let _ = w.emit("trm:event", json!({ "name": "window.maximized", "payload": m }));
                    }
                }
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("TRM-Craft: Fenster konnte nicht geöffnet werden: {e}");
        std::process::exit(1);
    }
}
