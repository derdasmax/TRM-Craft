//! Laden und Einsetzen von Updates. Laden und Prüfen der Signatur übernimmt der Tauri-Updater, das Einsetzen der Wächter
//! (`trm_app::selfupdate`): ohne Installer-Fenster, ohne Passwort, und mit dem Weg zurück, falls etwas schiefgeht.

use crate::HANDLE;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::Url;
use tauri_plugin_updater::{Update, UpdaterExt};
use trm_app::selfupdate::{self, Plan};
use trm_app::updater::{Found, Updates};
use trm_platform::userinstall::{self, UserInstall};
use trm_platform::{AppDirs, DirsInput, WINDOWS};

/// Der öffentliche Schlüssel kommt beim Bauen aus der Umgebung (siehe `.github/workflows/release.yml`).
pub const PUBKEY: Option<&str> = option_env!("TRM_UPDATE_PUBKEY");
/// Nur in Probe-Paketen der CI: Updates dürfen von einem Testserver kommen (`TRM_UPDATE_URL`). Die Signatur zählt auch dort.
const PROBE: bool = option_env!("TRM_UPDATE_PROBE").is_some();

/// Nur in Probe-Paketen: Die genannte Version stürzt beim Start ab. So prüft die CI den Weg zurück.
pub fn crash_for_test() {
    if PROBE && std::env::var("TRM_TEST_ABSTURZ").is_ok_and(|v| v == env!("CARGO_PKG_VERSION")) {
        std::process::exit(9);
    }
}

/// Wie die App auf diesem Rechner liegt. Danach richtet sich, welche Datei sie lädt und wie sie sich ersetzt.
enum Place {
    /// Windows: Der Installer läuft still.
    Windows(PathBuf),
    /// Linux im Benutzerordner.
    User(UserInstall),
    AppImage(PathBuf),
    /// Linux-Paket, das sich nicht umziehen ließ (zum Beispiel `noexec` auf dem Benutzerordner): Hier fragt das System nach dem Passwort.
    Package,
}

fn place() -> Place {
    let exe = std::env::current_exe().unwrap_or_default();
    if WINDOWS {
        return Place::Windows(exe);
    }
    if let Some(f) = std::env::var_os("APPIMAGE") {
        return Place::AppImage(f.into());
    }
    match UserInstall::new(&DirsInput::from_env()).filter(|u| exe.starts_with(u.exe().parent().unwrap_or(&exe))) {
        Some(u) => Place::User(u),
        None => Place::Package,
    }
}

pub struct TauriUpdates {
    found: Mutex<Option<Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
    plan: Mutex<Option<Plan>>,
    dirs: AppDirs,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl TauriUpdates {
    pub fn new(dirs: &AppDirs) -> TauriUpdates {
        TauriUpdates {
            found: Mutex::default(),
            bytes: Mutex::default(),
            plan: Mutex::default(),
            dirs: dirs.clone(),
        }
    }

    fn folder(&self) -> Result<PathBuf, String> {
        let d = self.dirs.cache.join("update");
        std::fs::create_dir_all(&d).map_err(text)?;
        Ok(d)
    }

    /// Die alte Version, wie sie der Wächter benutzt.
    fn backup(&self, p: &Place) -> Result<PathBuf, String> {
        Ok(match p {
            Place::User(u) => u.previous(),
            Place::Windows(_) => self.folder()?.join("trm-update.exe"),
            _ => self.folder()?.join("vorher.AppImage"),
        })
    }

    fn plan(&self, p: &Place, version: &str) -> Result<Plan, String> {
        let backup = self.backup(p)?;
        let mut plan = Plan {
            pid: std::process::id(),
            version: version.into(),
            old_version: env!("CARGO_PKG_VERSION").into(),
            backup,
            data: self.dirs.data.clone(),
            patience_secs: 120,
            ..Plan::default()
        };
        match p {
            Place::Windows(exe) => {
                plan.fallback.clone_from(exe);
                plan.target = windows_target(exe);
            }
            Place::User(u) => {
                (plan.target, plan.fallback) = (u.exe(), u.exe());
                plan.version_file = Some(u.exe().with_file_name("version"));
            }
            Place::AppImage(f) => (plan.target, plan.fallback) = (f.clone(), f.clone()),
            Place::Package => return Err("Das Paket gehört dem System.".into()),
        }
        Ok(plan)
    }

    /// Startet den Wächter. Er überlebt das Ende der App.
    fn guard(&self, plan: &Plan) -> Result<(), String> {
        let file = self.folder()?.join("plan.json");
        plan.save(&file).map_err(text)?;
        let mut c = trm_platform::quiet_command(&plan.backup);
        c.arg(selfupdate::ARG).arg(file);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        c.spawn().map(drop).map_err(text)
    }
}

/// Der Installer schreibt immer in den Benutzerordner. Eine Installation unter „Programme“ (MSI) zieht damit um.
fn windows_target(exe: &std::path::Path) -> PathBuf {
    let system = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"];
    let in_system = system.iter().filter_map(std::env::var_os).any(|d| exe.starts_with(d));
    match std::env::var_os("LOCALAPPDATA").filter(|_| in_system) {
        Some(l) => PathBuf::from(l).join("TRM-Craft").join("trm-craft.exe"),
        None => exe.into(),
    }
}

/// Holt das Programm aus dem Archiv für die Benutzer-Installation.
fn unpack(bytes: &[u8], to: &std::path::Path) -> Result<(), String> {
    let mut a = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for e in a.entries().map_err(text)? {
        let mut e = e.map_err(text)?;
        if e.path().is_ok_and(|p| p.file_name().is_some_and(|n| n == "trm-craft")) {
            let mut v = Vec::new();
            e.read_to_end(&mut v).map_err(text)?;
            return std::fs::write(to, v).map_err(text);
        }
    }
    Err("Im Update fehlt das Programm.".into())
}

impl Updates for TauriUpdates {
    fn find(&self, manifest: &str, any: bool) -> Result<Option<Found>, String> {
        let key = PUBKEY
            .filter(|k| !k.is_empty())
            .ok_or("Diese App wurde ohne Update-Schlüssel gebaut.")?;
        let app = HANDLE.get().ok_or("Die App ist noch nicht bereit.")?;
        let probe = std::env::var("TRM_UPDATE_URL").ok().filter(|_| PROBE);
        let url: Url = probe.as_deref().unwrap_or(manifest).parse().map_err(|_| "Ungültige Adresse.")?;
        let mut b = app.updater_builder().pubkey(key).endpoints(vec![url]).map_err(text)?;
        if any {
            b = b.version_comparator(|current, update| update.version != current);
        }
        if matches!(place(), Place::User(_)) {
            b = b.target("linux-x86_64-user");
        }
        let updater = b.build().map_err(text)?;
        let found = tauri::async_runtime::block_on(updater.check()).map_err(text)?;
        let out = found.as_ref().map(|u| Found {
            version: u.version.clone(),
            notes: u.body.clone().unwrap_or_default(),
        });
        *lock(&self.found) = found;
        *lock(&self.bytes) = None;
        *lock(&self.plan) = None;
        Ok(out)
    }

    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
        let u = lock(&self.found).clone().ok_or("Es ist kein Update ausgewählt.")?;
        let mut got = 0;
        let part = |n: usize, all: Option<u64>| {
            got += n as u64;
            progress(got, all);
        };
        let b = tauri::async_runtime::block_on(u.download(part, || {})).map_err(text)?;
        *lock(&self.bytes) = Some(b);
        Ok(())
    }

    /// Unter Linux ist die neue Version danach eingesetzt, unter Windows liegt alles für den Wächter bereit.
    fn install(&self) -> Result<(), String> {
        let u = lock(&self.found).clone().ok_or("Es ist kein Update ausgewählt.")?;
        let b = lock(&self.bytes);
        let b = b.as_ref().ok_or("Das Update ist noch nicht geladen.")?;
        let p = place();
        if matches!(p, Place::Package) {
            return u.install(b).map_err(text);
        }
        let mut plan = self.plan(&p, &u.version)?;
        match &p {
            Place::Windows(exe) => {
                let setup = self.folder()?.join("setup.exe");
                std::fs::write(&setup, b).map_err(text)?;
                std::fs::copy(exe, &plan.backup).map_err(text)?;
                plan.setup = Some(setup);
            }
            Place::User(user) => {
                let new = self.folder()?.join("trm-craft.neu");
                unpack(b, &new)?;
                let done = user.put(&new, &u.version).map_err(text);
                let _ = std::fs::remove_file(new);
                done?;
            }
            Place::AppImage(f) => {
                std::fs::copy(f, &plan.backup).map_err(text)?;
                let new = f.with_extension("neu");
                let put = || {
                    std::fs::write(&new, b)?;
                    userinstall::executable(&new)?;
                    userinstall::self_test(&new, &u.version)?;
                    std::fs::rename(&new, f)
                };
                if let Err(e) = put() {
                    let _ = std::fs::remove_file(&new);
                    return Err(text(e));
                }
            }
            Place::Package => {}
        }
        *lock(&self.plan) = Some(plan);
        Ok(())
    }

    fn finish(&self, relaunch: bool) -> bool {
        let Some(mut plan) = lock(&self.plan).take() else { return false };
        // Ohne Neustart ist unter Linux schon alles getan.
        if !relaunch && plan.setup.is_none() {
            return true;
        }
        plan.relaunch = relaunch;
        if !crate::window_open() {
            plan.args.push("--hidden".into());
        }
        if let Err(e) = self.guard(&plan) {
            eprintln!("TRM-Craft: Der Update-Wächter startet nicht: {e}");
            return false;
        }
        if relaunch {
            std::process::exit(0);
        }
        true
    }

    fn restore(&self, version: &str) -> bool {
        let p = place();
        if matches!(p, Place::Package) {
            return false;
        }
        let Ok(mut plan) = self.plan(&p, version) else { return false };
        if userinstall::self_test(&plan.backup, version).is_err() || selfupdate::put_back(&plan.backup, &plan.target).is_err() {
            return false;
        }
        if let Some(f) = &plan.version_file {
            let _ = std::fs::write(f, version);
        }
        trm_platform::desktop::set_installed_version(version);
        // Der Wächter startet die alte Version, sobald diese hier zu ist.
        plan.args.clear();
        *lock(&self.plan) = Some(plan);
        true
    }

    fn silent(&self) -> bool {
        !matches!(place(), Place::Package)
    }
}
