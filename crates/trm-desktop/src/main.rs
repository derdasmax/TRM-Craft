//! Tauri-Hülle: ein Fenster, ein Befehl (`trm_invoke`), alles Weitere erledigt `trm-app`.
//! Fensterbefehle (`window.*`) brauchen das Fenster und werden deshalb hier beantwortet.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindow, WindowEvent};
use trm_app::http::UreqHttp;
use trm_app::servers::Options;
use trm_app::vault::SystemVault;
use trm_app::{system, App, Services};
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

/// Ereignisse der App gehen als `trm:event` an die Oberfläche. Das Fenster wird erst nach dem Start bekannt, daher der Zwischenspeicher.
static HANDLE: OnceLock<AppHandle> = OnceLock::new();

fn options() -> Options {
    Options {
        emit: Arc::new(|name, payload| {
            if let Some(h) = HANDLE.get() {
                let _ = h.emit("trm:event", json!({ "name": name, "payload": payload }));
            }
        }),
        rt: tauri::async_runtime::handle().inner().clone(),
        http: Arc::new(UreqHttp),
        java_override: None,
        restart_delay: None,
        idle_override: None,
        second: Duration::from_secs(1),
    }
}

/// Fehler vor dem ersten Fenster: Wer die App über das Startmenü öffnet, sieht keine Konsole, also muss ein Hinweisfenster her.
fn fail(text: &str) -> ! {
    eprintln!("TRM-Craft: {text}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("TRM-Craft")
        .set_description(text)
        .show();
    // Unter Linux über die Bordmittel von KDE bzw. GNOME; fehlt beides, bleibt die Meldung in der Konsole.
    #[cfg(not(windows))]
    for (tool, args) in [
        ("kdialog", ["--title", "TRM-Craft", "--error", text]),
        ("zenity", ["--error", "--title=TRM-Craft", "--no-markup", "--text"]),
    ] {
        let mut c = std::process::Command::new(tool);
        c.args(args);
        if tool == "zenity" {
            c.arg(text);
        }
        if c.status().is_ok() {
            break;
        }
    }
    std::process::exit(1);
}

/// Läuft beim Schließen noch ein Server, bleibt das Fenster offen, bis alle Welten gespeichert sind. Dann endet die App.
static CLOSING: AtomicBool = AtomicBool::new(false);

fn close_when_stopped(app: &AppHandle) {
    if CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        app.state::<Arc<App>>().shutdown(false);
        app.exit(0);
    });
}

fn main() {
    let dirs = match AppDirs::compute(Os::current(), &DirsInput::from_env()) {
        Ok(d) => d,
        Err(e) => fail(&format!("Die Ordner für die Daten lassen sich nicht bestimmen: {e}")),
    };
    let data = dirs.data.clone();
    // Stürzt die App selbst ab, liegt beim nächsten Start ein Bericht bereit (ohne persönliche Angaben).
    std::panic::set_hook(Box::new(move |i| {
        let trace = std::backtrace::Backtrace::force_capture();
        system::record_crash(&data, env!("CARGO_PKG_VERSION"), "Rust", &format!("{i}\n{trace}"));
        eprintln!("TRM-Craft: {i}");
    }));
    let with = Services {
        host: Arc::new(desktop::Desktop),
        vault: Arc::new(SystemVault::new(dirs.config.join("secrets.json"))),
        sys: std::sync::Arc::new(trm_app::sys::RealSys),
    };
    let app = match App::new(dirs, env!("CARGO_PKG_VERSION"), !cfg!(debug_assertions), options(), with) {
        Ok(a) => a,
        Err(e) => fail(&e.error),
    };
    let result = tauri::Builder::default()
        .manage(app)
        .setup(|a| {
            let _ = HANDLE.set(a.handle().clone());
            let app = a.state::<Arc<App>>().inner().clone();
            if let Err(e) = app.start_background(tauri::async_runtime::handle().inner()) {
                eprintln!("TRM-Craft: Autostart nicht möglich: {}", e.error);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![trm_invoke])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let h = window.app_handle();
                if CLOSING.load(Ordering::SeqCst) || h.state::<Arc<App>>().servers.active_count() > 0 {
                    api.prevent_close();
                    close_when_stopped(h);
                }
            }
            if let WindowEvent::Resized(_) = event {
                if let Some(w) = window.app_handle().get_webview_window(window.label()) {
                    if let Ok(m) = w.is_maximized() {
                        let _ = w.emit("trm:event", json!({ "name": "window.maximized", "payload": m }));
                    }
                }
            }
        })
        .build(tauri::generate_context!());
    match result {
        Ok(a) => a.run(|h, event| {
            if let RunEvent::Exit = event {
                h.state::<Arc<App>>().shutdown(false);
            }
        }),
        Err(e) => fail(&format!("Das Fenster konnte nicht geöffnet werden: {e}")),
    }
}
