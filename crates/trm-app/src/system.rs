//! Befehle rund um die App selbst: Protokoll, Absturzbericht, Zwischenablage, Dialoge, Einstellungen als Datei.

use crate::host::Filter;
use crate::problems::{sanitize, user_name};
use crate::servers::{bad, internal, lock};
use crate::App;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use trm_remote::protocol::ApiError;

const MAX_LOG: u64 = 1_000_000;

/// Eine Zeile ins Protokoll. Ab 1 MB beginnt eine neue Datei, die alte bleibt als `<name>.1.log`. Protokollieren darf nie stören.
pub fn write_log(dir: &Path, file: &str, level: &str, msg: &str) {
    let path = dir.join(format!("{file}.log"));
    if path.metadata().is_ok_and(|m| m.len() > MAX_LOG) {
        let _ = fs::rename(&path, dir.join(format!("{file}.1.log")));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let _ = writeln!(f, "{t} {level} {}", msg.replace('\n', "\n    "));
    }
}

fn crash_file(data: &Path) -> PathBuf {
    data.join("crash-pending.json")
}

/// Hält einen Absturz für den nächsten Start fest (ohne persönliche Angaben).
pub fn record_crash(data: &Path, version: &str, kind: &str, text: &str) {
    let home = trm_platform::DirsInput::from_env().home;
    let text: String = sanitize(text, home.as_deref(), &user_name()).chars().take(12_000).collect();
    let r = json!({ "when": chrono::Utc::now().to_rfc3339(), "version": version,
        "platform": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH), "kind": kind, "text": text });
    let _ = fs::write(crash_file(data), r.to_string());
}

fn filters(a: &Value) -> Vec<Filter> {
    let list = a["filters"].as_array().into_iter().flatten();
    list.map(|f| Filter {
        name: f["name"].as_str().unwrap_or("Dateien").into(),
        extensions: f["extensions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect(),
    })
    .collect()
}

impl App {
    pub fn warn(&self, msg: &str) {
        write_log(&self.dirs.logs, "main", "WARN", msg);
    }

    /// Ein Bereich der Einstellungen, z. B. `security`.
    pub fn setting(&self, key: &str) -> Value {
        lock(&self.settings).get()[key].clone()
    }

    /// Nach jeder Änderung: Oberfläche und alle Dienste erfahren davon.
    pub(crate) fn settings_changed(&self, new: Value) -> Value {
        self.servers.emit("settings.changed", new.clone());
        self.sync_playit();
        self.remote_sync();
        self.sftp_sync();
        self.discord_sync();
        self.share_sync();
        new
    }

    fn settings_cmd(&self, what: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        // Ohne vollen Pfad landete die Datei irgendwo im Arbeitsordner des Programms.
        let path = || {
            a.as_str()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .ok_or_else(|| bad("Es fehlt der vollständige Dateipfad."))
        };
        let r = match what {
            "get" => return Some(Ok(lock(&self.settings).get())),
            // Schlüssel liegen nie in den Einstellungen; alles zu Gerät und Kopplung bleibt hier.
            "export" => {
                return Some(path().and_then(|p| {
                    let mut s = lock(&self.settings).get();
                    if let Some(o) = s.as_object_mut() {
                        o.remove("remote");
                    }
                    let t = serde_json::to_vec_pretty(&json!({ "trmcraft": 1, "settings": s })).map_err(internal)?;
                    fs::write(p, t).map(|()| Value::Null).map_err(internal)
                }))
            }
            "update" => lock(&self.settings).update(a),
            "reset" => serde_json::from_value::<Vec<String>>(a.clone())
                .map_err(|_| bad("Erwartet eine Liste von Bereichen."))
                .and_then(|mut k| {
                    k.retain(|k| k != "onboardingDone" && k != "remote");
                    lock(&self.settings).reset(&k)
                }),
            "import" => path().and_then(|p| {
                let not = || bad("Das ist keine TRM-Craft-Einstellungsdatei.");
                let t = fs::read_to_string(p).map_err(|_| not())?;
                let mut v: Value = serde_json::from_str(&t).map_err(|_| not())?;
                if v["trmcraft"] != 1 || !v["settings"].is_object() {
                    return Err(not());
                }
                let mut s = v["settings"].take();
                if let Some(o) = s.as_object_mut() {
                    o.remove("remote");
                }
                lock(&self.settings).import(&s)
            }),
            _ => return None,
        };
        Some(r.map(|v| self.settings_changed(v)))
    }

    pub(crate) fn system_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        if let Some(w) = c.strip_prefix("settings.") {
            return self.settings_cmd(w, a);
        }
        let shown = |p: Option<PathBuf>| Ok(p.map_or(Value::Null, |p| p.to_string_lossy().into()));
        let unit = |r: Result<(), String>| r.map(|()| Value::Null).map_err(internal);
        Some(match c {
            "app.info" => Ok(json!({
                "name": "TRM-Craft", "version": self.version, "platform": self.dirs.os.folder(),
                "dataDir": self.dirs.data.to_string_lossy(), "isPackaged": self.packaged, "userName": user_name(),
            })),
            "app.crash.get" => {
                let t = fs::read_to_string(crash_file(&self.dirs.data)).unwrap_or_default();
                Ok(serde_json::from_str::<Value>(&t)
                    .ok()
                    .filter(|v| v["text"].is_string())
                    .unwrap_or(Value::Null))
            }
            "app.crash.clear" => {
                let _ = fs::remove_file(crash_file(&self.dirs.data));
                Ok(Value::Null)
            }
            "app.clipboard" => {
                let t: String = a["text"].as_str().unwrap_or("").chars().take(200_000).collect();
                unit(self.host.copy(&t))
            }
            "app.log" => {
                let level = match a["level"].as_str() {
                    Some("error") => "ERROR",
                    Some("warn") => "WARN",
                    _ => "INFO",
                };
                let m: String = a["msg"].as_str().unwrap_or("").chars().take(4000).collect();
                write_log(&self.dirs.logs, "renderer", level, &m);
                Ok(Value::Null)
            }
            "app.openLogs" => unit(self.host.open_folder(&self.dirs.logs)),
            "app.relaunch" => {
                self.host.relaunch();
                Ok(Value::Null)
            }
            "debug.report" => Ok(self.debug_report()),
            "shell.openExternal" => match a.as_str().filter(|u| u.starts_with("https://") && !u.contains(char::is_whitespace)) {
                Some(u) => unit(self.host.open_url(u)),
                None => Err(bad("Nur https-Links erlaubt.")),
            },
            "dialog.open" => shown(self.host.pick_file(&filters(a))),
            "dialog.folder" => shown(self.host.pick_folder()),
            "dialog.save" => {
                let name = a["defaultName"].as_str().unwrap_or("trm-craft.zip");
                let ext = name.rsplit_once('.').map_or("zip", |x| x.1);
                let f = Filter {
                    name: ext.to_uppercase(),
                    extensions: vec![ext.into()],
                };
                shown(self.host.save_file(name, &[f]))
            }
            "system.memory" => {
                let (total, free) = crate::problems::memory();
                Ok(json!({ "totalMb": total, "freeMb": free }))
            }
            "system.info" => {
                Ok(json!({ "os": self.dirs.os.folder(), "arch": std::env::consts::ARCH, "dataDir": self.dirs.data.to_string_lossy() }))
            }
            _ => return None,
        })
    }

    fn debug_report(&self) -> Value {
        let pid = sysinfo::Pid::from_u32(std::process::id());
        let mut s = sysinfo::System::new();
        s.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let mem = s.process(pid).map_or(0, |p| p.memory() / 1_048_576);
        let list: Vec<Value> = self
            .servers
            .list()
            .iter()
            .map(|v| json!({ "name": v["name"], "status": v["status"], "players": v["players"].as_array().map_or(0, Vec::len) }))
            .collect();
        json!({ "version": self.version, "platform": sysinfo::System::long_os_version(), "arch": std::env::consts::ARCH,
            "hardwareAcceleration": self.setting("hardwareAcceleration"), "events": *lock(&self.event_counts),
            "processes": [{ "type": "TRM-Craft", "memMb": mem }], "servers": list })
    }
}
