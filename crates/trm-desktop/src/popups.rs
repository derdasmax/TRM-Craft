//! Zwei kleine rahmenlose Fenster: das Tray-Menü (Windows) und die Schnellansicht. Sie bleiben nach dem ersten Öffnen
//! versteckt im Speicher. Unter Wayland legt der Desktop fest, wo sie erscheinen; überall sonst sitzen sie am Tray-Symbol.

use serde_json::json;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const MAX_HEIGHT: f64 = 680.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

/// Wo liegt die Leiste? Sie ist der Teil des Bildschirms, der nicht zur Arbeitsfläche gehört.
fn bar_edge(screen: Rect, work: Rect) -> Edge {
    let sides = [
        (screen.y + screen.h - (work.y + work.h), Edge::Bottom),
        (work.y - screen.y, Edge::Top),
        (work.x - screen.x, Edge::Left),
        (screen.x + screen.w - (work.x + work.w), Edge::Right),
    ];
    let mut best = sides[0];
    for s in sides {
        if s.0 > best.0 {
            best = s;
        }
    }
    best.1
}

/// Setzt ein Fenster direkt an das Tray-Symbol und hält es vollständig auf der Arbeitsfläche.
fn place(tray: Rect, w: f64, h: f64, screen: Rect, work: Rect, gap: f64) -> Rect {
    let (w, h) = (w.min(work.w - 2.0 * gap), h.min(work.h - 2.0 * gap));
    let (cx, cy) = (tray.x + tray.w / 2.0, tray.y + tray.h / 2.0);
    let (right, bottom) = (work.x + work.w - w - gap, work.y + work.h - h - gap);
    let (x, y) = match bar_edge(screen, work) {
        Edge::Bottom => (cx - w / 2.0, bottom),
        Edge::Top => (cx - w / 2.0, work.y + gap),
        Edge::Left => (work.x + gap, cy - h / 2.0),
        Edge::Right => (right, cy - h / 2.0),
    };
    let (x, y) = (x.min(right).max(work.x + gap), y.min(bottom).max(work.y + gap));
    Rect {
        x: x.round(),
        y: y.round(),
        w: w.round(),
        h: h.round(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Menu,
    Flyout,
}

impl View {
    pub fn of(label: &str) -> Option<View> {
        match label {
            "menu" => Some(View::Menu),
            "flyout" => Some(View::Flyout),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        ["menu", "flyout"][self as usize]
    }
    fn width(self) -> f64 {
        [300.0, 380.0][self as usize]
    }
}

struct One {
    height: f64,
    /// Soll erscheinen, sobald die Oberfläche ihre Höhe gemeldet hat.
    pending: bool,
    ready: bool,
    shown: Option<Instant>,
    hidden: Option<Instant>,
}

struct St {
    views: [One; 2],
    tray: Option<Rect>,
}

const fn one(height: f64) -> One {
    One {
        height,
        pending: false,
        ready: false,
        shown: None,
        hidden: None,
    }
}

static ST: Mutex<St> = Mutex::new(St {
    views: [one(360.0), one(520.0)],
    tray: None,
});

fn st<T>(f: impl FnOnce(&mut St) -> T) -> T {
    f(&mut ST.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Windows 11 ab Build 22621 zeichnet Acrylic hinter dem Fenster, sonst übernimmt die Oberfläche den Hintergrund.
#[cfg(windows)]
fn material() -> bool {
    let k = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
    let build = k
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"));
    build.is_ok_and(|b| b.parse::<u32>().is_ok_and(|n| n >= 22621))
}
#[cfg(not(windows))]
fn material() -> bool {
    false
}

fn create(app: &AppHandle, v: View) -> tauri::Result<WebviewWindow> {
    let mat = material();
    let url = format!("index.html?view={}&mat={}", v.label(), u8::from(mat));
    let mut b = WebviewWindowBuilder::new(app, v.label(), WebviewUrl::App(url.into()))
        .title("TRM-Craft")
        .inner_size(v.width(), st(|s| s.views[v as usize].height))
        .visible(false)
        .decorations(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .transparent(true)
        .shadow(mat);
    if mat {
        b = b.effects(tauri::utils::config::WindowEffectsConfig {
            effects: vec![tauri::window::Effect::Acrylic],
            state: None,
            interactive: false,
            radius: None,
            color: None,
        });
    }
    b.build()
}

fn position(w: &WebviewWindow, v: View) {
    let (height, tray) = st(|s| (s.views[v as usize].height, s.tray));
    let at = tray
        .map(|t| (t.x + t.w / 2.0, t.y + t.h / 2.0))
        .or_else(|| w.cursor_position().ok().map(|p| (p.x, p.y)))
        .unwrap_or_default();
    let m = w.monitor_from_point(at.0, at.1).ok().flatten();
    let Some(m) = m.or_else(|| w.primary_monitor().ok().flatten()) else {
        return;
    };
    let r = |p: &PhysicalPosition<i32>, s: &PhysicalSize<u32>| Rect {
        x: p.x.into(),
        y: p.y.into(),
        w: s.width.into(),
        h: s.height.into(),
    };
    let (screen, a, k) = (r(m.position(), m.size()), m.work_area(), m.scale_factor());
    let work = r(&a.position, &a.size);
    let tray = tray.unwrap_or(Rect {
        x: work.x + work.w - 24.0 * k,
        y: work.y + work.h,
        w: 24.0 * k,
        h: 24.0 * k,
    });
    let p = place(tray, v.width() * k, height * k, screen, work, 8.0 * k);
    let _ = w.set_size(PhysicalSize::new(p.w as u32, p.h as u32));
    let _ = w.set_position(PhysicalPosition::new(p.x as i32, p.y as i32));
}

fn appear(w: &WebviewWindow, v: View) {
    position(w, v);
    st(|s| {
        let o = &mut s.views[v as usize];
        o.pending = false;
        o.shown = Some(Instant::now());
    });
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.emit("trm:event", json!({ "name": "popup.shown", "payload": { "view": v.label() } }));
}

/// Öffnet ein Fenster (immer nur eins). Nicht vom Hauptthread aufrufen: Unter Windows blockiert dort das Anlegen.
pub fn show(app: &AppHandle, v: View, tray: Option<Rect>) {
    hide(app, if v == View::Menu { View::Flyout } else { View::Menu });
    let ready = st(|s| {
        s.tray = tray.or(s.tray);
        s.views[v as usize].pending = true;
        s.views[v as usize].ready
    });
    match app.get_webview_window(v.label()) {
        Some(w) if ready => appear(&w, v),
        Some(_) => {}
        None => {
            if let Err(e) = create(app, v) {
                eprintln!("TRM-Craft: {} lässt sich nicht öffnen: {e}", v.label());
            }
        }
    }
}

pub fn hide(app: &AppHandle, v: View) {
    st(|s| s.views[v as usize].pending = false);
    if let Some(w) = app.get_webview_window(v.label()).filter(|w| w.is_visible().unwrap_or(false)) {
        st(|s| s.views[v as usize].hidden = Some(Instant::now()));
        let _ = w.hide();
    }
}

pub fn hide_all(app: &AppHandle) {
    hide(app, View::Menu);
    hide(app, View::Flyout);
}

pub fn visible(app: &AppHandle) -> Option<View> {
    let on = |v: &View| app.get_webview_window(v.label()).is_some_and(|w| w.is_visible().unwrap_or(false));
    [View::Menu, View::Flyout].into_iter().find(on)
}

/// Klick auf das Symbol: öffnet oder schließt. Ging das Fenster gerade erst durch den Klick selbst zu, bleibt es zu.
pub fn toggle(app: &AppHandle, v: View, tray: Option<Rect>) {
    let just = st(|s| s.views[v as usize].hidden.is_some_and(|h| h.elapsed() < Duration::from_millis(250)));
    if visible(app) == Some(v) {
        hide(app, v);
    } else if !just {
        show(app, v, tray);
    }
}

/// Klick daneben schließt das Fenster. Direkt nach dem Öffnen wandert der Fokus noch, das zählt nicht.
pub fn blurred(app: &AppHandle, v: View) {
    if st(|s| s.views[v as usize].shown.is_some_and(|t| t.elapsed() > Duration::from_millis(200))) {
        hide(app, v);
    }
}

/// Die Oberfläche meldet die Höhe ihres Inhalts.
pub fn resize(w: &WebviewWindow, v: View, height: f64) {
    let h = if height.is_finite() {
        height.round().clamp(120.0, MAX_HEIGHT)
    } else {
        return;
    };
    let (pending, changed) = st(|s| {
        let o = &mut s.views[v as usize];
        o.ready = true;
        let changed = std::mem::replace(&mut o.height, h) != h;
        (o.pending, changed)
    });
    if pending {
        appear(w, v);
    } else if changed {
        position(w, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn sits_at_the_tray_icon_on_every_edge() {
        let s = r(0.0, 0.0, 1920.0, 1080.0);
        let p = |tray, work| place(tray, 380.0, 520.0, s, work, 8.0);
        let bottom = r(0.0, 0.0, 1920.0, 1032.0);
        assert_eq!(p(r(1700.0, 1040.0, 24.0, 24.0), bottom), r(1522.0, 504.0, 380.0, 520.0));
        assert_eq!(p(r(1900.0, 1040.0, 20.0, 24.0), bottom).x, 1532.0, "bleibt auf dem Bildschirm");
        assert_eq!(p(r(900.0, 4.0, 24.0, 24.0), r(0.0, 40.0, 1920.0, 1040.0)).y, 48.0);
        assert_eq!(p(r(4.0, 500.0, 24.0, 24.0), r(60.0, 0.0, 1860.0, 1080.0)).x, 68.0);
        assert_eq!(
            p(r(1890.0, 1060.0, 24.0, 24.0), r(0.0, 0.0, 1860.0, 1080.0)),
            r(1472.0, 552.0, 380.0, 520.0)
        );
    }

    #[test]
    fn second_screen_and_small_screens() {
        let s = r(-1280.0, 0.0, 1280.0, 720.0);
        let work = r(-1280.0, 0.0, 1280.0, 680.0);
        assert_eq!(place(r(-60.0, 690.0, 24.0, 24.0), 380.0, 520.0, s, work, 8.0).x, -388.0);
        let tiny = r(0.0, 0.0, 400.0, 300.0);
        let p = place(r(390.0, 290.0, 10.0, 10.0), 380.0, 680.0, tiny, tiny, 8.0);
        assert_eq!((p.y, p.h), (8.0, 284.0));
    }
}
