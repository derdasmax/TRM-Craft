//! Gekoppelte Geräte, kurzlebige Browser-Sitzungen und Kopplungscodes.

use crate::guard::Role;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn sha_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Zufall vom Betriebssystem. Ohne ihn gibt es weder Token noch Code.
fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| format!("Kein sicherer Zufall verfügbar: {e}"))?;
    Ok(b)
}

fn token<const N: usize>(prefix: &str) -> Result<String, String> {
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random::<N>()?);
    Ok(format!("{prefix}{b}"))
}

fn clean(name: &str, fallback: &str) -> String {
    let s: String = name.trim().chars().take(80).collect();
    if s.is_empty() {
        fallback.into()
    } else {
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Perms {
    pub upload: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    token_hash: String,
    pub role: Role,
    pub perms: Perms,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub last_seen: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub site: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    devices: Vec<Device>,
}

/// Das Geräte-Token wird nur einmal herausgegeben; gespeichert wird allein sein Hash. Eine gestohlene Datei verrät kein Token.
pub struct Devices {
    file: PathBuf,
    all: Saved,
}

impl Devices {
    pub fn open(file: PathBuf) -> Devices {
        let all = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Devices { file, all }
    }

    fn save(&self) -> Result<(), String> {
        let tmp = self.file.with_extension("json.tmp");
        let text = serde_json::to_vec_pretty(&self.all).map_err(|e| e.to_string())?;
        let write = || -> std::io::Result<()> {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            std::io::Write::write_all(&mut o.open(&tmp)?, &text)?;
            std::fs::rename(&tmp, &self.file)
        };
        write().map_err(|e| format!("Die Geräteliste konnte nicht gespeichert werden: {e}"))
    }

    pub fn add(&mut self, name: &str, perms: Perms, role: Role, site: Option<&str>, now: u64) -> Result<(Device, String), String> {
        let token = token::<32>("trd_")?;
        let d = Device {
            id: format!("dev_{}", hex::encode(random::<6>()?)),
            name: clean(name, "Webseite"),
            token_hash: sha_hex(&token),
            role: role.min(Role::Admin),
            perms,
            created_at: now,
            last_seen: None,
            site: site.map(str::to_string),
        };
        self.all.devices.push(d.clone());
        self.save()?;
        Ok((d, token))
    }

    pub fn verify(&mut self, token: &str, now: u64) -> Option<Device> {
        if !token.starts_with("trd_") {
            return None;
        }
        let h = sha_hex(token);
        let d = self.all.devices.iter_mut().find(|d| d.token_hash == h)?;
        // Nicht bei jeder Anfrage auf die Festplatte schreiben.
        let old = d.last_seen.is_none_or(|t| now.saturating_sub(t) > 600_000);
        d.last_seen = Some(now);
        let d = d.clone();
        if old {
            let _ = self.save();
        }
        Some(d)
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        self.all.devices.iter().find(|d| d.id == id).map(|d| d.name.as_str())
    }

    pub fn count(&self) -> usize {
        self.all.devices.len()
    }

    pub fn revoke(&mut self, id: &str) -> Result<bool, String> {
        let n = self.count();
        self.all.devices.retain(|d| d.id != id);
        let gone = self.count() != n;
        if gone {
            self.save()?;
        }
        Ok(gone)
    }

    pub fn list(&self, sessions: impl Fn(&str) -> usize) -> Vec<Value> {
        let one = |d: &Device| {
            let mut v = json!({ "id": d.id, "name": d.name, "role": d.role, "canUpload": d.perms.upload, "createdAt": d.created_at, "sessions": sessions(&d.id) });
            if let Some(t) = d.last_seen {
                v["lastSeen"] = t.into();
            }
            v
        };
        self.all.devices.iter().map(one).collect()
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub user: String,
    pub role: Role,
    pub device_id: String,
    pub perms: Perms,
    pub since: u64,
    pub expires_at: u64,
}

/// Nur im Speicher: Ein Neustart der App beendet alle Sitzungen.
#[derive(Default)]
pub struct Sessions(HashMap<String, Session>);

impl Sessions {
    pub fn mint(&mut self, d: &Device, user: &str, asked: Role, cap: Role, ttl_sec: u64, now: u64) -> Result<(String, Session), String> {
        self.purge(now);
        let token = token::<24>("trs_")?;
        let key = sha_hex(&token);
        let s = Session {
            id: key[..12].to_string(),
            user: clean(user, "Unbekannt"),
            // Höchstens die Rolle des Geräts und die lokale Obergrenze.
            role: asked.min(d.role).min(cap),
            device_id: d.id.clone(),
            perms: d.perms,
            since: now,
            expires_at: now + ttl_sec * 1000,
        };
        self.0.insert(key, s.clone());
        Ok((token, s))
    }

    pub fn verify(&self, token: &str, now: u64) -> Option<Session> {
        let s = token.starts_with("trs_").then(|| self.0.get(&sha_hex(token)))??;
        (s.expires_at > now).then(|| s.clone())
    }

    pub fn revoke(&mut self, token: &str) {
        self.0.remove(&sha_hex(token));
    }

    pub fn revoke_device(&mut self, id: &str) {
        self.0.retain(|_, s| s.device_id != id);
    }

    fn purge(&mut self, now: u64) {
        self.0.retain(|_, s| s.expires_at > now);
    }

    pub fn list(&mut self, now: u64) -> Vec<Session> {
        self.purge(now);
        let mut v: Vec<Session> = self.0.values().cloned().collect();
        v.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
        v
    }
}

/// Ohne 0/O/1/I, weil Menschen den Code abtippen.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const PAIR_MS: u64 = 10 * 60_000;

#[derive(Debug, Clone)]
pub struct Offer {
    pub code: String,
    pub expires_at: u64,
    pub perms: Perms,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Attempt {
    Ok(Perms),
    Wrong,
    Limited,
}

/// 8 Zeichen aus 32 (rund 40 Bit), einmalig, 10 Minuten gültig. Nach 10 Fehlversuchen verfällt der Code.
#[derive(Default)]
pub struct Pairing {
    offer: Option<Offer>,
    wrong: u32,
    fails: HashMap<String, Vec<u64>>,
}

impl Pairing {
    pub fn start(&mut self, perms: Perms, now: u64) -> Result<(), String> {
        let raw: String = random::<8>()?.iter().map(|b| char::from(ALPHABET[usize::from(b % 32)])).collect();
        self.offer = Some(Offer {
            code: format!("{}-{}", &raw[..4], &raw[4..]),
            expires_at: now + PAIR_MS,
            perms,
        });
        self.wrong = 0;
        Ok(())
    }

    pub fn current(&mut self, now: u64) -> Option<Offer> {
        if self.offer.as_ref().is_some_and(|o| o.expires_at <= now) {
            self.offer = None;
        }
        self.offer.clone()
    }

    pub fn cancel(&mut self) {
        self.offer = None;
    }

    pub fn attempt(&mut self, code: &str, ip: &str, now: u64) -> Attempt {
        self.fails.retain(|_, v| {
            v.retain(|t| now.saturating_sub(*t) < PAIR_MS);
            !v.is_empty()
        });
        if self.fails.get(ip).is_some_and(|v| v.len() >= 8) {
            return Attempt::Limited;
        }
        let norm: String = code.to_uppercase().chars().filter(char::is_ascii_alphanumeric).collect();
        // Verglichen werden die Hashwerte: Die Antwortzeit verrät so nichts über richtige Zeichen.
        match self.current(now).filter(|o| sha_hex(&norm) == sha_hex(&o.code.replace('-', ""))) {
            Some(o) => {
                self.offer = None;
                self.fails.remove(ip);
                Attempt::Ok(o.perms)
            }
            None => {
                self.fails.entry(ip.to_string()).or_default().push(now);
                self.wrong += 1;
                if self.wrong >= 10 {
                    self.offer = None;
                }
                Attempt::Wrong
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const UP: Perms = Perms { upload: true };

    #[test]
    fn devices_store_only_the_hash() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("devices.json");
        let mut s = Devices::open(f.clone());
        let (dev, token) = s.add("  ", UP, Role::Owner, Some("https://x.de"), 5).unwrap();
        assert_eq!((dev.name.as_str(), dev.role), ("Webseite", Role::Admin));
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(!t.contains(&token) && t.contains("tokenHash"));
        let mut s = Devices::open(f.clone());
        assert_eq!(s.verify(&token, 9).unwrap().id, dev.id);
        assert!(s.verify("trd_falsch", 9).is_none());
        assert_eq!(s.list(|_| 2)[0]["sessions"], 2);
        assert!(s.revoke(&dev.id).unwrap() && !s.revoke(&dev.id).unwrap());
        assert!(Devices::open(f).verify(&token, 9).is_none());
    }

    #[test]
    fn sessions_are_capped_and_expire() {
        let d = tempfile::tempdir().unwrap();
        let (dev, _) = Devices::open(d.path().join("d")).add("a", UP, Role::Moderator, None, 0).unwrap();
        let mut s = Sessions::default();
        let (t, x) = s.mint(&dev, "Max", Role::Owner, Role::Admin, 60, 0).unwrap();
        assert_eq!(x.role, Role::Moderator);
        assert!(s.verify(&t, 59_999).is_some() && s.verify(&t, 60_000).is_none());
        s.revoke_device(&dev.id);
        assert!(s.list(0).is_empty());
    }

    #[test]
    fn pairing_code_works_once_and_locks() {
        let mut p = Pairing::default();
        p.start(UP, 0).unwrap();
        let c = p.current(1).unwrap().code;
        assert_eq!(p.attempt("AAAA-AAAA", "1", 1), Attempt::Wrong);
        assert_eq!(p.attempt(&c.to_lowercase(), "1", 1), Attempt::Ok(UP));
        assert_eq!(p.attempt(&c, "1", 1), Attempt::Wrong);
        for _ in 0..7 {
            p.attempt("x", "1", 1);
        }
        assert_eq!(p.attempt("x", "1", 1), Attempt::Limited);
        assert_eq!(p.attempt("x", "1", PAIR_MS + 2), Attempt::Wrong);
        p.start(UP, 0).unwrap();
        assert!(p.current(PAIR_MS).is_none());
        // Verteilte Fehlversuche entwerten den Code.
        p.start(UP, 0).unwrap();
        for i in 0..10 {
            p.attempt("x", &format!("ip{i}"), 1);
        }
        assert!(p.current(1).is_none());
    }
}
