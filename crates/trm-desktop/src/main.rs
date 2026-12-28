//! Tauri-Hülle: ein Fenster, ein Befehl (`trm_invoke`), alles Weitere erledigt `trm-app`.
//! Fensterbefehle (`window.*`) brauchen das Fenster und werden deshalb hier beantwortet.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod headless;
mod popups;
mod shortcut;
mod tray;
mod updates;

use popups::View;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use trm_app::host::{Filter, Host};
use trm_app::http::UreqHttp;
use trm_app::servers::Options;
use trm_app::vault::SystemVault;
use trm_app::{system, App, Services};
use trm_platform::{AppDirs, DirsInput, Os, WINDOWS};
use trm_remote::protocol::{ApiError, ErrorCode};

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

/// Zeitmarken für `scripts/messen.mjs`; ohne `TRM_BENCH_FILE` passiert nichts.
fn mark(name: &str) {
    let Some(file) = std::env::var_os("TRM_BENCH_FILE") else { return };
    let ms = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = std::io::Write::write_all(&mut f, format!("{name} {ms}\n").as_bytes());
    }
}

/// Befehle, die das aufrufende Fenster brauchen.
fn window_command(w: &WebviewWindow, command: &str, args: Option<&Value>) -> Option<Result<Value, ApiError>> {
    let done = |r: tauri::Result<()>| r.map(|()| Value::Null).map_err(internal);
    Some(match command {
        "window.uiReady" => {
            if w.label() == "main" {
                UI_READY.store(true, Ordering::SeqCst);
                if !START_HIDDEN.load(Ordering::SeqCst) {
                    let _ = w.show();
                }
                mark("fenster");
            }
            Ok(Value::Null)
        }
        "window.usable" => {
            mark("bedienbar");
            Ok(Value::Null)
        }
        "window.minimize" => done(w.minimize()),
        "window.toggleMaximize" => {
            let max = w.is_maximized().map_err(internal);
            max.and_then(|m| if m { w.unmaximize() } else { w.maximize() }.map_err(internal))
                .and_then(|()| w.is_maximized().map(Value::Bool).map_err(internal))
        }
        "window.isMaximized" => w.is_maximized().map(Value::Bool).map_err(internal),
        "window.close" => done(w.close()),
        // Nur hier: Der Browserteil kennt keine Pfade, deshalb wählt die Hülle die Datei aus.
        "window.pickFile" => {
            let ext = args.and_then(|a| a.as_array()).into_iter().flatten().filter_map(|x| x.as_str());
            let f = Filter {
                name: ext.clone().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(", "),
                extensions: ext.map(str::to_string).collect(),
            };
            Ok(desktop::Desktop.pick_file(&[f]).map_or(Value::Null, |p| p.to_string_lossy().into()))
        }
        "popup.resize" => {
            if let (Some(v), Some(h)) = (View::of(w.label()), args.and_then(|a| a["height"].as_f64())) {
                popups::resize(w, v, h);
            }
            Ok(Value::Null)
        }
        _ => return None,
    })
}

#[tauri::command]
async fn trm_invoke(window: WebviewWindow, app: State<'_, Arc<App>>, command: String, args: Option<Value>) -> Result<Value, ApiError> {
    let app = Arc::clone(&app);
    // Dateizugriffe und Dialoge gehören nicht auf den Oberflächen-Thread.
    tauri::async_runtime::spawn_blocking(move || {
        let own = window_command(&window, &command, args.as_ref());
        own.unwrap_or_else(|| app.handle(&command, args.unwrap_or(Value::Null)))
    })
    .await
    .map_err(|e| internal(format!("Befehl abgebrochen: {e}")))?
}

/// Hat sich die Oberfläche gemeldet? Erst dann gilt ein Start als gelungen.
static UI_READY: AtomicBool = AtomicBool::new(false);
/// Mit `--hidden` gestartet (Autostart): Das Fenster bleibt zu, bis es jemand öffnet.
static START_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn show_main(app: &AppHandle) {
    START_HIDDEN.store(false, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Ereignisse der App gehen als `trm:event` an die Oberfläche. Das Fenster wird erst nach dem Start bekannt, daher der Zwischenspeicher.
static HANDLE: OnceLock<AppHandle> = OnceLock::new();

pub(crate) fn options() -> Options {
    Options {
        emit: Arc::new(|name, payload| {
            if let Some(h) = HANDLE.get() {
                if name == "settings.changed" {
                    shortcut::apply(h);
                }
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
    if WINDOWS {
        message(rfd::MessageLevel::Error, "TRM-Craft", text).show();
    } else {
        kde_or_gnome("TRM-Craft", "--error", text);
    }
    std::process::exit(1);
}

fn message(level: rfd::MessageLevel, title: &str, text: &str) -> rfd::MessageDialog {
    rfd::MessageDialog::new().set_level(level).set_title(title).set_description(text)
}

/// Dialog über die Bordmittel von KDE bzw. GNOME. `None`: Beide fehlen.
fn kde_or_gnome(title: &str, kind: &str, text: &str) -> Option<bool> {
    let gnome = if kind == "--yesno" { "--question" } else { kind };
    let tools: [(&str, &[&str]); 2] = [
        ("kdialog", &["--title", title, kind, text]),
        ("zenity", &[gnome, "--title", title, "--no-markup", "--text", text]),
    ];
    let run = |(tool, args): &(&str, &[&str])| std::process::Command::new(tool).args(*args).status().ok();
    tools.iter().find_map(run).map(|s| s.success())
}

static CLOSING: AtomicBool = AtomicBool::new(false);

/// Stoppt alle Server sauber (die Welten werden gespeichert) und beendet dann die App. Das Fenster bleibt so lange offen.
pub fn quit(app: &AppHandle) {
    if CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let core = app.state::<Arc<App>>();
        if UI_READY.load(Ordering::SeqCst) {
            core.mark_healthy();
        }
        // Mit Hintergrunddienst übernimmt der die laufenden Server, sobald das Fenster weg ist.
        let service = headless::installed();
        core.shutdown(service);
        core.install_on_quit();
        if service {
            headless::control("start");
        }
        app.exit(0);
    });
}

/// Fragt nach, wenn beim Beenden noch Server laufen.
pub fn confirm_quit(running: usize) -> bool {
    if running == 0 {
        return true;
    }
    let head = if running == 1 {
        "Ein Server läuft noch.".to_string()
    } else {
        format!("{running} Server laufen noch.")
    };
    let then = if headless::installed() {
        "Der Hintergrunddienst übernimmt sie. Dafür starten sie kurz neu, Spieler müssen sich neu verbinden."
    } else {
        "Beim Beenden werden sie sauber gestoppt und die Welten gespeichert."
    };
    ask("TRM-Craft beenden", &format!("{head}\n\n{then} Jetzt beenden?"))
}

/// Ja/Nein-Frage ohne eigenes Fenster. Ohne Dialogprogramm gilt „Ja“.
fn ask(title: &str, text: &str) -> bool {
    if WINDOWS {
        let m = message(rfd::MessageLevel::Info, title, text).set_buttons(rfd::MessageButtons::YesNo);
        return m.show() == rfd::MessageDialogResult::Yes;
    }
    // Verloren geht bei keiner der Fragen etwas, die Server werden immer sauber gestoppt.
    kde_or_gnome(title, "--yesno", text).unwrap_or(true)
}

/// Einstellungen für den Webteil, die vor dem ersten Fenster feststehen müssen.
fn graphics(data: &std::path::Path) {
    let text = std::fs::read_to_string(data.join("settings.json")).unwrap_or_default();
    let set: Value = serde_json::from_str(&text).unwrap_or_default();
    let off = set["hardwareAcceleration"] == false;
    let set = |k: &str, v: &str| {
        if std::env::var_os(k).is_none() {
            std::env::set_var(k, v);
        }
    };
    if WINDOWS && off {
        set("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-gpu");
    } else if !WINDOWS {
        if off {
            set("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
        }
        // Mit dem Treiber von NVIDIA bleibt das Fenster sonst oft leer. Ohne Grafikkarte würde
        // WebKit OpenGL auf dem Prozessor nachrechnen; das kostet gemessen rund 200 MB RAM.
        let nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
        let gpu = std::fs::read_dir("/dev/dri").is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("renderD")));
        if off || nvidia || !gpu {
            set("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

fn setup(a: &tauri::App, dirs: AppDirs) -> Result<(), Box<dyn std::error::Error>> {
    let h = a.handle();
    let _ = HANDLE.set(h.clone());
    let with = Services {
        host: Arc::new(desktop::Desktop),
        vault: Arc::new(SystemVault::new(dirs.config.join("vault.json"))),
        sys: Arc::new(trm_app::sys::RealSys),
        updates: Arc::new(updates::TauriUpdates::default()),
    };
    // Nur eine veröffentlichte Version mit Schlüssel sucht nach Updates.
    if headless::running() {
        let text = "Deine Server laufen gerade im Hintergrunddienst. Damit das Fenster sie steuern kann, übernimmt es sie. Dafür starten sie kurz neu, Spieler müssen sich neu verbinden.\n\nJetzt übernehmen?";
        if !ask("TRM-Craft öffnen", text) {
            std::process::exit(0);
        }
        headless::control("stop");
    }
    let packaged = !cfg!(debug_assertions) && updates::PUBKEY.is_some_and(|k| !k.is_empty());
    let app = match App::new(dirs, env!("CARGO_PKG_VERSION"), packaged, options(), with) {
        Ok(a) => a,
        Err(e) => fail(&e.error),
    };
    a.manage(app.clone());
    app.adopt_secrets(&trm_platform::dpapi);
    if app.startup_guard() {
        app.shutdown(false);
        h.restart();
    }
    let conf = a.config().app.windows.first().ok_or("Fensterbeschreibung fehlt")?;
    WebviewWindowBuilder::from_config(h, conf)?.build()?;
    if let Err(e) = tray::start(h) {
        app.warn(&format!("Kein Tray-Symbol: {e}"));
    }
    shortcut::apply(h);
    if args_flyout(&std::env::args().collect::<Vec<_>>()) {
        START_HIDDEN.store(true, Ordering::SeqCst);
        let h = h.clone();
        std::thread::spawn(move || popups::show(&h, View::Flyout, None));
    }
    if let Err(e) = app.start_background(tauri::async_runtime::handle().inner()) {
        eprintln!("TRM-Craft: Autostart nicht möglich: {}", e.error);
    }
    let h = h.clone();
    std::thread::spawn(move || {
        // Sicherheitsnetz: Meldet sich die Oberfläche nicht, erscheint das Fenster trotzdem.
        std::thread::sleep(Duration::from_secs(8));
        if !UI_READY.load(Ordering::SeqCst) && !START_HIDDEN.load(Ordering::SeqCst) {
            show_main(&h);
        }
        std::thread::sleep(Duration::from_secs(12));
        if UI_READY.load(Ordering::SeqCst) {
            app.mark_healthy();
        }
    });
    Ok(())
}

fn args_flyout(args: &[String]) -> bool {
    args.iter().any(|a| a == "--flyout")
}

fn main() {
    let dirs = match trm_app::setup::prepare(Os::current(), &DirsInput::from_env(), env!("CARGO_PKG_VERSION")) {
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
    if std::env::args().any(|a| a == "--headless") {
        return headless::run(dirs);
    }
    graphics(&dirs.data);
    START_HIDDEN.store(std::env::args().any(|a| a == "--hidden"), Ordering::SeqCst);
    let mut b = tauri::Builder::default();
    // Ein zweiter Start holt das offene Fenster nach vorn. Mit eigenem Datenordner (Tests) zählt allein dessen Sperre.
    if std::env::var_os("TRM_DATA_DIR").is_none() {
        b = b.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let app = app.clone();
            std::thread::spawn(move || {
                if args_flyout(&args) {
                    popups::toggle(&app, View::Flyout, None);
                } else {
                    show_main(&app);
                }
            });
        }));
    }
    let result = b
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |a| setup(a, dirs))
        .invoke_handler(tauri::generate_handler![trm_invoke])
        .on_window_event(|window, event| {
            let h = window.app_handle();
            let popup = View::of(window.label());
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    if let Some(v) = popup {
                        return popups::hide(h, v);
                    }
                    if h.state::<Arc<App>>().setting("runInBackground") == true && !CLOSING.load(Ordering::SeqCst) {
                        // Server laufen weiter, das Fenster kommt über das Tray-Symbol oder einen neuen Start zurück.
                        let _ = window.hide();
                    } else {
                        quit(h);
                    }
                }
                WindowEvent::Focused(false) => {
                    if let Some(v) = popup {
                        popups::blurred(h, v);
                    }
                }
                WindowEvent::Resized(_) if popup.is_none() => {
                    if let Ok(m) = window.is_maximized() {
                        let _ = window.emit("trm:event", json!({ "name": "window.maximized", "payload": m }));
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!());
    match result {
        Ok(a) => a.run(|h, event| {
            if let RunEvent::Exit = event {
                if let Some(app) = h.try_state::<Arc<App>>() {
                    app.shutdown(false);
                }
            }
        }),
        Err(e) => fail(&format!("Das Fenster konnte nicht geöffnet werden: {e}")),
    }
}
