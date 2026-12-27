//! Benutzer des SFTP-Servers. Datei: `sftp-users.json` im Datenordner (Format der Electron-Version).

use crate::{iso_now, keys, lock};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

pub const MIN_PASSWORD: usize = 12;
const PREFIX: &str = "scrypt$16384$8$1$";
const LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub server_id: String,
    #[serde(default)]
    pub write: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_hash: Option<String>,
    #[serde(default)]
    pub public_keys: Vec<String>,
    #[serde(default)]
    pub grants: Vec<Grant>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub created_at: String,
}

/// Das, was die Oberfläche sieht: nie der Passwort-Hash.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub name: String,
    pub has_password: bool,
    pub key_count: usize,
    pub grants: Vec<Grant>,
    pub enabled: bool,
    pub created_at: String,
}

impl From<&User> for View {
    fn from(u: &User) -> View {
        View {
            name: u.name.clone(),
            has_password: u.password_hash.is_some(),
            key_count: u.public_keys.len(),
            grants: u.grants.clone(),
            enabled: u.enabled,
            created_at: u.created_at.clone(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Create {
    pub name: String,
    pub password: Option<String>,
    pub public_key: Option<String>,
    pub grants: Vec<Grant>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Patch {
    pub password: Option<String>,
    pub add_public_key: Option<String>,
    pub clear_keys: bool,
    pub grants: Option<Vec<Grant>>,
    pub enabled: Option<bool>,
}

fn derive(password: &str, salt: &[u8]) -> Option<[u8; LEN]> {
    let mut out = [0u8; LEN];
    let pw: String = password.nfkc().collect();
    let params = scrypt::Params::new(14, 8, 1, LEN).ok()?;
    scrypt::scrypt(pw.as_bytes(), salt, &params, &mut out).ok()?;
    Some(out)
}

/// `scrypt$N$r$p$salt$hash`: speicherintensiv, damit sich Passwörter kaum durchprobieren lassen.
pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| e.to_string())?;
    let h = derive(password, &salt).ok_or("Das Passwort konnte nicht gesichert werden.")?;
    Ok(format!("{PREFIX}{}${}", B64.encode(salt), B64.encode(h)))
}

/// Rechnet auch ohne gültigen Hash, damit man Namen nicht an der Antwortzeit erkennt.
pub fn verify_hash(password: &str, stored: Option<&str>) -> bool {
    let want = stored
        .and_then(|s| s.strip_prefix(PREFIX)?.split_once('$'))
        .and_then(|(s, h)| Some((B64.decode(s).ok()?, B64.decode(h).ok()?)))
        .filter(|(_, h)| h.len() == LEN);
    let salt = want.as_ref().map_or(&[0u8; 16][..], |(s, _)| s);
    let got = derive(password, salt);
    match (want, got) {
        (Some((_, w)), Some(g)) => w.iter().zip(g).fold(0, |d, (a, b)| d | (a ^ b)) == 0,
        _ => false,
    }
}

/// Zufälliges Passwort ohne verwechselbare Zeichen (kein 0/O, 1/l/I).
pub fn generate_password() -> Result<String, String> {
    const CHARS: &[u8; 59] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_";
    let mut out = String::new();
    while out.len() < 20 {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).map_err(|e| e.to_string())?;
        // Werte über dem letzten vollen Vielfachen verwerfen, sonst kämen manche Zeichen öfter vor.
        let fair = b.iter().filter(|x| usize::from(**x) < CHARS.len() * 4);
        out.extend(fair.map(|x| char::from(CHARS[usize::from(*x) % CHARS.len()])));
    }
    out.truncate(20);
    Ok(out)
}

fn check_password(pw: &str) -> Result<(), String> {
    let n = pw.chars().count();
    if n < MIN_PASSWORD {
        return Err(format!("Das Passwort braucht mindestens {MIN_PASSWORD} Zeichen."));
    }
    if n > 128 {
        return Err("Das Passwort ist zu lang (höchstens 128 Zeichen).".into());
    }
    if pw.chars().all(|c| pw.starts_with(c)) {
        return Err("Das Passwort ist zu einfach.".into());
    }
    Ok(())
}

fn valid_name(n: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (2..=32).contains(&n.len()) && n.bytes().next().is_some_and(plain) && n.bytes().all(|b| plain(b) || b"._-".contains(&b))
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    users: Vec<User>,
}

pub struct Users {
    file: PathBuf,
    list: Mutex<Vec<User>>,
}

impl Users {
    pub fn open(file: PathBuf) -> Users {
        let read = std::fs::read(&file).ok();
        let stored: Option<Stored> = read.as_ref().and_then(|b| serde_json::from_slice(b).ok());
        if read.is_some() && stored.is_none() {
            // Eine kaputte Datei nicht überschreiben, sondern aufheben.
            let _ = std::fs::copy(&file, file.with_extension("json.defekt"));
        }
        Users {
            file,
            list: Mutex::new(stored.unwrap_or_default().users),
        }
    }

    /// Ändert eine Kopie und übernimmt sie erst, wenn sie gespeichert ist.
    fn change<T>(&self, f: impl FnOnce(&mut Vec<User>) -> Result<T, String>) -> Result<T, String> {
        let mut list = lock(&self.list);
        let mut new = list.clone();
        let r = f(&mut new)?;
        self.save(&new)
            .map_err(|e| format!("Benutzer konnten nicht gespeichert werden: {e}"))?;
        *list = new;
        Ok(r)
    }

    fn save(&self, users: &[User]) -> std::io::Result<()> {
        let tmp = self.file.with_extension("json.tmp");
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&serde_json::json!({ "users": users }))?)?;
        f.sync_all()?;
        std::fs::rename(tmp, &self.file)
    }

    pub fn views(&self) -> Vec<View> {
        lock(&self.list).iter().map(View::from).collect()
    }

    pub fn get(&self, name: &str) -> Option<User> {
        let n = name.to_lowercase();
        lock(&self.list).iter().find(|u| u.name == n).cloned()
    }

    pub fn create(&self, c: Create) -> Result<View, String> {
        let name = c.name.trim().to_lowercase();
        if !valid_name(&name) {
            return Err("Benutzername: 2 bis 32 Zeichen, Kleinbuchstaben, Ziffern, Punkt, Strich oder Unterstrich.".into());
        }
        let password = c.password.filter(|p| !p.is_empty());
        let key = c.public_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        if password.is_none() && key.is_none() {
            return Err("Vergib ein Passwort oder trage einen öffentlichen Schlüssel ein.".into());
        }
        if self.get(&name).is_some() {
            return Err("Diesen Benutzer gibt es schon.".into());
        }
        password.as_deref().map(check_password).transpose()?;
        key.as_deref().map(keys::parse_public).transpose()?;
        let user = User {
            password_hash: password.as_deref().map(hash_password).transpose()?,
            public_keys: key.into_iter().collect(),
            grants: c.grants,
            enabled: true,
            created_at: iso_now(),
            name,
        };
        self.change(|l| {
            if l.iter().any(|u| u.name == user.name) {
                return Err("Diesen Benutzer gibt es schon.".into());
            }
            let v = View::from(&user);
            l.push(user);
            Ok(v)
        })
    }

    pub fn update(&self, name: &str, p: Patch) -> Result<View, String> {
        p.password.as_deref().map(check_password).transpose()?;
        let hash = p.password.as_deref().map(hash_password).transpose()?;
        let key = p.add_public_key.map(|k| k.trim().to_string());
        key.as_deref().map(keys::parse_public).transpose()?;
        let name = name.to_lowercase();
        self.change(|l| {
            let u = l.iter_mut().find(|u| u.name == name).ok_or("Benutzer nicht gefunden.")?;
            if hash.is_some() {
                u.password_hash = hash;
            }
            if p.clear_keys {
                u.public_keys.clear();
            }
            u.public_keys.extend(key);
            if let Some(g) = p.grants {
                u.grants = g;
            }
            if let Some(e) = p.enabled {
                u.enabled = e;
            }
            Ok(View::from(&*u))
        })
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        let n = name.to_lowercase();
        self.change(|l| {
            l.retain(|u| u.name != n);
            Ok(())
        })
    }

    pub fn verify_password(&self, name: &str, password: &str) -> Option<User> {
        let u = self.get(name);
        let ok = verify_hash(password, u.as_ref().and_then(|u| u.password_hash.as_deref()));
        u.filter(|u| ok && u.enabled)
    }

    pub fn verify_key(&self, name: &str, key: &russh::keys::PublicKey) -> Option<User> {
        let same = |k: &String| keys::parse_public(k).is_ok_and(|k| k.key_data() == key.key_data());
        self.get(name).filter(|u| u.enabled && u.public_keys.iter().any(same))
    }

    /// Entfernt einen gelöschten Server aus allen Freigaben. Liefert die betroffenen Benutzer.
    pub fn drop_server(&self, id: &str) -> Result<Vec<String>, String> {
        let has = |u: &&User| u.grants.iter().any(|g| g.server_id == id);
        let hit: Vec<String> = lock(&self.list).iter().filter(has).map(|u| u.name.clone()).collect();
        if !hit.is_empty() {
            self.change(|l| {
                l.iter_mut().for_each(|u| u.grants.retain(|g| g.server_id != id));
                Ok(())
            })?;
        }
        Ok(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(name: &str, pw: &str) -> Create {
        Create {
            name: name.into(),
            password: Some(pw.into()),
            ..Create::default()
        }
    }

    #[test]
    fn rules_and_storage() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("sftp-users.json");
        let u = Users::open(f.clone());
        assert!(u.create(new("max", "kurz")).unwrap_err().contains("mindestens 12"));
        assert!(u.create(new("max", "aaaaaaaaaaaaaa")).unwrap_err().contains("zu einfach"));
        for n in ["M", "../x", "-ab", "zu lang ist dieser name wirklich sehr"] {
            assert!(u.create(new(n, "ein-gutes-Passwort")).is_err(), "{n}");
        }
        assert!(u
            .create(Create {
                name: "max".into(),
                ..Create::default()
            })
            .is_err());
        u.create(new("Max", "ein-gutes-Passwort")).unwrap();
        assert!(u.create(new("max", "ein-gutes-Passwort")).unwrap_err().contains("schon"));
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("scrypt$16384$8$1$") && !t.contains("ein-gutes"));
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&f.metadata().unwrap().permissions()) & 0o777,
            0o600
        );
        let u = Users::open(f);
        assert!(u.verify_password("MAX", "ein-gutes-Passwort").is_some());
        assert!(u.verify_password("max", "falsch-falsch").is_none() && u.verify_password("anna", "x").is_none());
        let g = vec![Grant {
            server_id: "a1".into(),
            write: true,
        }];
        u.update(
            "max",
            Patch {
                grants: Some(g),
                enabled: Some(false),
                ..Patch::default()
            },
        )
        .unwrap();
        assert!(u.verify_password("max", "ein-gutes-Passwort").is_none(), "gesperrter Benutzer");
        assert_eq!(
            (u.drop_server("a1").unwrap(), u.drop_server("a1").unwrap()),
            (vec!["max".to_string()], vec![])
        );
        assert!(u.views()[0].grants.is_empty());
        u.remove("max").unwrap();
        assert!(u.views().is_empty());
    }

    /// Mit `scrypt` aus Node erzeugt: Bestehende Passwörter müssen nach dem Umstieg weiter gelten.
    #[test]
    fn accepts_hashes_of_the_electron_version() {
        let h = "scrypt$16384$8$1$MDEyMzQ1Njc4OWFiY2RlZg==$ayKwLXGg6c2wo3cDwtz+qhcAnPEy54BZPpr8yATkk2s24IXK6ELd3cMYaNwqUAsJKoYvmyPR8sl+K1aGFlo2fA==";
        assert!(verify_hash("Grün-Straße-42!ﬁ", Some(h)) && !verify_hash("Grün-Straße-42?", Some(h)));
    }

    #[test]
    fn keys_and_generated_passwords() {
        let secret = keys::generate_host_key().unwrap();
        assert!(keys::parse_public(&secret).unwrap_err().contains("PRIVATER"));
        assert!(keys::parse_public("hallo").is_err());
        assert!(keys::fingerprint(&secret).unwrap().starts_with("SHA256:"));
        let public = keys::parse_host_key(&secret).unwrap().public_key().to_openssh().unwrap();
        keys::parse_public(&public).unwrap();
        let (a, b) = (generate_password().unwrap(), generate_password().unwrap());
        assert!(a != b && a.len() == 20 && check_password(&a).is_ok());
    }

    #[test]
    fn broken_file_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("sftp-users.json");
        std::fs::write(&f, "{kaputt").unwrap();
        assert!(Users::open(f).views().is_empty());
        assert_eq!(std::fs::read_to_string(d.path().join("sftp-users.json.defekt")).unwrap(), "{kaputt");
    }
}
