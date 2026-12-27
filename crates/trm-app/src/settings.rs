use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;
use trm_remote::protocol::{ApiError, ErrorCode};

const DEFAULTS: &str = include_str!("../default-settings.json");

fn defaults() -> Value {
    serde_json::from_str(DEFAULTS).unwrap_or(Value::Object(Map::new()))
}

/// Legt die Vorgaben unter die gespeicherten Werte: Fehlende Schlüssel werden ergänzt, unbekannte bleiben (für neuere Versionen).
fn with_defaults(def: &Value, saved: &Value) -> Value {
    match (def, saved) {
        (Value::Object(d), Value::Object(s)) => {
            let mut out = Map::new();
            for (k, dv) in d {
                out.insert(k.clone(), s.get(k).map_or_else(|| dv.clone(), |sv| with_defaults(dv, sv)));
            }
            for (k, sv) in s {
                out.entry(k.clone()).or_insert_with(|| sv.clone());
            }
            Value::Object(out)
        }
        (d, s) if std::mem::discriminant(d) == std::mem::discriminant(s) => s.clone(),
        // Der Typ passt nicht (z. B. alte Datei): Vorgabe nehmen statt zu scheitern.
        (d, _) => d.clone(),
    }
}

/// Änderungen einarbeiten. Nur bekannte Schlüssel mit passendem Typ; Tabellen (leere Vorgabe, z. B. `playit.servers`) sind frei.
fn merge(def: &Value, cur: &Value, patch: &Value, path: &str) -> Result<Value, ApiError> {
    match (def, cur, patch) {
        (Value::Object(d), Value::Object(c), Value::Object(p)) => {
            let free = d.is_empty();
            let mut out = c.clone();
            for (k, pv) in p {
                let sub = format!("{path}{k}.");
                match d.get(k) {
                    Some(dv) => {
                        let cv = c.get(k).cloned().unwrap_or_else(|| dv.clone());
                        out.insert(k.clone(), merge(dv, &cv, pv, &sub)?);
                    }
                    None if free => {
                        out.insert(k.clone(), pv.clone());
                    }
                    None => return Err(ApiError::new(ErrorCode::InvalidArgs, format!("Unbekannte Einstellung: {path}{k}"))),
                }
            }
            Ok(Value::Object(out))
        }
        (d, _, p) if std::mem::discriminant(d) == std::mem::discriminant(p) => Ok(p.clone()),
        (_, _, p) if p.is_null() => Ok(def.clone()),
        _ => Err(ApiError::new(
            ErrorCode::InvalidArgs,
            format!("Falscher Wert für {}", path.trim_end_matches('.')),
        )),
    }
}

pub struct SettingsStore {
    file: PathBuf,
    current: Value,
}

impl SettingsStore {
    /// Beschädigte oder fehlende Datei: Vorgaben. Eine beschädigte Datei wird als `.kaputt` aufbewahrt, nie stillschweigend überschrieben.
    pub fn open(file: PathBuf) -> SettingsStore {
        let def = defaults();
        let current = match fs::read_to_string(&file) {
            Err(_) => def,
            Ok(t) => match serde_json::from_str::<Value>(&t) {
                Ok(v) if v.is_object() => with_defaults(&def, &v),
                _ => {
                    let _ = fs::copy(&file, file.with_extension("json.kaputt"));
                    def
                }
            },
        };
        SettingsStore { file, current }
    }

    pub fn get(&self) -> Value {
        self.current.clone()
    }

    fn save(&self) -> Result<(), ApiError> {
        let tmp = self.file.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&self.current).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        fs::write(&tmp, text)
            .and_then(|()| fs::rename(&tmp, &self.file))
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("Einstellungen konnten nicht gespeichert werden: {e}")))
    }

    pub fn update(&mut self, patch: &Value) -> Result<Value, ApiError> {
        if !patch.is_object() {
            return Err(ApiError::new(ErrorCode::InvalidArgs, "Erwartet ein Objekt mit Änderungen."));
        }
        let next = merge(&defaults(), &self.current, patch, "")?;
        self.current = next;
        self.save()?;
        Ok(self.get())
    }

    /// Bereiche (oberste Schlüssel) auf die Vorgabe zurücksetzen.
    pub fn reset(&mut self, keys: &[String]) -> Result<Value, ApiError> {
        let def = defaults();
        let Value::Object(cur) = &mut self.current else { return Ok(def) };
        for k in keys {
            let dv = def
                .get(k)
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgs, format!("Unbekannter Bereich: {k}")))?;
            cur.insert(k.clone(), dv.clone());
        }
        self.save()?;
        Ok(self.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_come_from_the_typescript_schema() {
        let s = SettingsStore::open(tempfile::tempdir().unwrap().path().join("s.json"));
        let g = s.get();
        assert_eq!(g["language"], "de");
        assert_eq!(g["updates"]["autoInstall"], true);
        assert_eq!(g["remote"]["port"], 47821);
        assert_eq!(g["sftp"]["port"], 2022);
    }

    #[test]
    fn deep_merge_keeps_siblings_and_persists() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        let mut s = SettingsStore::open(f.clone());
        s.update(&json!({"remote": {"enabled": true}})).unwrap();
        s.update(&json!({"sftp": {"port": 2300}, "theme": "light"})).unwrap();
        let g = s.get();
        assert_eq!(
            (
                g["remote"]["enabled"].clone(),
                g["remote"]["port"].clone(),
                g["sftp"]["port"].clone()
            ),
            (json!(true), json!(47821), json!(2300))
        );
        let again = SettingsStore::open(f).get();
        assert_eq!(again["theme"], "light");
        assert_eq!(again["remote"]["enabled"], true);
    }

    #[test]
    fn rejects_unknown_keys_and_wrong_types_without_changing_anything() {
        let d = tempfile::tempdir().unwrap();
        let mut s = SettingsStore::open(d.path().join("s.json"));
        let before = s.get();
        assert_eq!(s.update(&json!({"gibtsNicht": 1})).unwrap_err().code, ErrorCode::InvalidArgs);
        assert_eq!(
            s.update(&json!({"sftp": {"port": "abc"}})).unwrap_err().code,
            ErrorCode::InvalidArgs
        );
        assert_eq!(s.update(&json!(5)).unwrap_err().code, ErrorCode::InvalidArgs);
        assert_eq!(s.get(), before);
    }

    #[test]
    fn free_tables_accept_new_keys() {
        let d = tempfile::tempdir().unwrap();
        let mut s = SettingsStore::open(d.path().join("s.json"));
        let g = s
            .update(&json!({"playit": {"servers": {"abc": {"java": true, "bedrock": false}}}}))
            .unwrap();
        assert_eq!(g["playit"]["servers"]["abc"]["java"], true);
    }

    #[test]
    fn broken_file_is_kept_aside_and_defaults_are_used() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        fs::write(&f, "{kaputt").unwrap();
        let s = SettingsStore::open(f.clone());
        assert_eq!(s.get()["language"], "de");
        assert!(f.with_extension("json.kaputt").is_file());
    }

    #[test]
    fn old_files_get_missing_keys_and_reset_works() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        fs::write(&f, r#"{"language":"en","sftp":{"port":2500},"theme":5}"#).unwrap();
        let mut s = SettingsStore::open(f);
        let g = s.get();
        assert_eq!(
            (
                g["language"].clone(),
                g["sftp"]["port"].clone(),
                g["sftp"]["access"].clone(),
                g["theme"].clone()
            ),
            (json!("en"), json!(2500), json!("local"), json!("dark"))
        );
        let r = s.reset(&["sftp".to_string()]).unwrap();
        assert_eq!(r["sftp"]["port"], 2022);
        assert!(s.reset(&["quatsch".to_string()]).is_err());
    }
}
