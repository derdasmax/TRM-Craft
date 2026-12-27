//! Verbindung zum Betriebssystem: Hinweise, Dateidialoge, Zwischenablage, Programme öffnen.

use crate::HANDLE;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use tauri::Manager;
use trm_app::host::{Filter, Host};
use trm_app::App;

pub struct Desktop;

/// Unter Linux gehört der Inhalt der Zwischenablage dem Programm, das ihn gesetzt hat. Deshalb bleibt die Verbindung offen.
static CLIPBOARD: OnceLock<Mutex<arboard::Clipboard>> = OnceLock::new();

/// Dateidialog über dem Hauptfenster. Unter Linux ist es der des Systems (Portal), in KDE also der von Dolphin.
fn dialog(filters: &[Filter]) -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new();
    for f in filters {
        d = d.add_filter(&f.name, &f.extensions);
    }
    match HANDLE.get().and_then(|h| h.get_webview_window("main")) {
        Some(w) => d.set_parent(&w),
        None => d,
    }
}

impl Host for Desktop {
    fn notify(&self, title: &str, body: &str) {
        let (title, body) = (title.to_string(), body.to_string());
        // Der Hinweisdienst des Systems kann hängen; das darf keinen Server aufhalten.
        std::thread::spawn(move || {
            let mut n = notify_rust::Notification::new();
            n.summary(&title).body(&body).appname("TRM-Craft");
            #[cfg(target_os = "linux")]
            n.icon("trm-craft").hint(notify_rust::Hint::DesktopEntry("trm-craft".into()));
            #[cfg(windows)]
            if !cfg!(debug_assertions) {
                n.app_id("store.trmcoding.trmcraft");
            }
            if let Err(e) = n.show() {
                eprintln!("TRM-Craft: Hinweis nicht angezeigt: {e}");
            }
        });
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        open::that_detached(url).map_err(|e| format!("Der Browser ließ sich nicht öffnen: {e}"))
    }

    fn open_folder(&self, dir: &Path) -> Result<(), String> {
        open::that_detached(dir).map_err(|e| format!("Der Ordner ließ sich nicht öffnen: {e}"))
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        let fail = |e: arboard::Error| format!("Die Zwischenablage ist nicht verfügbar: {e}");
        let c = match CLIPBOARD.get() {
            Some(c) => c,
            None => {
                let new = arboard::Clipboard::new().map_err(fail)?;
                CLIPBOARD.get_or_init(|| Mutex::new(new))
            }
        };
        c.lock().unwrap_or_else(PoisonError::into_inner).set_text(text).map_err(fail)
    }

    fn pick_file(&self, filters: &[Filter]) -> Option<PathBuf> {
        dialog(filters).pick_file()
    }

    fn save_file(&self, name: &str, filters: &[Filter]) -> Option<PathBuf> {
        dialog(filters).set_file_name(name).save_file()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        dialog(&[]).pick_folder()
    }

    /// Stoppt die Server sauber und startet die App neu. Laufende Server kommen danach von selbst wieder.
    fn relaunch(&self) {
        std::thread::spawn(|| {
            if let Some(h) = HANDLE.get() {
                h.state::<Arc<App>>().shutdown(true);
                h.restart();
            }
        });
    }

    fn desktop(&self, command: &str, args: &Value) -> Option<Result<Value, String>> {
        let h = HANDLE.get()?;
        Some(match command {
            "popup.close" => {
                crate::popups::hide_all(h);
                Ok(Value::Null)
            }
            "tray.state" => Ok(crate::tray::state(h)),
            "tray.action" => {
                let what = args["action"].as_str().unwrap_or_default();
                // `start:` und `stop:` gehören dem Menü des Desktops, für alle anderen gibt es `servers.start` und `servers.stop`.
                if what.contains(':') {
                    return Some(Err("Unbekannte Aktion.".into()));
                }
                crate::tray::action(h, what, args["id"].as_str()).map(|()| Value::Null)
            }
            _ => return None,
        })
    }
}
