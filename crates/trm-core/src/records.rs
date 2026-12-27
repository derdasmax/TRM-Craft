//! Server-Datensätze: dasselbe Dateiformat (`servers.json`) wie die Electron-Version, verlustfrei gelesen und geschrieben.
//! Unbekannte Felder bleiben erhalten, damit eine neuere oder ältere Version nichts wegwirft.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

pub const LOADERS: [&str; 14] = [
    "bedrock",
    "pocketmine",
    "paper",
    "purpur",
    "folia",
    "spigot",
    "vanilla",
    "fabric",
    "quilt",
    "forge",
    "neoforge",
    "velocity",
    "waterfall",
    "bungeecord",
];

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("Die Datei konnte nicht gelesen oder geschrieben werden: {0}")]
    Io(#[from] std::io::Error),
    #[error("servers.json ist kein gültiges JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Server „{id}“: {problem}")]
    Invalid { id: String, problem: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Launch {
    Jar {
        jar: String,
    },
    Args {
        #[serde(rename = "argsFile")]
        args_file: String,
    },
    Exe {
        exe: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartStart {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_idle", rename = "idleMinutes")]
    pub idle_minutes: u32,
}
fn default_idle() -> u32 {
    15
}

impl Default for SmartStart {
    fn default() -> Self {
        SmartStart {
            enabled: false,
            idle_minutes: default_idle(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerRecord {
    pub id: String,
    pub name: String,
    #[serde(default = "default_edition")]
    pub edition: String,
    pub loader: String,
    #[serde(rename = "mcVersion")]
    pub mc_version: String,
    pub port: u16,
    #[serde(rename = "ramMb")]
    pub ram_mb: u32,
    #[serde(default = "default_launch")]
    pub launch: Launch,
    #[serde(default, rename = "smartStart")]
    pub smart_start: SmartStart,
    #[serde(default = "yes", rename = "autoRestart")]
    pub auto_restart: bool,
    #[serde(default)]
    pub autostart: bool,
    /// Alles, was diese Version (noch) nicht kennt: bleibt unverändert erhalten.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn default_launch() -> Launch {
    Launch::Jar { jar: "server.jar".into() }
}
fn default_edition() -> String {
    "java".into()
}
fn yes() -> bool {
    true
}

impl ServerRecord {
    /// Prüft denselben Rahmen wie das Zod-Schema der Electron-Version.
    pub fn validate(&self) -> Result<(), RecordError> {
        let bad = |problem: &str| {
            Err(RecordError::Invalid {
                id: self.id.clone(),
                problem: problem.into(),
            })
        };
        let id_ok =
            !self.id.is_empty() && self.id.len() <= 64 && self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !id_ok {
            return bad("Die ID enthält ungültige Zeichen.");
        }
        let n = self.name.trim().chars().count();
        if n == 0 || n > 40 {
            return bad("Der Name muss 1 bis 40 Zeichen haben.");
        }
        if !LOADERS.contains(&self.loader.as_str()) {
            return bad("Unbekannte Server-Software.");
        }
        if self.port < 1024 {
            return bad("Der Port muss zwischen 1024 und 65535 liegen.");
        }
        if !(512..=131_072).contains(&self.ram_mb) {
            return bad("RAM muss zwischen 512 MB und 128 GB liegen.");
        }
        if self.edition != "java" && self.edition != "bedrock" {
            return bad("Edition muss java oder bedrock sein.");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ServerFile {
    #[serde(default)]
    pub servers: Vec<ServerRecord>,
    #[serde(default)]
    pub resume: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ServerFile {
    pub fn parse(text: &str) -> Result<ServerFile, RecordError> {
        let f: ServerFile = serde_json::from_str(text)?;
        for s in &f.servers {
            s.validate()?;
        }
        Ok(f)
    }

    /// Liest so viel wie möglich: Ein einzelner ungültiger Eintrag darf die übrigen Server nicht verschwinden lassen.
    /// Nicht lesbare Einträge bleiben unter `unreadable` in der Datei erhalten. Liefert auch ihre Anzahl.
    pub fn parse_lenient(text: &str) -> Result<(ServerFile, usize), RecordError> {
        let mut v: Value = serde_json::from_str(text)?;
        let list = match v.get_mut("servers").map(Value::take) {
            Some(Value::Array(a)) => a,
            _ => vec![],
        };
        if let Some(o) = v.as_object_mut() {
            o.remove("servers");
        }
        let mut f: ServerFile = serde_json::from_value(v)?;
        let mut broken = Vec::new();
        for raw in list {
            match serde_json::from_value::<ServerRecord>(raw.clone()) {
                Ok(r) if r.validate().is_ok() => f.servers.push(r),
                _ => broken.push(raw),
            }
        }
        let n = broken.len();
        if n > 0 {
            match f.extra.get_mut("unreadable") {
                Some(Value::Array(a)) => a.extend(broken),
                _ => {
                    f.extra.insert("unreadable".into(), Value::Array(broken));
                }
            }
        }
        Ok((f, n))
    }

    pub fn read(path: &Path) -> Result<ServerFile, RecordError> {
        match std::fs::read_to_string(path) {
            Ok(t) => ServerFile::parse(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ServerFile::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomar schreiben: erst in eine Nebendatei, dann umbenennen. Ein Absturz mittendrin zerstört die Datei nie.
    pub fn write(&self, path: &Path) -> Result<(), RecordError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"servers":[{"id":"survival-3f2a","name":"Survival","edition":"java","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"jvmPreset":"aikar","javaMajor":21,"launch":{"type":"jar","jar":"server.jar"},"crossplay":false,"backup":{"keep":10},"notify":{"desktop":true,"discord":false,"joins":false},"limits":{"priority":"normal"},"autoRestart":true,"autostart":false,"eulaAcceptedAt":"2026-01-01T00:00:00.000Z","createdAt":"2026-01-01T00:00:00.000Z"}],"resume":["survival-3f2a"]}"#;

    #[test]
    fn reads_the_electron_format_and_keeps_unknown_fields() {
        let f = ServerFile::parse(SAMPLE).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(f.servers.len(), 1);
        let s = &f.servers[0];
        assert_eq!((s.port, s.ram_mb, s.loader.as_str()), (25565, 2048, "paper"));
        assert_eq!(
            s.smart_start,
            SmartStart {
                enabled: false,
                idle_minutes: 15
            }
        );
        assert!(s.extra.contains_key("jvmPreset") && s.extra.contains_key("eulaAcceptedAt"));
        // Rundreise ohne Verlust:
        let again: Value = serde_json::from_str(&serde_json::to_string(&f).unwrap_or_default()).unwrap_or(Value::Null);
        let orig: Value = serde_json::from_str(SAMPLE).unwrap_or(Value::Null);
        assert_eq!(again["servers"][0]["jvmPreset"], orig["servers"][0]["jvmPreset"]);
        assert_eq!(again["servers"][0]["backup"], orig["servers"][0]["backup"]);
        assert_eq!(again["resume"], orig["resume"]);
    }

    #[test]
    fn launch_variants() {
        let a: Launch = serde_json::from_str(r#"{"type":"args","argsFile":"libraries/x/win_args.txt"}"#).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            a,
            Launch::Args {
                args_file: "libraries/x/win_args.txt".into()
            }
        );
        let e: Launch = serde_json::from_str(r#"{"type":"exe","exe":"bedrock_server"}"#).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            e,
            Launch::Exe {
                exe: "bedrock_server".into()
            }
        );
    }

    #[test]
    fn rejects_invalid_records_with_a_clear_message() {
        let bad = SAMPLE.replace("\"port\":25565", "\"port\":80");
        let e = ServerFile::parse(&bad).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("Port"), "{e}");
        let bad = SAMPLE.replace("\"loader\":\"paper\"", "\"loader\":\"nope\"");
        assert!(ServerFile::parse(&bad).is_err());
        let bad = SAMPLE.replace("survival-3f2a\",\"name", "../evil\",\"name");
        assert!(ServerFile::parse(&bad).is_err());
    }

    #[test]
    fn missing_file_is_an_empty_list_and_write_is_atomic() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let p = d.path().join("sub").join("servers.json");
        assert!(ServerFile::read(&p).unwrap_or_else(|e| panic!("{e}")).servers.is_empty());
        let f = ServerFile::parse(SAMPLE).unwrap_or_else(|e| panic!("{e}"));
        f.write(&p).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ServerFile::read(&p).unwrap_or_else(|e| panic!("{e}")), f);
        assert!(!p.with_extension("json.tmp").exists());
    }
}
