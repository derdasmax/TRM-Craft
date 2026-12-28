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
use trm_app::selfupdate;
use trm_app::servers::Options;
use trm_app::vault::SystemVault;
use trm_app::{system, App, Services};
use trm_platform::userinstall::{self, UserInstall};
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
                report_healthy();
                if !START_HIDDEN.load(Ordering::SeqCst) {
                    let _ = w.show();
                }
                look(w.app_handle());
                mark("fenster");
            }
            Ok(Value::Null)
        }
        "window.usable" => {
            mark("bedienbar");
            Ok(Value::Null)
        }
        "window.usageDetails" => {
            let on = args.and_then(Value::as_bool).unwrap_or(false);
            if let Some(app) = w.app_handle().try_state::<Arc<App>>() {
                app.servers.usage_detail.store(on, Ordering::SeqCst);
                if on {
                    app.servers.usage_now.notify_one();
                }
            }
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

/// Nach einem Update wartet der Wächter der alten Version auf dieses Zeichen. Bleibt es aus, holt er sie zurück.
fn report_healthy() {
    if let Some(f) = std::env::var_os(selfupdate::HEALTH) {
        let _ = std::fs::write(f, env!("CARGO_PKG_VERSION"));
    }
}

/// Ist das Fenster gerade offen (auch hinter anderen)? Nach einem Update bleibt es, wie es war.
pub(crate) fn window_open() -> bool {
    WATCHED.load(Ordering::SeqCst)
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

/// Ob irgendein Fenster (Hauptfenster, Tray-Menü, Schnellansicht) zu sehen ist.
static WATCHED: AtomicBool = AtomicBool::new(false);

/// Prüft die Fenster und sagt Kern und Oberfläche Bescheid, wenn sich etwas geändert hat.
pub(crate) fn look(h: &AppHandle) {
    let seen = h
        .webview_windows()
        .values()
        .any(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
    if WATCHED.swap(seen, Ordering::SeqCst) == seen {
        return;
    }
    if let Some(app) = h.try_state::<Arc<App>>() {
        app.servers.watched.store(seen, Ordering::SeqCst);
    }
    let _ = h.emit("trm:event", json!({ "name": "window.visible", "payload": seen }));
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
                // Live-Werte nur, wenn sie jemand sieht. Beim Einblenden lädt die Oberfläche den Stand neu.
                if !WATCHED.load(Ordering::Relaxed) && matches!(name, "servers.log" | "servers.stats" | "system.usage") {
                    return;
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
fn graphics(data: &std::path::Path) -> bool {
    let text = std::fs::read_to_string(data.join("settings.json")).unwrap_or_default();
    let set: Value = serde_json::from_str(&text).unwrap_or_default();
    let off = set["hardwareAcceleration"] == false;
    let set = |k: &str, v: &str| {
        if std::env::var_os(k).is_none() {
            std::env::set_var(k, v);
        }
    };
    if WINDOWS {
        if off {
            set("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-gpu");
        }
        return !off;
    }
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
    gpu && !off
}

/// Schalter für WebView2 unter Windows (andere Systeme kennen sie nicht). Vorn stehen die drei Vorgaben von Tauri.
/// Der Rest spart RAM und CPU: Die App braucht keine Nachladeteile und keine Hintergrunddienste des Browsers.
/// WebView2 selbst aktualisiert Windows. Alle Fenster müssen dieselben Schalter haben, sonst öffnen sie sich nicht.
pub(crate) const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --disable-component-update --disable-background-networking --disable-domain-reliability --disable-sync";

/// Was das Startbild wissen muss, bevor die Oberfläche nachfragen kann.
fn boot_facts(setting: impl Fn(&str) -> Value, gpu: bool, hidden: bool) -> String {
    let ui = setting("ui");
    let motion = if setting("calmMode") == true {
        json!("reduced")
    } else {
        ui["animations"].clone()
    };
    let facts = json!({
        "version": env!("CARGO_PKG_VERSION"), "splash": ui["splash"], "sound": ui["splashSound"], "motion": motion,
        "theme": setting("theme"), "language": setting("language"), "gpu": gpu, "hidden": hidden,
    });
    format!("window.__TRM_BOOT__={facts};")
}

fn setup(a: &tauri::App, dirs: AppDirs, gpu: bool) -> Result<(), Box<dyn std::error::Error>> {
    let h = a.handle();
    let _ = HANDLE.set(h.clone());
    let with = Services {
        host: Arc::new(desktop::Desktop),
        vault: Arc::new(SystemVault::new(dirs.config.join("vault.json"))),
        sys: Arc::new(trm_app::sys::RealSys),
        updates: Arc::new(updates::TauriUpdates::new(&dirs)),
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
        h.restart();
    }
    if packaged {
        tidy(&app);
    }
    let conf = a.config().app.windows.first().ok_or("Fensterbeschreibung fehlt")?;
    let mut b = WebviewWindowBuilder::from_config(h, conf)?
        .additional_browser_args(BROWSER_ARGS)
        .initialization_script(boot_facts(|k| app.setting(k), gpu, START_HIDDEN.load(Ordering::SeqCst)));
    if app.setting("theme") == "light" {
        b = b.background_color(tauri::window::Color(243, 245, 246, 255));
    }
    b.build()?;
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

/// Ein Linux-Paket des Systems zieht beim Start in den Benutzerordner um und läuft von dort weiter. Danach braucht kein Update mehr ein Passwort.
#[cfg(target_os = "linux")]
fn move_home() {
    use std::os::unix::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return };
    if !userinstall::from_system(&exe) || std::env::var_os("APPIMAGE").is_some() || std::env::var_os("TRM_DATA_DIR").is_some() {
        return;
    }
    let Some(u) = UserInstall::new(&DirsInput::from_env()) else {
        return;
    };
    match u.move_in(&exe, env!("CARGO_PKG_VERSION")) {
        Ok(own) => {
            let e = std::process::Command::new(own).args(std::env::args_os().skip(1)).exec();
            eprintln!("TRM-Craft: Die Installation im Benutzerordner startet nicht: {e}");
        }
        Err(e) => eprintln!("TRM-Craft: Läuft weiter aus dem System-Paket: {e}"),
    }
}

/// Hält Menüeintrag, Symbole und Autostart aktuell. Läuft im Hintergrund und nur einmal je Version.
fn tidy(app: &Arc<App>) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = app.repair_autostart() {
            app.warn(&format!("Autostart: {}", e.error));
        }
        let stamp = app.dirs.cache.join("integriert");
        let Some(u) = UserInstall::new(&DirsInput::from_env()).filter(|_| !WINDOWS) else {
            return;
        };
        let exe = std::env::var_os("APPIMAGE").map_or_else(|| u.exe(), std::path::PathBuf::from);
        // Gibt es beides, gehört der Menüeintrag der festen Installation.
        if !exe.is_file() || (exe != u.exe() && u.exe().is_file()) {
            return;
        }
        let want = format!("{} {}", env!("CARGO_PKG_VERSION"), exe.display());
        if std::fs::read_to_string(&stamp).is_ok_and(|t| t == want) {
            return;
        }
        match u.integrate(&exe) {
            Ok(()) => {
                u.refresh();
                let _ = std::fs::write(stamp, want);
            }
            Err(e) => app.warn(&format!("Menüeintrag: {e}")),
        }
    });
}

fn args_flyout(args: &[String]) -> bool {
    args.iter().any(|a| a == "--flyout")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == userinstall::SELF_TEST) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.get(1).is_some_and(|a| a == selfupdate::ARG) {
        let done = selfupdate::Plan::load(std::path::Path::new(args.get(2).map_or("", String::as_str)));
        std::process::exit(i32::from(done.and_then(|p| selfupdate::run(&p)).is_err()));
    }
    updates::crash_for_test();
    #[cfg(target_os = "linux")]
    {
        move_home();
        // Unter Wayland sucht KDE Symbol und Namen über diese Kennung. Sie muss wie der Menüeintrag heißen.
        gtk::glib::set_prgname(Some(userinstall::APP_ID));
    }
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
    let gpu = graphics(&dirs.data);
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
        .setup(move |a| setup(a, dirs, gpu))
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
                        look(h);
                    } else {
                        quit(h);
                    }
                }
                WindowEvent::Focused(on) => {
                    look(h);
                    if let (false, Some(v)) = (on, popup) {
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_splash_knows_the_settings_before_the_window_opens() {
        let set = json!({ "ui": { "splash": "short", "splashSound": true, "animations": "full" }, "calmMode": false, "theme": "light", "language": "de" });
        let js = boot_facts(|k| set[k].clone(), true, false);
        let facts: Value = serde_json::from_str(js.trim_start_matches("window.__TRM_BOOT__=").trim_end_matches(';')).unwrap();
        assert_eq!(facts["splash"], "short");
        assert_eq!(
            (&facts["sound"], &facts["gpu"], &facts["hidden"]),
            (&json!(true), &json!(true), &json!(false))
        );
        assert_eq!((facts["motion"].as_str(), facts["theme"].as_str()), (Some("full"), Some("light")));
        let calm = boot_facts(|k| if k == "calmMode" { json!(true) } else { set[k].clone() }, false, true);
        assert!(calm.contains(r#""motion":"reduced""#));
    }
}
