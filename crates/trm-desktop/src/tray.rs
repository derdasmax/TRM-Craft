//! Tray-Symbol: Farbe nach Zustand, Klick öffnet die Schnellansicht. Unter Windows gibt es ein eigenes Menü,
//! unter Linux das Menü des Desktops (nur das sitzt unter Wayland zuverlässig am Symbol).

use crate::popups::{self, Rect, View};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use trm_app::App;
use trm_platform::WINDOWS;

const ID: &str = "trm-craft";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub servers: usize,
    pub running: usize,
    pub players: usize,
    pub problems: u64,
    /// Ein Update wird geladen (Prozent) oder gerade eingesetzt (101).
    pub update: Option<u8>,
}

impl Status {
    fn read(app: &App) -> Status {
        let list = app.servers.list();
        let on = |s: &&Value| matches!(s["status"].as_str(), Some("running" | "starting"));
        let counts = app.handle("problems.counts", Value::Null).unwrap_or_default();
        Status {
            servers: list.len(),
            running: list.iter().filter(on).count(),
            players: list.iter().map(|s| s["players"].as_array().map_or(0, Vec::len)).sum(),
            update: update_progress(&app.handle("updater.getState", Value::Null).unwrap_or_default()),
            problems: counts.as_object().map_or(0, |o| o.values().filter_map(Value::as_u64).sum()),
        }
    }

    /// Gelb bei Problemen, grün, sobald ein Server läuft.
    pub fn state(&self) -> &'static str {
        match (self.problems, self.running) {
            (0, 0) => "none",
            (0, _) => "ok",
            _ => "warn",
        }
    }

    pub fn tooltip(&self) -> String {
        match self.update {
            Some(p @ 0..=100) => return format!("TRM-Craft – Update wird geladen, {p} %"),
            Some(_) => return "TRM-Craft – Update wird installiert".into(),
            None => {}
        }
        if self.servers == 0 {
            return format!("TRM-Craft {}", trm_app::updater::label(env!("CARGO_PKG_VERSION")));
        }
        let (n, p) = (self.running, self.players);
        let mut t = if n == 0 {
            "TRM-Craft – alle Server aus".to_string()
        } else {
            let pl = if p == 1 { "1 Spieler".into() } else { format!("{p} Spieler") };
            format!("TRM-Craft – {n} Server online, {pl}")
        };
        if self.problems > 0 {
            let e = if self.problems == 1 { "" } else { "e" };
            t += &format!(" · {} Problem{e}", self.problems);
        }
        t
    }
}

fn update_progress(u: &Value) -> Option<u8> {
    match u["phase"].as_str()? {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        "downloading" => Some(u["percent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as u8),
        "countdown" | "installing" => Some(101),
        _ => None,
    }
}

macro_rules! icons {
    ($s:literal) => {
        [
            include_bytes!(concat!("../icons/tray/", $s, "-16.png")).as_slice(),
            include_bytes!(concat!("../icons/tray/", $s, "-32.png")).as_slice(),
            include_bytes!(concat!("../icons/tray/", $s, "-48.png")).as_slice(),
        ]
    };
}

/// Das Zeichen mit Punkt nach Zustand (aus `scripts/icons.mjs`). `size`: 0 = 16, 1 = 32, 2 = 48 Pixel.
/// Die Kachel ist auf hellen und dunklen Leisten gleich gut zu sehen.
fn icon(state: &str, size: usize) -> tauri::Result<Image<'static>> {
    let set = match state {
        "ok" => icons!("ok"),
        "warn" => icons!("warn"),
        _ => icons!("none"),
    };
    Image::from_bytes(set[size.min(2)])
}

fn size(app: &AppHandle) -> usize {
    if !WINDOWS {
        return 2;
    }
    match app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor()) {
        k if k <= 1.0 => 0,
        k if k <= 2.0 => 1,
        _ => 2,
    }
}

static NOW: Mutex<Option<Status>> = Mutex::new(None);

pub fn state(app: &AppHandle) -> Value {
    let s = Status::read(app.state::<Arc<App>>().inner());
    json!({ "tooltip": s.tooltip(), "state": s.state(), "popup": popups::visible(app).map(View::label) })
}

fn update(app: &AppHandle) {
    let core = app.state::<Arc<App>>().inner().clone();
    let now = Status::read(&core);
    {
        let mut last = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() == Some(&now) {
            return;
        }
        *last = Some(now.clone());
    }
    let Some(t) = app.tray_by_id(ID) else { return };
    let _ = t.set_tooltip(Some(now.tooltip()));
    if let Ok(i) = icon(now.state(), size(app)) {
        let _ = t.set_icon(Some(i));
    }
    if !WINDOWS {
        if let Ok(m) = native_menu(app, &core) {
            let _ = t.set_menu(Some(m));
        }
    }
}

fn native_menu(app: &AppHandle, core: &App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let en = core.setting("language") == "en";
    let t = |de: &'static str, eng: &'static str| if en { eng } else { de };
    let m = Menu::new(app)?;
    let add = |id: &str, text: &str, on: bool| m.append(&MenuItem::with_id(app, id, text, on, None::<&str>)?);
    let line = || m.append(&PredefinedMenuItem::separator(app)?);
    add("open-app", t("TRM-Craft öffnen", "Open TRM-Craft"), true)?;
    add("open-flyout", t("Schnellansicht", "Quick view"), true)?;
    line()?;
    let list = core.servers.list();
    for s in list.iter().take(8) {
        let (id, name) = (s["id"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default());
        let running = matches!(s["status"].as_str(), Some("running" | "starting"));
        let verb = if running { t("stoppen", "stop") } else { t("starten", "start") };
        // `_` und `&` markieren in Menüs die Taste zum Auswählen.
        let name = name.replace('_', "__").replace('&', "&&");
        add(
            &format!("{}:{id}", if running { "stop" } else { "start" }),
            &format!("{name}: {verb}"),
            true,
        )?;
    }
    if !list.is_empty() {
        add(
            "stop-all",
            t("Alle Server stoppen", "Stop all servers"),
            core.servers.active_count() > 0,
        )?;
        line()?;
    }
    add("check-updates", t("Nach Updates suchen", "Check for updates"), true)?;
    add("settings", t("Einstellungen", "Settings"), true)?;
    line()?;
    add("quit", t("Beenden", "Quit"), true)?;
    Ok(m)
}

fn main_window(app: &AppHandle) {
    crate::show_main(app);
}

fn navigate(app: &AppHandle, page: &str, id: Option<&str>) {
    main_window(app);
    let mut p = json!({ "page": page });
    if let Some(id) = id {
        p["id"] = id.into();
    }
    let _ = app.emit("trm:event", json!({ "name": "app.navigate", "payload": p }));
}

/// Führt einen Punkt aus dem Tray-Menü oder der Schnellansicht aus. Läuft immer in einem eigenen Thread.
pub fn action(app: &AppHandle, what: &str, id: Option<&str>) -> Result<(), String> {
    let core = app.state::<Arc<App>>().inner().clone();
    popups::hide_all(app);
    match what {
        "open-app" => main_window(app),
        "open-flyout" => popups::show(app, View::Flyout, None),
        // Ohne eigenes Menüfenster (Linux) übernimmt die Schnellansicht.
        "open-menu" => popups::show(app, if WINDOWS { View::Menu } else { View::Flyout }, None),
        "settings" => navigate(app, "settings", None),
        "open-server" => navigate(app, "server", id),
        "check-updates" => drop(core.handle("updater.check", Value::Null).map_err(|e| e.error)?),
        "stop-all" => {
            for s in core
                .servers
                .list()
                .iter()
                .filter(|s| matches!(s["status"].as_str(), Some("running" | "starting")))
            {
                core.handle("servers.stop", s["id"].clone()).map_err(|e| e.error)?;
            }
        }
        "quit" => {
            if crate::confirm_quit(core.servers.active_count()) {
                crate::quit(app);
            }
        }
        _ => match what.split_once(':') {
            Some((verb @ ("start" | "stop"), id)) => {
                core.handle(&format!("servers.{verb}"), id.into()).map_err(|e| e.error)?;
            }
            _ => return Err("Unbekannte Aktion.".into()),
        },
    }
    Ok(())
}

fn spawn(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || f(&app));
}

/// Position und Größe des Symbols. Unter Linux kennt sie nur der Desktop, dann zählt die Klickstelle (falls er sie nennt).
fn area(rect: tauri::Rect, click: tauri::PhysicalPosition<f64>) -> Option<Rect> {
    let (p, s) = (rect.position.to_physical::<f64>(1.0), rect.size.to_physical::<f64>(1.0));
    let r = |x, y, w, h| Some(Rect { x, y, w, h });
    if s.width > 0.0 {
        r(p.x, p.y, s.width, s.height)
    } else if click.x > 0.0 || click.y > 0.0 {
        r(click.x, click.y, 1.0, 1.0)
    } else {
        None
    }
}

pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let b = TrayIconBuilder::with_id(ID)
        .icon(icon("none", size(app))?)
        .tooltip("TRM-Craft")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            spawn(app, move |app| {
                if let Err(e) = action(app, e.id().as_ref(), None) {
                    app.state::<Arc<App>>().warn(&format!("Tray: {e}"));
                }
            });
        })
        .on_tray_icon_event(|t, e| match e {
            TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                rect,
                position,
                ..
            } => {
                let at = area(rect, position);
                match button {
                    MouseButton::Left => spawn(t.app_handle(), move |a| popups::toggle(a, View::Flyout, at)),
                    MouseButton::Right if WINDOWS => spawn(t.app_handle(), move |a| popups::toggle(a, View::Menu, at)),
                    _ => {}
                }
            }
            TrayIconEvent::DoubleClick { .. } => spawn(t.app_handle(), |a| {
                popups::hide_all(a);
                main_window(a);
            }),
            _ => {}
        });
    let b = if WINDOWS {
        b
    } else {
        b.menu(&native_menu(app, app.state::<Arc<App>>().inner())?)
    };
    b.build(app)?;
    let app = app.clone();
    std::thread::spawn(move || loop {
        update(&app);
        std::thread::sleep(Duration::from_secs(2));
    });
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn state_and_tooltip() {
        let s = |servers, running, players, problems| Status {
            servers,
            running,
            players,
            problems,
            update: None,
        };
        assert_eq!(
            (s(1, 0, 0, 0).state(), s(1, 1, 0, 0).state(), s(1, 1, 0, 2).state()),
            ("none", "ok", "warn")
        );
        assert!(s(0, 0, 0, 0).tooltip().starts_with("TRM-Craft 2."));
        assert_eq!(s(2, 1, 1, 0).tooltip(), "TRM-Craft – 1 Server online, 1 Spieler");
        assert_eq!(s(2, 0, 0, 1).tooltip(), "TRM-Craft – alle Server aus · 1 Problem");
        assert_eq!(s(2, 2, 3, 2).tooltip(), "TRM-Craft – 2 Server online, 3 Spieler · 2 Probleme");
    }

    #[test]
    fn the_update_shows_in_the_tooltip() {
        let s = |u: Value| Status {
            update: update_progress(&u),
            ..Status::default()
        };
        assert_eq!(
            s(json!({"phase":"downloading","percent":42.7})).tooltip(),
            "TRM-Craft – Update wird geladen, 42 %"
        );
        assert_eq!(s(json!({"phase":"installing"})).tooltip(), "TRM-Craft – Update wird installiert");
        assert_eq!(s(json!({"phase":"ready"})).update, None);
    }

    #[test]
    fn every_icon_can_be_read() {
        for st in ["none", "ok", "warn"] {
            for (i, px) in [16, 32, 48].into_iter().enumerate() {
                assert_eq!(icon(st, i).unwrap().width(), px);
            }
        }
    }
}
