//! Schlüssel und Tokens der Electron-Version übernehmen. Chromium verschlüsselt sie mit AES-256-GCM; der Schlüssel dazu
//! liegt, mit DPAPI an das Windows-Konto gebunden, in `Local State`. Unter Linux gab es keine Electron-Version.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

fn json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// Entschlüsselt einen Wert von `safeStorage` (`v10` + 12 Byte Nonce + Geheimtext). `None` bei falschem Schlüssel oder anderem Format.
fn open(key: &[u8], raw: &[u8]) -> Option<String> {
    let rest = raw.strip_prefix(b"v10")?;
    let (nonce, text) = rest.split_at_checked(12)?;
    let c = Aes256Gcm::new_from_slice(key).ok()?;
    let plain = c.decrypt(&Nonce::try_from(nonce).ok()?, text).ok()?;
    String::from_utf8(plain).ok()
}

/// Alle lesbaren Geheimnisse aus dem Ordner der Electron-Version, dazu die Namen der nicht lesbaren.
pub fn secrets(dir: &Path, unprotect: &dyn Fn(&[u8]) -> Option<Vec<u8>>) -> (BTreeMap<String, String>, Vec<String>) {
    let (mut found, mut lost) = (BTreeMap::new(), vec![]);
    let Some(Value::Object(all)) = json(&dir.join("secrets.json")) else {
        return (found, lost);
    };
    let key = json(&dir.join("Local State")).and_then(|v| {
        let raw = STANDARD.decode(v["os_crypt"]["encrypted_key"].as_str()?).ok()?;
        unprotect(raw.strip_prefix(b"DPAPI")?)
    });
    for (name, v) in all {
        let raw = v.as_str().and_then(|t| STANDARD.decode(t).ok()).unwrap_or_default();
        // Ganz ohne Vorspann ist der Wert direkt mit DPAPI verschlüsselt (sehr alte Chromium-Stände).
        let plain = if raw.starts_with(b"v10") {
            key.as_deref().and_then(|k| open(k, &raw))
        } else {
            unprotect(&raw).and_then(|p| String::from_utf8(p).ok())
        };
        match plain {
            Some(p) => {
                found.insert(name, p);
            }
            None => lost.push(name),
        }
    }
    (found, lost)
}

/// Entschlüsselt mit DPAPI für das angemeldete Windows-Konto.
#[cfg(windows)]
pub fn dpapi(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).ok()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let null = std::ptr::null_mut();
    // SAFETY: `input` zeigt auf `data`, das während des Aufrufs lebt und nur gelesen wird. `out` füllt Windows; der Speicher
    // wird genau einmal kopiert und danach mit `LocalFree` freigegeben.
    #[allow(unsafe_code)]
    unsafe {
        let ok = CryptUnprotectData(
            &input,
            null.cast(),
            null.cast_const().cast(),
            null.cast_const().cast(),
            null.cast_const().cast(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        );
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(v)
    }
}
#[cfg(not(windows))]
pub fn dpapi(_: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Legt einen Ordner an, wie ihn die Electron-Version hinterlässt.
    fn electron(dir: &Path, protect: &dyn Fn(&[u8]) -> Vec<u8>) {
        let key = [7u8; 32];
        let nonce = [9u8; 12];
        let c = Aes256Gcm::new_from_slice(&key).unwrap();
        let text = c.encrypt(&Nonce::from(nonce), b"geheim-1".as_slice()).unwrap();
        let v10 = [b"v10".as_slice(), &nonce, &text].concat();
        let state = [b"DPAPI".as_slice(), &protect(&key)].concat();
        std::fs::write(
            dir.join("Local State"),
            json!({"os_crypt": {"encrypted_key": STANDARD.encode(state)}}).to_string(),
        )
        .unwrap();
        let all = json!({"curseforge": STANDARD.encode(v10), "cloudflare": STANDARD.encode(protect(b"geheim-2")), "kaputt": "AAAA"});
        std::fs::write(dir.join("secrets.json"), all.to_string()).unwrap();
    }

    fn check(dir: &Path, un: &dyn Fn(&[u8]) -> Option<Vec<u8>>) {
        let (s, lost) = secrets(dir, un);
        assert_eq!(s.get("curseforge").map(String::as_str), Some("geheim-1"));
        assert_eq!(s.get("cloudflare").map(String::as_str), Some("geheim-2"));
        assert_eq!(lost, ["kaputt"]);
    }

    #[test]
    fn reads_what_electron_wrote() {
        let d = tempfile::tempdir().unwrap();
        let flip = |b: &[u8]| b.iter().map(|x| x ^ 0x55).chain([1, 2, 3, 4]).collect::<Vec<u8>>();
        electron(d.path(), &flip);
        check(d.path(), &|b| {
            let body = b.strip_suffix(&[1, 2, 3, 4])?;
            Some(body.iter().map(|x| x ^ 0x55).collect())
        });
        // Anderes Windows-Konto: nichts lesbar, aber alle Namen werden gemeldet.
        let (s, lost) = secrets(d.path(), &|_| None);
        assert!(s.is_empty() && lost.len() == 3);
        assert!(secrets(&d.path().join("leer"), &|_| None).1.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn real_windows_encryption() {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
        #[allow(unsafe_code)]
        fn protect(b: &[u8]) -> Vec<u8> {
            let i = CRYPT_INTEGER_BLOB {
                cbData: b.len() as u32,
                pbData: b.as_ptr().cast_mut(),
            };
            let mut o = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: std::ptr::null_mut(),
            };
            // SAFETY: wie in `dpapi`.
            unsafe {
                let n = std::ptr::null();
                assert_ne!(CryptProtectData(&i, n, n.cast(), n.cast(), n.cast(), 0, &mut o), 0);
                let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
                LocalFree(o.pbData.cast());
                v
            }
        }
        let d = tempfile::tempdir().unwrap();
        electron(d.path(), &protect);
        check(d.path(), &dpapi);
    }
}
