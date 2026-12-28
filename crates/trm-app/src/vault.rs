//! Geheimnisse (API-Keys, Webhooks, Tokens): im Schlüsselbund des Systems (Windows-Anmeldeinformationen, KWallet/GNOME-Schlüsselbund).

use crate::servers::{bad, internal, lock};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use trm_remote::protocol::ApiError;

pub trait Vault: Send + Sync {
    fn get(&self, name: &str) -> Option<String>;
    /// Wie `get`, meldet aber einen gesperrten Schlüsselbund. Nötig, bevor ein fehlender Wert durch einen neuen ersetzt wird.
    fn look(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.get(name))
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}

const SERVICE: &str = "TRM-Craft";

const LOCKED: &str = "Der Schlüsselbund ist gesperrt. Entsperre ihn und versuche es noch einmal.";

/// Der Schlüsselbund des Systems; in Tests eine Attrappe.
trait Ring: Send + Sync {
    fn get(&self, name: &str) -> keyring::Result<String>;
    fn set(&self, name: &str, value: &str) -> keyring::Result<()>;
    fn delete(&self, name: &str) -> keyring::Result<()>;
}

struct System;

impl Ring for System {
    fn get(&self, name: &str) -> keyring::Result<String> {
        keyring::Entry::new(SERVICE, name)?.get_password()
    }
    fn set(&self, name: &str, value: &str) -> keyring::Result<()> {
        keyring::Entry::new(SERVICE, name)?.set_password(value)
    }
    fn delete(&self, name: &str) -> keyring::Result<()> {
        keyring::Entry::new(SERVICE, name)?.delete_credential()
    }
}

/// Der Dienst läuft, gibt aber nichts heraus. Fehlt er ganz, meldet keyring dagegen `PlatformFailure`.
fn locked(e: &keyring::Error) -> bool {
    matches!(e, keyring::Error::NoStorageAccess(_))
}

/// Schlüsselbund mit Zwischenspeicher. Fehlt unter Linux ein Schlüsselbund-Dienst, liegt der Wert in einer Datei,
/// die nur dieses Benutzerkonto lesen darf (so wie SSH-Schlüssel).
pub struct SystemVault {
    ring: Box<dyn Ring>,
    fallback: PathBuf,
    cache: Mutex<HashMap<String, Option<String>>>,
}

impl SystemVault {
    pub fn new(fallback: PathBuf) -> SystemVault {
        SystemVault {
            ring: Box::new(System),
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
        let tmp = self.fallback.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = trm_platform::files::private().open(&tmp).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut f, Value::Object(m.clone()).to_string().as_bytes()).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, &self.fallback).map_err(|e| e.to_string())
    }
}

impl Vault for SystemVault {
    fn get(&self, name: &str) -> Option<String> {
        self.look(name).unwrap_or(None)
    }

    fn look(&self, name: &str) -> Result<Option<String>, String> {
        if let Some(v) = lock(&self.cache).get(name) {
            return Ok(v.clone());
        }
        // Was in der Datei steht, ist immer neuer: Klappt das Speichern im Schlüsselbund, verschwindet es dort.
        if let Some(v) = self.file().get(name).and_then(Value::as_str) {
            lock(&self.cache).insert(name.into(), Some(v.into()));
            return Ok(Some(v.into()));
        }
        // Nur eine eindeutige Antwort merken: Ein noch gesperrter Schlüsselbund kann gleich offen sein.
        let v = match self.ring.get(name) {
            Ok(v) => Some(v),
            Err(keyring::Error::NoEntry) => None,
            Err(e) if locked(&e) => return Err(LOCKED.into()),
            Err(_) => return Ok(None),
        };
        lock(&self.cache).insert(name.into(), v.clone());
        Ok(v)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        let ring = self.ring.set(name, value);
        let mut m = self.file();
        match ring {
            Ok(()) => {
                if m.remove(name).is_some() {
                    self.write_file(&m)?;
                }
            }
            Err(e) if trm_platform::WINDOWS => return Err(format!("Der Schlüsselspeicher von Windows ist nicht verfügbar: {e}")),
            Err(_) => {
                m.insert(name.into(), value.into());
                self.write_file(&m)?;
            }
        }
        lock(&self.cache).insert(name.into(), Some(value.into()));
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let ring = self.ring.delete(name);
        let mut m = self.file();
        if m.remove(name).is_some() {
            self.write_file(&m)?;
        }
        // Im gesperrten Schlüsselbund kann der Wert noch liegen und käme nach dem Entsperren zurück. Das muss der Nutzer wissen.
        if ring.as_ref().is_err_and(locked) {
            lock(&self.cache).remove(name);
            return Err(LOCKED.into());
        }
        lock(&self.cache).insert(name.into(), None);
        match ring {
            Ok(()) | Err(keyring::Error::NoEntry | keyring::Error::PlatformFailure(_)) => Ok(()),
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
    ["curseforge", "cloudflare", "anthropic", "discord-bot", "offsite-access"].contains(&name)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    const OPEN: u8 = 0;
    const SHUT: u8 = 1;
    const MISSING: u8 = 2;

    /// Ein Schlüsselbund, der offen, gesperrt oder gar nicht installiert ist.
    #[derive(Clone, Default)]
    struct Fake(Arc<AtomicU8>, Arc<Mutex<HashMap<String, String>>>);

    impl Fake {
        fn ready(&self) -> keyring::Result<std::sync::MutexGuard<'_, HashMap<String, String>>> {
            match self.0.load(Ordering::SeqCst) {
                SHUT => Err(keyring::Error::NoStorageAccess("gesperrt".into())),
                MISSING => Err(keyring::Error::PlatformFailure("kein Dienst".into())),
                _ => Ok(lock(&self.1)),
            }
        }
    }

    impl Ring for Fake {
        fn get(&self, name: &str) -> keyring::Result<String> {
            self.ready()?.get(name).cloned().ok_or(keyring::Error::NoEntry)
        }
        fn set(&self, name: &str, value: &str) -> keyring::Result<()> {
            self.ready()?.insert(name.into(), value.into());
            Ok(())
        }
        fn delete(&self, name: &str) -> keyring::Result<()> {
            self.ready()?.remove(name).map(drop).ok_or(keyring::Error::NoEntry)
        }
    }

    fn vault(f: &Fake, d: &tempfile::TempDir) -> SystemVault {
        SystemVault {
            ring: Box::new(f.clone()),
            ..SystemVault::new(d.path().join("vault.json"))
        }
    }

    #[test]
    fn a_locked_ring_is_not_an_empty_one() {
        let (d, f) = (tempfile::tempdir().unwrap(), Fake::default());
        vault(&f, &d).set("key", "alt").unwrap();
        f.0.store(SHUT, Ordering::SeqCst);
        let v = vault(&f, &d);
        assert!(v.look("key").unwrap_err().contains("gesperrt"));
        assert_eq!(v.get("key"), None);
        // Der Wert liegt noch im Schlüsselbund: Löschen darf keinen Erfolg melden.
        assert!(v.delete("key").is_err());
        f.0.store(OPEN, Ordering::SeqCst);
        assert_eq!(v.look("key").unwrap().as_deref(), Some("alt"));
        v.delete("key").unwrap();
        assert_eq!(vault(&f, &d).look("key"), Ok(None));
    }

    #[test]
    #[cfg(not(windows))]
    fn a_value_saved_while_locked_wins_over_the_old_one() {
        let (d, f) = (tempfile::tempdir().unwrap(), Fake::default());
        vault(&f, &d).set("key", "alt").unwrap();
        f.0.store(SHUT, Ordering::SeqCst);
        vault(&f, &d).set("key", "neu").unwrap();
        f.0.store(OPEN, Ordering::SeqCst);
        assert_eq!(vault(&f, &d).get("key").as_deref(), Some("neu"));
        // Wieder im Schlüsselbund gespeichert, verschwindet die Datei.
        vault(&f, &d).set("key", "neuer").unwrap();
        assert!(!d.path().join("vault.json").exists());
        assert_eq!(vault(&f, &d).get("key").as_deref(), Some("neuer"));
    }

    #[test]
    #[cfg(not(windows))]
    fn without_a_ring_the_file_is_enough() {
        let (d, f) = (tempfile::tempdir().unwrap(), Fake::default());
        f.0.store(MISSING, Ordering::SeqCst);
        let v = vault(&f, &d);
        assert_eq!(v.look("key"), Ok(None));
        v.set("key", "wert").unwrap();
        assert_eq!(vault(&f, &d).look("key").unwrap().as_deref(), Some("wert"));
        v.delete("key").unwrap();
        assert_eq!(vault(&f, &d).look("key"), Ok(None));
    }
}
