//! Prüfung der Angaben aus dem Assistenten „Neuer Server“ (gleiche Regeln wie das Zod-Schema der Electron-Version).

use crate::servers::{bad, internal};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use trm_core::records::{Launch, ServerRecord};
use trm_loaders::info::{self, LoaderInfo};
use trm_loaders::safe_segment;
use trm_remote::protocol::ApiError;

pub struct CreateInput {
    pub name: String,
    pub info: &'static LoaderInfo,
    pub version: String,
    pub loader_version: Option<String>,
    pub ram_mb: u32,
    pub port: Option<u16>,
    pub crossplay: bool,
    pub world_zip: Option<PathBuf>,
    props: Vec<(String, String)>,
}

fn text<'a>(i: &'a Value, k: &str) -> Option<&'a str> {
    i.get(k).and_then(Value::as_str)
}

pub fn name(i: &Value) -> Result<String, ApiError> {
    let n = text(i, "name").map(str::trim).unwrap_or("");
    if n.is_empty() || n.chars().count() > 40 {
        return Err(bad("Der Name muss 1 bis 40 Zeichen haben."));
    }
    Ok(n.to_string())
}

pub fn ram(i: &Value) -> Result<u32, ApiError> {
    i.get("ramMb")
        .and_then(Value::as_u64)
        .filter(|r| (512..=131_072).contains(r))
        .and_then(|r| u32::try_from(r).ok())
        .ok_or_else(|| bad("RAM muss zwischen 512 MB und 128 GB liegen."))
}

pub fn eula(i: &Value) -> Result<(), ApiError> {
    if i.get("acceptEula") == Some(&Value::Bool(true)) {
        Ok(())
    } else {
        Err(bad("Die Minecraft-EULA muss aktiv akzeptiert werden."))
    }
}

pub fn loader(i: &Value) -> Result<&'static LoaderInfo, ApiError> {
    text(i, "loader")
        .and_then(info::get)
        .ok_or_else(|| bad("Unbekannte Server-Software."))
}

pub fn version(i: &Value) -> Result<String, ApiError> {
    text(i, "mcVersion")
        .filter(|v| safe_segment(v))
        .map(str::to_string)
        .ok_or_else(|| bad("Ungültige Minecraft-Version."))
}

impl CreateInput {
    pub fn parse(i: &Value) -> Result<CreateInput, ApiError> {
        let name = name(i)?;
        eula(i)?;
        let info = loader(i)?;
        let version = version(i)?;
        let loader_version = match i.get("loaderVersion") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|v| safe_segment(v))
                    .ok_or_else(|| bad("Ungültige Loader-Version."))?
                    .to_string(),
            ),
        };
        let ram_mb = ram(i)?;
        let port = match i.get("port") {
            None | Some(Value::Null) => None,
            Some(p) => Some(
                p.as_u64()
                    .filter(|p| (1024..=65535).contains(p))
                    .and_then(|p| u16::try_from(p).ok())
                    .ok_or_else(|| bad("Der Port muss zwischen 1024 und 65535 liegen."))?,
            ),
        };
        let mut props = Vec::new();
        for (key, prop, max) in [("motd", "motd", 200), ("seed", "level-seed", 100)] {
            let Some(t) = text(i, key).filter(|t| !t.is_empty()) else {
                continue;
            };
            if t.chars().count() > max {
                return Err(bad("Die Beschreibung (200 Zeichen) oder der Seed (100 Zeichen) ist zu lang."));
            }
            let clean = t.replace(['\r', '\n'], " ");
            if key == "motd" && info.id == "bedrock" {
                // Ein Semikolon trennt bei Bedrock Felder in der Serverliste.
                props.push(("server-name".to_string(), clean.replace(';', " ")));
            } else {
                props.push((prop.to_string(), clean));
            }
        }
        let choices: [(&str, &[&str]); 2] = [
            ("gamemode", &["survival", "creative", "adventure"]),
            ("difficulty", &["peaceful", "easy", "normal", "hard"]),
        ];
        for (k, allowed) in choices {
            if let Some(v) = text(i, k) {
                if !allowed.contains(&v) {
                    return Err(bad(format!("Ungültiger Wert für {k}.")));
                }
                let v = if info.id == "pocketmine" && k == "difficulty" {
                    crate::properties::pocketmine_difficulty(v, true)
                } else {
                    v.into()
                };
                props.push((k.into(), v));
            }
        }
        if let Some(m) = i.get("maxPlayers").and_then(Value::as_u64) {
            if !(1..=1000).contains(&m) {
                return Err(bad("Die Spielerzahl muss zwischen 1 und 1000 liegen."));
            }
            props.push(("max-players".into(), m.to_string()));
        }
        Ok(CreateInput {
            name,
            info,
            version,
            loader_version,
            ram_mb,
            port,
            crossplay: i.get("crossplay") == Some(&Value::Bool(true)),
            world_zip: text(i, "worldZip").filter(|w| !w.is_empty()).map(PathBuf::from),
            props,
        })
    }

    pub fn world_name(&self) -> &'static str {
        if self.info.id == "bedrock" {
            "Bedrock level"
        } else {
            "world"
        }
    }

    pub fn properties(&self, port: u16) -> Vec<(String, String)> {
        let mut p = vec![("server-port".to_string(), port.to_string())];
        if self.info.bedrock {
            p.push(("server-portv6".into(), port.saturating_add(1).to_string()));
        }
        if self.info.id == "pocketmine" {
            p.push(("level-name".into(), self.world_name().into()));
        }
        p.extend(self.props.iter().cloned());
        p
    }
}

pub fn write_eula(dir: &Path, when: &str) -> Result<(), ApiError> {
    fs::write(
        dir.join("eula.txt"),
        format!("# Vom Nutzer in TRM-Craft akzeptiert am {when}\n# https://aka.ms/MinecraftEULA\neula=true\n"),
    )
    .map_err(internal)
}

/// Datensatz mit den Standardwerten; `extra` ergänzt oder überschreibt sie.
#[allow(clippy::too_many_arguments)]
pub fn new_record(
    id: &str,
    name: &str,
    info: &LoaderInfo,
    version: &str,
    port: u16,
    ram_mb: u32,
    launch: Launch,
    extra: Map<String, Value>,
) -> ServerRecord {
    let mut all = Map::new();
    all.insert("backup".into(), json!({ "keep": 10 }));
    all.insert("notify".into(), json!({ "desktop": true, "discord": false, "joins": false }));
    all.insert("limits".into(), json!({ "priority": "normal" }));
    all.extend(extra);
    ServerRecord {
        id: id.into(),
        name: name.into(),
        edition: if info.bedrock { "bedrock" } else { "java" }.into(),
        loader: info.id.into(),
        mc_version: version.into(),
        port,
        ram_mb,
        launch,
        smart_start: Default::default(),
        auto_restart: true,
        autostart: false,
        extra: all,
    }
}
