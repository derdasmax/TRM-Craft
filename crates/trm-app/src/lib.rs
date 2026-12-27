//! Befehlsverteiler der App: Die Oberfläche ruft `invoke(befehl, argumente)` auf, hier landet jeder Aufruf.
//! Das Crate kennt kein Tauri; so lässt sich alles ohne Fenster testen, und die Fernzugriff-API nutzt später denselben Verteiler.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod settings;

use serde_json::{json, Value};
use settings::SettingsStore;
use std::path::PathBuf;
use std::sync::Mutex;
use trm_core::records::ServerFile;
use trm_platform::{AppDirs, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

pub struct App {
    pub dirs: AppDirs,
    pub version: String,
    pub packaged: bool,
    settings: Mutex<SettingsStore>,
}

impl App {
    pub fn new(dirs: AppDirs, version: &str, packaged: bool) -> Result<App, ApiError> {
        dirs.create_all()
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("Ordner konnten nicht angelegt werden: {e}")))?;
        let store = SettingsStore::open(dirs.data.join("settings.json"));
        Ok(App {
            dirs,
            version: version.to_string(),
            packaged,
            settings: Mutex::new(store),
        })
    }

    fn servers_file(&self) -> PathBuf {
        self.dirs.data.join("servers.json")
    }

    /// Führt einen Befehl aus. Unbekannte Befehle und noch nicht umgesetzte liefern einen ehrlichen Fehler, nie erfundene Daten.
    pub fn handle(&self, command: &str, args: Value) -> Result<Value, ApiError> {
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
            "servers.list" => {
                let f = ServerFile::read(&self.servers_file()).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
                serde_json::to_value(f.servers).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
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
    use trm_platform::DirsInput;

    fn app(d: &std::path::Path) -> App {
        let i = DirsInput {
            home: Some(d.join("home")),
            shared_data_dir: None,
            ..DirsInput::default()
        };
        App::new(AppDirs::compute(Os::Linux, &i).unwrap(), "2.0.0-dev", false).unwrap()
    }

    #[test]
    fn app_info_and_unknown_commands() {
        let d = tempfile::tempdir().unwrap();
        let a = app(d.path());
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
        let d = tempfile::tempdir().unwrap();
        let a = app(d.path());
        assert_eq!(a.handle("servers.list", Value::Null).unwrap(), json!([]));
        std::fs::write(a.dirs.data.join("servers.json"), "{\"servers\":[{\"id\":\"a1\",\"name\":\"Test\",\"loader\":\"paper\",\"mcVersion\":\"1.21.4\",\"dir\":\"x\",\"port\":25565,\"ramMb\":2048,\"javaMajor\":21,\"launch\":{\"type\":\"jar\",\"jar\":\"server.jar\"},\"createdAt\":\"2026-01-01T00:00:00Z\"}]}").unwrap();
        let l = a.handle("servers.list", Value::Null).unwrap();
        assert_eq!(l.as_array().map(Vec::len), Some(1));
        assert_eq!(l[0]["name"], "Test");
    }

    #[test]
    fn memory_is_plausible() {
        let d = tempfile::tempdir().unwrap();
        let m = app(d.path()).handle("system.memory", Value::Null).unwrap();
        assert!(m["totalMb"].as_u64().unwrap() > 100);
    }
}
