//! Betrieb ohne Fenster (`--headless`): Server, Fernzugriff und SFTP laufen als Dienst des Benutzers weiter, auch ohne
//! Anmeldung am Desktop. Öffnet jemand das Fenster, übernimmt es die Server und gibt sie beim Beenden zurück.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use trm_app::host::{Filter, Host};
use trm_app::servers::Options;
use trm_app::vault::SystemVault;
use trm_app::{App, Services};
use trm_platform::AppDirs;

const UNIT: &str = "trm-craft.service";

fn systemctl(args: &[&str]) -> bool {
    let r = Command::new("systemctl").arg("--user").args(args).output();
    cfg!(target_os = "linux") && r.is_ok_and(|o| o.status.success())
}

/// Führt der Dienst gerade die Server?
pub fn running() -> bool {
    std::env::var_os("TRM_DATA_DIR").is_none() && systemctl(&["is-active", "--quiet", UNIT])
}

/// Ist der Dienst eingerichtet?
pub fn installed() -> bool {
    std::env::var_os("TRM_DATA_DIR").is_none() && systemctl(&["is-enabled", "--quiet", UNIT])
}

pub fn control(what: &str) {
    if !systemctl(&[what, UNIT]) {
        eprintln!("TRM-Craft: Der Hintergrunddienst hat „{what}“ nicht ausgeführt.");
    }
}

/// Ohne Desktop landen Hinweise im Journal des Dienstes (`journalctl --user -u trm-craft`).
struct Journal;

impl Host for Journal {
    fn notify(&self, title: &str, body: &str) {
        eprintln!("{title}: {body}");
    }
    fn open_url(&self, _: &str) -> Result<(), String> {
        Err("Ohne Fenster nicht möglich.".into())
    }
    fn open_folder(&self, _: &Path) -> Result<(), String> {
        Err("Ohne Fenster nicht möglich.".into())
    }
    fn copy(&self, _: &str) -> Result<(), String> {
        Err("Ohne Fenster nicht möglich.".into())
    }
    fn pick_file(&self, _: &[Filter]) -> Option<PathBuf> {
        None
    }
    fn save_file(&self, _: &str, _: &[Filter]) -> Option<PathBuf> {
        None
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    /// Der Dienst wird nach einem Fehlercode von systemd neu gestartet; die Server sind da schon sauber gestoppt.
    fn relaunch(&self) {
        std::process::exit(75);
    }
}

#[cfg(unix)]
async fn stop_signal() -> std::io::Result<()> {
    use tokio::signal::unix::{signal, SignalKind};
    let (mut term, mut int) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?);
    tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
    Ok(())
}
#[cfg(not(unix))]
async fn stop_signal() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}

pub fn run(dirs: AppDirs) {
    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => return stop(&e.to_string()),
    };
    let with = Services {
        host: Arc::new(Journal),
        vault: Arc::new(SystemVault::new(dirs.config.join("vault.json"))),
        sys: Arc::new(trm_app::sys::RealSys),
        updates: Arc::new(crate::updates::TauriUpdates::default()),
    };
    let o = Options {
        rt: rt.handle().clone(),
        emit: Arc::new(|_, _| ()),
        ..crate::options()
    };
    // Updates kommen über das Fenster oder die Paketverwaltung, nicht über den Dienst.
    let app = match App::new(dirs, env!("CARGO_PKG_VERSION"), false, o, with) {
        Ok(a) => a,
        Err(e) => return stop(&e.error),
    };
    if let Err(e) = app.start_background(rt.handle()) {
        app.shutdown(true);
        return stop(&e.error);
    }
    eprintln!("TRM-Craft {} läuft ohne Fenster.", env!("CARGO_PKG_VERSION"));
    if let Err(e) = rt.block_on(stop_signal()) {
        eprintln!("TRM-Craft: Signale sind nicht verfügbar: {e}");
    }
    // Was gerade läuft, startet beim nächsten Mal von selbst wieder, im Dienst wie im Fenster.
    app.shutdown(true);
}

fn stop(why: &str) {
    eprintln!("TRM-Craft: {why}");
    std::process::exit(1);
}
