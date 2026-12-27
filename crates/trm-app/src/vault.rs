//! Geheimnisse (API-Keys, Webhooks, Tokens): im Schlüsselbund des Systems (Windows-Anmeldeinformationen, KWallet/GNOME-Schlüsselbund).

use crate::servers::{bad, internal, lock};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use trm_remote::protocol::ApiError;

pub trait Vault: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}

const SERVICE: &str = "TRM-Craft";

/// Schlüsselbund mit Zwischenspeicher. Fehlt unter Linux ein Schlüsselbund-Dienst, liegt der Wert in einer Datei,
/// die nur dieses Benutzerkonto lesen darf (so wie SSH-Schlüssel).
pub struct SystemVault {
    fallback: PathBuf,
    cache: Mutex<HashMap<String, Option<String>>>,
}

impl SystemVault {
    pub fn new(fallback: PathBuf) -> SystemVault {
        SystemVault {
            fallback,
            cache: Mutex::default(),
        }
    }

    fn file(&self) -> Map<String, Value> {
        std::fs::read_to_string(&self.fallback)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_file(&self, m: &Map<String, Value>) -> Result<(), String> {
        if m.is_empty() {
            let _ = std::fs::remove_file(&self.fallback);
            return Ok(());
        }
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        // Die Rechte gelten schon beim Anlegen; dazwischen kann niemand mitlesen.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let tmp = self.fallback.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = o.open(&tmp).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut f, Value::Object(m.clone()).to_string().as_bytes()).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, &self.fallback).map_err(|e| e.to_string())
    }
}

impl Vault for SystemVault {
    fn get(&self, name: &str) -> Option<String> {
        if let Some(v) = lock(&self.cache).get(name) {
            return v.clone();
        }
        let ring = keyring::Entry::new(SERVICE, name).and_then(|e| e.get_password());
        // Nur eine eindeutige Antwort merken: Ein noch gesperrter Schlüsselbund kann gleich offen sein.
        let sure = matches!(ring, Ok(_) | Err(keyring::Error::NoEntry));
        let v = ring.ok().or_else(|| self.file().get(name)?.as_str().map(str::to_string));
        if sure || v.is_some() {
            lock(&self.cache).insert(name.into(), v.clone());
        }
        v
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        let ring = keyring::Entry::new(SERVICE, name).and_then(|e| e.set_password(value));
        let mut m = self.file();
        match ring {
            Ok(()) => {
                if m.remove(name).is_some() {
                    self.write_file(&m)?;
                }
            }
            Err(e) if cfg!(windows) => return Err(format!("Der Schlüsselspeicher von Windows ist nicht verfügbar: {e}")),
            Err(_) => {
                m.insert(name.into(), value.into());
                self.write_file(&m)?;
            }
        }
        lock(&self.cache).insert(name.into(), Some(value.into()));
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let ring = keyring::Entry::new(SERVICE, name).and_then(|e| e.delete_credential());
        let mut m = self.file();
        if m.remove(name).is_some() {
            self.write_file(&m)?;
        }
        lock(&self.cache).insert(name.into(), None);
        match ring {
            Ok(()) | Err(keyring::Error::NoEntry | keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_)) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Nur im Speicher (Tests).
#[derive(Default)]
pub struct MemVault(Mutex<HashMap<String, String>>);
impl Vault for MemVault {
    fn get(&self, name: &str) -> Option<String> {
        lock(&self.0).get(name).cloned()
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        lock(&self.0).insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        lock(&self.0).remove(name);
        Ok(())
    }
}

/// Namen, die die Oberfläche setzen darf. Gelesen werden können Geheimnisse von dort nie.
fn known(name: &str) -> bool {
    ["curseforge", "cloudflare", "anthropic"].contains(&name)
        || name.strip_prefix("discord:").is_some_and(|id| {
            (1..=40).contains(&id.len())
                && !id.starts_with('-')
                && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

pub(crate) fn command(v: &dyn Vault, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
    let what = c.strip_prefix("secrets.")?;
    let name = a.as_str().or_else(|| a["name"].as_str()).unwrap_or("");
    if what != "has" && !known(name) {
        return Some(Err(bad("Unbekanntes Geheimnis.")));
    }
    Some(match what {
        "has" => Ok((known(name) && v.get(name).is_some()).into()),
        "delete" => v.delete(name).map(|()| Value::Null).map_err(internal),
        "set" => match a["value"].as_str().map(str::trim).filter(|x| !x.is_empty() && x.len() <= 1000) {
            Some(x) if name.starts_with("discord:") && !crate::notify::is_webhook(x) => {
                Err(bad("Das ist keine gültige Discord-Webhook-URL."))
            }
            Some(x) => v.set(name, x).map(|()| Value::Null).map_err(internal),
            None => Err(bad("Der Wert ist leer oder zu lang.")),
        },
        _ => return None,
    })
}
