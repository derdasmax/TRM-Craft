//! Befehlsverteiler der App: Die Oberfläche ruft `invoke(befehl, argumente)` auf, hier landet jeder Aufruf.
//! Das Crate kennt kein Tauri; so lässt sich alles ohne Fenster testen, und die Fernzugriff-API nutzt später denselben Verteiler.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod backups;
mod create;
pub mod files;
pub mod http;
pub mod install;
pub mod installer;
pub mod javamgr;
pub mod live;
mod ops;
pub mod paths;
pub mod players;
pub mod properties;
pub mod schedule;
pub mod servers;
pub mod settings;
pub mod trash;
pub mod worlds;
pub mod ziputil;

use serde_json::{json, Value};
use settings::SettingsStore;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use trm_platform::{AppDirs, DataLock, LockError, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Sperrt den Datenordner. So schreiben nie zwei TRM-Craft-Fenster (oder Windows und Linux im Dual-Boot) gleichzeitig hinein.
fn lock_data(dirs: &AppDirs) -> Result<DataLock, ApiError> {
    let path = dirs.data.join("trm-craft.lock");
    let host = sysinfo::System::host_name().unwrap_or_else(|| "pc".into());
    // Nach einem Absturz bleibt die Sperre liegen. Gibt es den Prozess auf diesem PC nicht mehr, gilt sie nicht.
    if let Some(l) = DataLock::peek(&path).filter(|l| l.os == dirs.os && l.host == host) {
        let pid = sysinfo::Pid::from_u32(l.pid);
        let mut s = sysinfo::System::new();
        s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        if s.process(pid).is_none() {
            remove_stale(&path)?;
        }
    }
    DataLock::acquire(&path, dirs.os, &host, std::process::id(), now_ms()).map_err(|e| match e {
        LockError::HeldByOther { .. } => ApiError::new(
            ErrorCode::Conflict,
            "TRM-Craft läuft bereits und benutzt diesen Datenordner. Schließe das andere Fenster zuerst.",
        ),
        other => ApiError::new(ErrorCode::Internal, other.to_string()),
    })
}

fn remove_stale(path: &Path) -> Result<(), ApiError> {
    std::fs::remove_file(path).map_err(|e| ApiError::new(ErrorCode::Internal, format!("Alte Sperrdatei: {e}")))
}

pub struct App {
    pub dirs: AppDirs,
    pub version: String,
    pub packaged: bool,
    settings: Mutex<SettingsStore>,
    pub servers: Arc<servers::Servers>,
    lock: Mutex<Option<DataLock>>,
}

impl App {
    pub fn new(dirs: AppDirs, version: &str, packaged: bool, opts: servers::Options) -> Result<App, ApiError> {
        dirs.create_all()
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("Ordner konnten nicht angelegt werden: {e}")))?;
        let guard = lock_data(&dirs)?;
        let store = SettingsStore::open(dirs.data.join("settings.json"));
        let servers = Arc::new(servers::Servers::new(dirs.clone(), opts)?);
        Ok(App {
            dirs,
            version: version.to_string(),
            packaged,
            settings: Mutex::new(store),
            servers,
            lock: Mutex::new(Some(guard)),
        })
    }

    /// Hintergrundarbeit: Spieler abgleichen, Autostart, Lebenszeichen der Datensperre.
    pub fn start_background(self: &Arc<Self>, rt: &tokio::runtime::Handle) -> Result<(), ApiError> {
        self.servers.start_monitoring();
        let me = Arc::downgrade(self);
        rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                let Some(app) = me.upgrade() else { return };
                let mut guard = app.lock.lock().unwrap_or_else(PoisonError::into_inner);
                match guard.as_mut() {
                    Some(l) => {
                        if let Err(e) = l.heartbeat(now_ms()) {
                            eprintln!("TRM-Craft: Sperrdatei nicht erneuert: {e}");
                        }
                    }
                    None => return,
                }
            }
        });
        self.servers.resume()
    }

    /// Stoppt alle Server sauber und gibt den Datenordner frei. Mehrfacher Aufruf ist harmlos.
    pub fn shutdown(&self, resume: bool) {
        self.servers.shutdown(resume);
        if let Some(l) = self.lock.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = l.release();
        }
    }

    /// Führt einen Befehl aus. Unbekannte Befehle und noch nicht umgesetzte liefern einen ehrlichen Fehler, nie erfundene Daten.
    pub fn handle(&self, command: &str, args: Value) -> Result<Value, ApiError> {
        if let Some(r) = self.servers.handle(command, args.clone()) {
            return r;
        }
        match command {
            "app.info" => Ok(json!({
                "name": "TRM-Craft",
                "version": self.version,
                "platform": self.dirs.os.folder(),
                "dataDir": self.dirs.data.to_string_lossy(),
                "isPackaged": self.packaged,
            })),
            "settings.get" => Ok(self.settings.lock().unwrap_or_else(|e| e.into_inner()).get()),
            "settings.update" => self.settings.lock().unwrap_or_else(|e| e.into_inner()).update(&args),
            "settings.reset" => {
                let keys: Vec<String> = serde_json::from_value(args)
                    .map_err(|_| ApiError::new(ErrorCode::InvalidArgs, "Erwartet eine Liste von Bereichen."))?;
                self.settings.lock().unwrap_or_else(|e| e.into_inner()).reset(&keys)
            }
            "system.memory" => {
                let mut s = sysinfo::System::new();
                s.refresh_memory();
                Ok(json!({ "totalMb": s.total_memory() / 1_048_576, "freeMb": s.available_memory() / 1_048_576 }))
            }
            // Neu in der Rust-Version: Welches System läuft, und wurde die Wahl getroffen?
            "system.info" => {
                Ok(json!({ "os": self.dirs.os.folder(), "arch": std::env::consts::ARCH, "dataDir": self.dirs.data.to_string_lossy() }))
            }
            other => {
                if trm_remote::guard::known_command(other) {
                    Err(ApiError::new(
                        ErrorCode::Internal,
                        format!("„{other}“ ist in der Rust-Version noch nicht umgesetzt."),
                    ))
                } else {
                    Err(ApiError::new(ErrorCode::UnknownCommand, format!("Unbekannter Befehl: {other}")))
                }
            }
        }
    }
}

pub fn current_os() -> Os {
    Os::current()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use trm_platform::DirsInput;

    pub fn app_with(d: &std::path::Path, rt: &tokio::runtime::Runtime, http: MockHttp) -> App {
        let i = DirsInput {
            home: Some(d.join("home")),
            shared_data_dir: None,
            ..DirsInput::default()
        };
        let o = servers::Options {
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
            http: Arc::new(http),
            java_override: None,
            restart_delay: None,
            idle_override: None,
            second: Duration::from_secs(1),
        };
        App::new(AppDirs::compute(Os::Linux, &i).unwrap(), "2.0.0-dev", false, o).unwrap()
    }

    fn app(d: &std::path::Path, rt: &tokio::runtime::Runtime) -> App {
        app_with(d, rt, MockHttp::default())
    }

    #[test]
    fn app_info_and_unknown_commands() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = app(d.path(), &rt);
        let i = a.handle("app.info", Value::Null).unwrap();
        assert_eq!(i["name"], "TRM-Craft");
        assert_eq!(i["platform"], "linux");
        assert_eq!(a.handle("gibt.es.nicht", Value::Null).unwrap_err().code, ErrorCode::UnknownCommand);
        let e = a.handle("bench.run", Value::Null).unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal);
        assert!(e.error.contains("noch nicht umgesetzt"));
    }

    #[test]
    fn servers_list_is_empty_without_file_and_reads_the_electron_format() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let dd = d.path().join("data");
        std::fs::create_dir_all(&dd).unwrap();
        let a = app(d.path(), &rt);
        assert_eq!(a.handle("servers.list", Value::Null).unwrap(), json!([]));
        drop(a);
        let a0 = app(d.path(), &rt);
        std::fs::write(a0.dirs.data.join("servers.json"), "{\"servers\":[{\"id\":\"a1\",\"name\":\"Test\",\"loader\":\"paper\",\"mcVersion\":\"1.21.4\",\"dir\":\"x\",\"port\":25565,\"ramMb\":2048,\"javaMajor\":21,\"launch\":{\"type\":\"jar\",\"jar\":\"server.jar\"},\"createdAt\":\"2026-01-01T00:00:00Z\"}]}").unwrap();
        let a = app(d.path(), &rt);
        let l = a.handle("servers.list", Value::Null).unwrap();
        assert_eq!(l.as_array().map(Vec::len), Some(1));
        assert_eq!(l[0]["name"], "Test");
        assert_eq!(l[0]["status"], "stopped");
    }

    #[test]
    fn memory_is_plausible() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let m = app(d.path(), &rt).handle("system.memory", Value::Null).unwrap();
        assert!(m["totalMb"].as_u64().unwrap() > 100);
    }
}
