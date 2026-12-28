//! Updates der App: suchen, laden, zum passenden Zeitpunkt installieren, ältere Version zurückholen.
//! Das Laden mit Prüfung der Signatur übernimmt die Fensterhülle (`Updates`), hier steht der Ablauf.

use crate::servers::{bad, internal, lock};
use crate::{now_ms, App};
use chrono::{Local, NaiveTime, Timelike};
use semver::Version;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use trm_remote::protocol::ApiError;

const REPO: &str = "derdasmax/TRM-Craft";
const COUNTDOWN: u32 = 60;
/// So lange nach der eingestellten Uhrzeit darf ein Update noch nachts installiert werden.
const NIGHT: u32 = 3 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub version: String,
    pub notes: String,
}

/// Name einer Version für Menschen: Ein größeres Update heißt „2.2“, nicht „2.2.0“.
pub fn label(version: &str) -> &str {
    match version.strip_suffix(".0") {
        Some(v) if v.split('.').count() == 2 && v.split('.').all(|p| p.parse::<u32>().is_ok()) => v,
        _ => version,
    }
}

/// Was die Fensterhülle für Updates kann. Alle Aufrufe dürfen dauern.
pub trait Updates: Send + Sync {
    /// Liest die Versionsangaben unter `manifest`. `None`: Es gibt nichts Neueres (bei `any` zählt jede andere Version).
    fn find(&self, manifest: &str, any: bool) -> Result<Option<Found>, String>;
    /// Lädt das zuletzt Gefundene und prüft die Signatur. `progress(gelesen, gesamt)`.
    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String>;
    /// Prüft das Geladene und setzt es ein bzw. legt alles dafür bereit. Danach folgt immer `finish`, sobald die Server stehen.
    fn install(&self) -> Result<(), String>;
    /// Schließt das Update ab. Mit `relaunch` endet die App dabei, und die neue Version öffnet sich.
    /// `false`: Den Neustart muss der Aufrufer übernehmen.
    fn finish(&self, relaunch: bool) -> bool;
    /// Setzt die aufgehobene vorige Version wieder ein, ohne Internet. `false`: Sie ist nicht mehr da.
    fn restore(&self, version: &str) -> bool;
    /// Geht das ohne Rückfrage (Passwort)? Nur dann wird von selbst installiert.
    fn silent(&self) -> bool;
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    phase: &'static str,
    current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes_per_second: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds_left: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_checked: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rolled_back_from: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Release {
    version: String,
    date: String,
    notes: String,
    prerelease: bool,
    current: bool,
    /// Lässt sich diese Version mit dem Updater holen? Versionen bis 1.x stammen von der Electron-App und haben keine `latest.json`.
    installable: bool,
}

pub(crate) struct Updater {
    with: Arc<dyn Updates>,
    state: Mutex<State>,
    /// Suchen, Laden und Installieren laufen nie gleichzeitig.
    busy: AtomicBool,
    skip: AtomicBool,
    releases: Mutex<Option<(Instant, Vec<Release>)>>,
}

impl Updater {
    pub(crate) fn new(version: &str, with: Arc<dyn Updates>) -> Updater {
        let state = State {
            phase: "idle",
            current_version: version.into(),
            ..State::default()
        };
        Updater {
            with,
            state: Mutex::new(state),
            busy: AtomicBool::new(false),
            skip: AtomicBool::new(false),
            releases: Mutex::default(),
        }
    }

    fn phase(&self) -> &'static str {
        lock(&self.state).phase
    }
}

/// Gibt `busy` am Ende immer wieder frei.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Liegt `now` im Zeitfenster ab `start` (`HH:MM`)? Auch über Mitternacht hinweg.
fn in_window(now: NaiveTime, start: &str) -> bool {
    let Ok(s) = NaiveTime::parse_from_str(start, "%H:%M") else {
        return false;
    };
    let day = 86_400;
    (now.num_seconds_from_midnight() + day - s.num_seconds_from_midnight()) % day < NIGHT
}

fn manifest(tag: Option<&str>) -> String {
    match tag {
        Some(v) => format!("https://github.com/{REPO}/releases/download/v{v}/latest.json"),
        None => format!("https://github.com/{REPO}/releases/latest/download/latest.json"),
    }
}

impl App {
    fn updater_set(&self, f: impl FnOnce(&mut State)) {
        let mut s = lock(&self.updater.state);
        f(&mut s);
        let v = json!(*s);
        drop(s);
        self.servers.emit("updater.state", v);
    }

    fn updater_fail(&self, e: &str) {
        self.warn(&format!("Update: {e}"));
        self.updater_set(|s| {
            s.phase = "error";
            s.error = Some(e.into());
            s.seconds_left = None;
        });
    }

    fn updater_begin(&self) -> Option<Busy<'_>> {
        let b = &self.updater.busy;
        (!b.swap(true, Ordering::SeqCst)).then(|| Busy(b))
    }

    /// Veröffentlichte Versionen aus GitHub (5 Minuten zwischengespeichert).
    fn releases(&self) -> Result<Vec<Release>, ApiError> {
        let mut cache = lock(&self.updater.releases);
        if let Some((_, l)) = cache.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(300)) {
            return Ok(l.clone());
        }
        let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
        let head = [("accept", "application/vnd.github+json"), ("user-agent", "TRM-Craft")];
        let answer = self.servers.o.http.request("GET", &url, &head, None);
        let (status, text) = answer.map_err(|e| internal(format!("Die Versionsliste konnte nicht geladen werden: {e}")))?;
        let list: Option<Vec<Value>> = serde_json::from_str(&text).ok().filter(|_| status == 200);
        let list = list.ok_or_else(|| internal(format!("Die Versionsliste konnte nicht geladen werden ({status}).")))?;
        let one = |r: &Value| {
            let version = r["tag_name"].as_str()?.strip_prefix('v')?.to_string();
            Version::parse(&version).ok()?;
            let text = |k: &str| r[k].as_str().unwrap_or_default().to_string();
            (r["draft"] != true).then(|| Release {
                current: version == self.version,
                date: text("published_at"),
                notes: text("body"),
                prerelease: r["prerelease"] == true,
                installable: r["assets"].as_array().is_some_and(|a| a.iter().any(|f| f["name"] == "latest.json")),
                version,
            })
        };
        let l: Vec<Release> = list.iter().filter_map(one).collect();
        *cache = Some((Instant::now(), l.clone()));
        Ok(l)
    }

    fn updater_find(&self) -> Result<Option<Found>, String> {
        let beta = self.setting("updates")["channel"] == "beta";
        let mine = Version::parse(&self.version).map_err(|e| e.to_string())?;
        let mut tag = None;
        if beta {
            let all = self.releases().map_err(|e| e.error)?;
            let best = all
                .iter()
                .filter(|r| r.installable)
                .filter_map(|r| Version::parse(&r.version).ok())
                .max();
            match best {
                Some(b) if b > mine => tag = Some(b.to_string()),
                _ => return Ok(None),
            }
        }
        // Wer von Beta auf Stabil wechselt, darf auf die letzte stabile Version zurück.
        let any = !beta && !mine.pre.is_empty();
        // Die ersten Betas gibt es vor jeder stabilen Version, die sich so laden lässt. Das ist kein Fehler.
        if any {
            let all = self.releases().map_err(|e| e.error)?;
            if !all.iter().any(|r| r.installable && !r.prerelease) {
                return Ok(None);
            }
        }
        let found = self.updater.with.find(&manifest(tag.as_deref()), any)?;
        Ok(found.filter(|f| f.version != self.version && !self.guard.is_bad(&f.version)))
    }

    /// `by_hand`: Der Nutzer sucht selbst. Nur dann wird auch eine Version angeboten, die er verlassen hat.
    pub(crate) fn updater_check(&self, by_hand: bool) {
        if !self.packaged {
            // Im Entwicklungsmodus gibt es keine Update-Quelle.
            return self.updater_set(|s| {
                s.phase = "uptodate";
                s.last_checked = Some(now_ms());
            });
        }
        let Some(busy) = self.updater_begin() else { return };
        if self.updater.phase() == "ready" {
            return;
        }
        self.updater_set(|s| {
            s.phase = "checking";
            s.error = None;
        });
        let left = |f: &Found| self.guard.was_left(&f.version);
        let found = self.updater_find().map(|f| f.filter(|f| by_hand || !left(f)));
        let known = found.as_ref().is_ok_and(|f| f.as_ref().is_some_and(left));
        let auto = self.setting("updates")["autoInstall"] == true && !known;
        match found {
            Err(e) => self.updater_fail(&format!("Die Suche nach Updates ist fehlgeschlagen: {e}")),
            Ok(None) => self.updater_set(|s| {
                s.phase = "uptodate";
                s.last_checked = Some(now_ms());
            }),
            Ok(Some(f)) => {
                self.updater_set(|s| {
                    s.phase = "available";
                    (s.version, s.notes) = (Some(f.version), Some(f.notes));
                    s.percent = Some(0.0);
                    s.last_checked = Some(now_ms());
                });
                if auto {
                    self.updater_load();
                }
            }
        }
        drop(busy);
    }

    /// Lädt das Gefundene. Der Aufrufer hält `busy`.
    fn updater_load(&self) -> bool {
        self.updater_set(|s| {
            s.phase = "downloading";
            s.percent = Some(0.0);
        });
        let (start, mut last) = (Instant::now(), None::<Instant>);
        let mut progress = |got: u64, all: Option<u64>| {
            if last.is_some_and(|l| l.elapsed() < Duration::from_millis(200)) {
                return;
            }
            last = Some(Instant::now());
            let secs = start.elapsed().as_secs_f64().max(0.001);
            self.updater_set(|s| {
                s.percent = all.filter(|a| *a > 0).map(|a| (got as f64 / a as f64 * 100.0).min(100.0));
                s.bytes_per_second = Some((got as f64 / secs) as u64);
            });
        };
        if let Err(e) = self.updater.with.download(&mut progress) {
            self.updater_fail(&format!("Der Download ist fehlgeschlagen: {e}"));
            return false;
        }
        self.updater_set(|s| {
            s.phase = "ready";
            s.percent = Some(100.0);
            s.bytes_per_second = None;
        });
        true
    }

    fn updater_download(&self) {
        let Some(_busy) = self.updater_begin() else { return };
        if self.updater.phase() == "available" {
            self.updater_load();
        }
    }

    /// Kündigt das Update auf laufenden Servern an, stoppt sie sauber und installiert. Danach laufen sie von selbst wieder an.
    fn updater_install(&self) {
        let Some(_busy) = self.updater_begin() else { return };
        if self.updater.phase() != "ready" {
            return;
        }
        let u = &self.updater;
        u.skip.store(false, Ordering::SeqCst);
        if self.servers.active_count() > 0 {
            for left in (1..=COUNTDOWN).rev() {
                if u.skip.load(Ordering::SeqCst) || self.servers.shutting_down.load(Ordering::SeqCst) {
                    break;
                }
                self.updater_set(|s| {
                    s.phase = "countdown";
                    s.seconds_left = Some(left);
                });
                if matches!(left, COUNTDOWN | 30 | 10) {
                    for s in self.servers.list().iter().filter(|s| s["status"] == "running") {
                        let id = s["id"].as_str().unwrap_or_default();
                        let _ = self.servers.say(id, &format!("Der Server startet in {left} Sekunden neu."));
                    }
                }
                std::thread::sleep(self.servers.o.second);
            }
        }
        // Die App wird beendet: nichts mehr installieren und vor allem nicht neu öffnen. Das übernimmt `install_on_quit`.
        if self.servers.shutting_down.load(Ordering::SeqCst) {
            return self.updater_set(|s| {
                s.phase = "ready";
                s.seconds_left = None;
            });
        }
        self.updater_set(|s| {
            s.phase = "installing";
            s.seconds_left = None;
        });
        // Erst prüfen und bereitlegen, dann stoppen: Taugt das Update nichts, laufen die Server einfach weiter.
        if let Err(e) = u.with.install() {
            return self.updater_fail(&format!("Die Installation ist fehlgeschlagen: {e}"));
        }
        self.shutdown(true);
        if !u.with.finish(true) {
            self.host.relaunch();
        }
    }

    fn updater_install_later(&self) {
        let me = self.me.clone();
        std::thread::spawn(move || {
            if let Some(a) = me.upgrade() {
                a.updater_install();
            }
        });
    }

    /// Ist das gefundene Update eine Version, die der Nutzer verlassen hat? Die installiert nur er selbst wieder.
    fn updater_left(&self) -> bool {
        let v = lock(&self.updater.state).version.clone();
        v.is_some_and(|v| self.guard.was_left(&v))
    }

    /// Beim Beenden, nachdem alle Server gestoppt sind: Ein geladenes Update still installieren.
    pub fn install_on_quit(&self) {
        // Ein laufender Countdown merkt erst beim nächsten Schritt, dass die App endet.
        let end = Instant::now() + self.servers.o.second * 3;
        while self.updater.phase() == "countdown" && Instant::now() < end {
            std::thread::sleep(self.servers.o.second / 20);
        }
        let auto = self.setting("updates")["autoInstall"] == true && !self.updater_left();
        if auto && self.updater.phase() == "ready" && self.updater.with.silent() {
            if let Some(_busy) = self.updater_begin() {
                match self.updater.with.install() {
                    Ok(()) => drop(self.updater.with.finish(false)),
                    Err(e) => self.warn(&format!("Update beim Beenden: {e}")),
                }
            }
        }
    }

    /// Holt eine andere veröffentlichte Version zurück.
    fn updater_rollback(&self, version: &str) -> Result<(), ApiError> {
        let Ok(target) = Version::parse(version) else {
            return Err(bad("Ungültige Version."));
        };
        if !self.packaged {
            return Err(bad("In der Entwicklungsversion lässt sich keine andere Version installieren."));
        }
        let busy = self.updater_begin().ok_or_else(|| bad("Es läuft gerade ein Update."))?;
        let found = self.updater.with.find(&manifest(Some(version)), true).map_err(internal)?;
        let f = found
            .filter(|f| f.version == version)
            .ok_or_else(|| bad("Diese Version lässt sich nicht automatisch installieren."))?;
        self.updater_set(|s| (s.version, s.notes, s.error) = (Some(f.version), Some(f.notes), None));
        let loaded = self.updater_load();
        drop(busy);
        if !loaded {
            return Err(internal(lock(&self.updater.state).error.clone().unwrap_or_default()));
        }
        // Sonst käme die verlassene Version bei der nächsten Suche sofort zurück.
        if Version::parse(&self.version).is_ok_and(|mine| target < mine) {
            self.guard.leave();
        }
        self.updater_install_later();
        Ok(())
    }

    /// Vor dem ersten Fenster. `true`: Die vorige Version wird gerade installiert, die App soll sich beenden.
    pub fn startup_guard(&self) -> bool {
        if let Some(target) = self.guard.on_start().filter(|_| self.packaged) {
            self.warn(&format!(
                "Version {} startete mehrmals nicht durch, zurück zu {target}.",
                self.version
            ));
            let w = &self.updater.with;
            // Die vorige Version liegt normalerweise noch hier. Nur sonst wird sie neu geladen.
            let done = if w.restore(&target) {
                Ok(())
            } else {
                w.find(&manifest(Some(&target)), true).and_then(|f| match f {
                    Some(f) if f.version == target => w.download(&mut |_, _| {}).and_then(|()| w.install()),
                    _ => Err("Diese Version gibt es nicht mehr.".into()),
                })
            };
            match done {
                Ok(()) => {
                    self.shutdown(false);
                    w.finish(true);
                    return true;
                }
                // Zum Beispiel ohne Internet: normal weiterstarten.
                Err(e) => self.warn(&format!("Zurückholen nicht möglich: {e}")),
            }
        }
        if let Some(v) = self.guard.take_notice() {
            self.updater_set(|s| s.rolled_back_from = Some(v.clone()));
            if self.setting("notifications")["desktop"] == true {
                let text = format!("Version {v} ist abgestürzt. Die vorherige Version wurde wiederhergestellt.");
                self.host.notify("TRM-Craft", &text);
            }
        }
        false
    }

    /// Die Oberfläche steht und die App lief eine Weile (oder wurde normal beendet).
    pub fn mark_healthy(&self) {
        let old = self.guard.load();
        let updated =
            old.last_good_version.is_some_and(|g| g != self.version) && !old.bad_versions.iter().any(|v| v.starts_with(&self.version));
        self.guard.healthy();
        if updated {
            let text = format!("Version {} ist installiert und läuft.", label(&self.version));
            self.phone(crate::phone::Kind::Update, "TRM-Craft aktualisiert", &text);
        }
    }

    fn players_online(&self) -> usize {
        let n = |s: &Value| s["players"].as_array().map_or(0, Vec::len);
        self.servers.list().iter().map(n).sum()
    }

    /// Prüft regelmäßig auf Updates und installiert ein fertiges zum gewählten Zeitpunkt.
    pub(crate) fn updater_watch(&self) {
        let me = self.me.clone();
        let tick = self.servers.o.second * 30;
        self.servers.o.rt.spawn(async move {
            tokio::time::sleep(tick / 4).await;
            let mut next = Instant::now();
            loop {
                let Some(app) = me.upgrade() else { return };
                if app.servers.shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                let due = Instant::now() >= next;
                if due {
                    let h = app.setting("updates")["checkIntervalHours"].as_u64().unwrap_or(6).max(1);
                    next = Instant::now() + Duration::from_secs(h * 3600);
                }
                let _ = tokio::task::spawn_blocking(move || app.updater_tick(due)).await;
                tokio::time::sleep(tick).await;
            }
        });
    }

    fn updater_tick(&self, due: bool) {
        if due {
            let before = self.updater.phase();
            self.updater_check(false);
            if before != "ready" && self.updater.phase() == "ready" && self.setting("notifications")["desktop"] == true {
                let v = lock(&self.updater.state).version.clone().unwrap_or_default();
                self.host.notify(
                    "TRM-Craft",
                    &format!("Version {} ist geladen und kann installiert werden.", label(&v)),
                );
            }
        }
        if self.updater.phase() != "ready" || self.updater_left() {
            return;
        }
        let s = self.setting("updates");
        let now = match s["installMode"].as_str() {
            Some("idle") => self.players_online() == 0,
            Some("night") => in_window(Local::now().time(), s["nightTime"].as_str().unwrap_or("04:00")),
            _ => false,
        };
        // Von selbst nur, wenn dabei kein Fenster mit einer Passwort-Frage aufgeht.
        if now && self.updater.with.silent() {
            self.updater_install_later();
        }
    }

    pub(crate) fn updater_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let null = Ok(Value::Null);
        Some(match c.strip_prefix("updater.")? {
            "getState" => Ok(json!(*lock(&self.updater.state))),
            "check" => {
                self.updater_check(true);
                null
            }
            "download" => {
                self.updater_download();
                null
            }
            "installNow" => {
                self.updater_install_later();
                null
            }
            "skipCountdown" => {
                self.updater.skip.store(true, Ordering::SeqCst);
                null
            }
            "releases" => self.releases().map(|l| json!(l)),
            "rollback" => self.updater_rollback(a.as_str().unwrap_or_default()).map(|()| Value::Null),
            _ => return None,
        })
    }
}

/// Nur für Tests: ein Update aus dem Speicher.
pub mod testing {
    use super::*;

    #[derive(Default)]
    pub struct MockUpdates {
        /// Adresse der Versionsangaben → Version.
        pub offers: Mutex<Vec<(String, String)>>,
        pub fail_install: AtomicBool,
        /// Liegt die vorige Version noch auf der Platte?
        pub kept: AtomicBool,
        pub log: Mutex<Vec<String>>,
    }

    impl MockUpdates {
        fn note(&self, s: String) {
            lock(&self.log).push(s);
        }
    }

    impl Updates for MockUpdates {
        fn find(&self, manifest: &str, any: bool) -> Result<Option<Found>, String> {
            self.note(format!("find {manifest} {any}"));
            let l = lock(&self.offers);
            let hit = l.iter().find(|(u, _)| manifest.ends_with(u.as_str())).ok_or("404")?;
            Ok(Some(Found {
                version: hit.1.clone(),
                notes: "### Neu".into(),
            }))
        }
        fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
            progress(5, Some(10));
            self.note("download".into());
            Ok(())
        }
        fn install(&self) -> Result<(), String> {
            self.note("install".into());
            if self.fail_install.load(Ordering::SeqCst) {
                return Err("abgebrochen".into());
            }
            Ok(())
        }
        fn finish(&self, relaunch: bool) -> bool {
            self.note(format!("finish {relaunch}"));
            false
        }
        fn restore(&self, version: &str) -> bool {
            self.note(format!("restore {version}"));
            self.kept.load(Ordering::SeqCst)
        }
        fn silent(&self) -> bool {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window_crosses_midnight() {
        let t = |s| NaiveTime::parse_from_str(s, "%H:%M").unwrap();
        assert!(in_window(t("04:00"), "04:00") && in_window(t("06:59"), "04:00"));
        assert!(!in_window(t("03:59"), "04:00") && !in_window(t("14:00"), "04:00"));
        assert!(in_window(t("00:30"), "23:00") && !in_window(t("02:00"), "23:00") && !in_window(t("02:00"), "quatsch"));
    }
}
