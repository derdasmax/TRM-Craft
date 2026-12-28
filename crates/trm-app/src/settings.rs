use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use trm_remote::protocol::{ApiError, ErrorCode};

const DEFAULTS: &str = include_str!("../default-settings.json");

const RULES: &str = include_str!("../settings-rules.json");

/// Wertebereich einer Einstellung, erzeugt aus dem Zod-Schema (`scripts/gen-default-settings.ts`).
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Rule {
    r#enum: Option<Vec<String>>,
    min: Option<f64>,
    max: Option<f64>,
    int: bool,
    max_len: Option<usize>,
    pattern: Option<String>,
    max_items: Option<usize>,
    origin: bool,
}

fn rules() -> &'static HashMap<String, Rule> {
    static R: OnceLock<HashMap<String, Rule>> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// Eine Origin wie `https://trm.beispiel.net` oder `http://localhost:3000`, ohne Pfad, Abfrage oder Zugangsdaten.
fn origin_ok(o: &str) -> bool {
    let (https, rest) = match (o.strip_prefix("https://"), o.strip_prefix("http://")) {
        (Some(r), _) => (true, r),
        (_, Some(r)) => (false, r),
        _ => return false,
    };
    let (host, port) = rest.split_once(':').map_or((rest, None), |(h, p)| (h, Some(p)));
    let host_ok = !host.is_empty()
        && host
            .split('.')
            .all(|l| !l.is_empty() && !l.starts_with('-') && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    host_ok && port.is_none_or(|p| !p.starts_with('0') && p.parse::<u16>().is_ok()) && (https || host == "localhost")
}

/// Ob der Wert zur Regel des Pfads passt (z. B. `sftp.port`). Pfade ohne Regel sind immer in Ordnung.
fn allowed(path: &str, v: &Value) -> bool {
    let Some(r) = rules().get(path) else { return true };
    let text = |s: &str| {
        r.r#enum.as_ref().is_none_or(|e| e.iter().any(|x| x == s))
            && r.max_len.is_none_or(|m| s.encode_utf16().count() <= m)
            && r.pattern
                .as_ref()
                .is_none_or(|p| regex::Regex::new(p).is_ok_and(|re| re.is_match(s)))
    };
    match v {
        Value::String(s) => text(s),
        Value::Number(n) => n
            .as_f64()
            .is_some_and(|n| (!r.int || n.fract() == 0.0) && r.min.is_none_or(|m| n >= m) && r.max.is_none_or(|m| n <= m)),
        Value::Array(a) => {
            r.max_items.is_none_or(|m| a.len() <= m) && a.iter().all(|x| x.as_str().is_some_and(|s| text(s) && (!r.origin || origin_ok(s))))
        }
        _ => true,
    }
}

fn defaults() -> Value {
    serde_json::from_str(DEFAULTS).unwrap_or(Value::Object(Map::new()))
}

/// Legt die Vorgaben unter die gespeicherten Werte: Fehlende Schlüssel werden ergänzt, unbekannte bleiben (für neuere Versionen).
fn with_defaults(def: &Value, saved: &Value, path: &str) -> Value {
    match (def, saved) {
        (Value::Object(d), Value::Object(s)) => {
            let mut out = Map::new();
            for (k, dv) in d {
                let sub = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                out.insert(k.clone(), s.get(k).map_or_else(|| dv.clone(), |sv| with_defaults(dv, sv, &sub)));
            }
            for (k, sv) in s {
                out.entry(k.clone()).or_insert_with(|| sv.clone());
            }
            Value::Object(out)
        }
        // Die meisten Werte sind unverändert: Dafür braucht es keine Prüfung.
        (d, s) if d == s || std::mem::discriminant(d) == std::mem::discriminant(s) && allowed(path, s) => s.clone(),
        // Typ oder Wertebereich passt nicht (z. B. alte Datei): Vorgabe nehmen statt zu scheitern.
        (d, _) => d.clone(),
    }
}

/// Änderungen einarbeiten. Nur bekannte Schlüssel mit passendem Typ; Tabellen (leere Vorgabe, z. B. `playit.servers`) sind frei.
fn merge(def: &Value, cur: &Value, patch: &Value, path: &str) -> Result<Value, ApiError> {
    match (def, cur, patch) {
        (Value::Object(d), Value::Object(c), Value::Object(p)) => {
            // Tabellen ohne feste Schlüssel werden als Ganzes ersetzt, sonst ließe sich nie ein Eintrag entfernen.
            if d.is_empty() {
                return Ok(patch.clone());
            }
            let mut out = c.clone();
            for (k, pv) in p {
                let sub = format!("{path}{k}.");
                match d.get(k) {
                    Some(dv) => {
                        let cv = c.get(k).cloned().unwrap_or_else(|| dv.clone());
                        out.insert(k.clone(), merge(dv, &cv, pv, &sub)?);
                    }
                    None => return Err(ApiError::new(ErrorCode::InvalidArgs, format!("Unbekannte Einstellung: {path}{k}"))),
                }
            }
            Ok(Value::Object(out))
        }
        (d, _, p) if std::mem::discriminant(d) == std::mem::discriminant(p) && allowed(path.trim_end_matches('.'), p) => Ok(p.clone()),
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
                Ok(v) if v.is_object() => with_defaults(&def, &v, ""),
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

    /// Erst speichern, dann übernehmen: Schlägt das Schreiben fehl, gilt weiter der alte Stand.
    fn commit(&mut self, next: Value) -> Result<Value, ApiError> {
        let tmp = self.file.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&next).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        fs::write(&tmp, text)
            .and_then(|()| fs::rename(&tmp, &self.file))
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("Einstellungen konnten nicht gespeichert werden: {e}")))?;
        self.current = next;
        Ok(self.get())
    }

    pub fn update(&mut self, patch: &Value) -> Result<Value, ApiError> {
        if !patch.is_object() {
            return Err(ApiError::new(ErrorCode::InvalidArgs, "Erwartet ein Objekt mit Änderungen."));
        }
        let next = merge(&defaults(), &self.current, patch, "")?;
        self.commit(next)
    }

    /// Fremde Datei einlesen: Passende Werte gelten, alles andere bleibt, wie es ist.
    pub fn import(&mut self, v: &Value) -> Result<Value, ApiError> {
        let mut next = with_defaults(&self.current, v, "");
        if let (Some(o), Value::Object(known)) = (next.as_object_mut(), defaults()) {
            o.retain(|k, _| known.contains_key(k) || self.current.get(k).is_some());
        }
        self.commit(next)
    }

    /// Bereiche (oberste Schlüssel) auf die Vorgabe zurücksetzen.
    pub fn reset(&mut self, keys: &[String]) -> Result<Value, ApiError> {
        let def = defaults();
        let mut next = self.current.clone();
        let Value::Object(cur) = &mut next else { return Ok(def) };
        for k in keys {
            let dv = def
                .get(k)
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgs, format!("Unbekannter Bereich: {k}")))?;
            cur.insert(k.clone(), dv.clone());
        }
        self.commit(next)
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
    fn ranges_from_the_zod_schema_are_enforced() {
        assert!(rules().len() >= 20);
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        let mut s = SettingsStore::open(f.clone());
        for p in [
            json!({"sftp": {"port": 80}}),
            json!({"sftp": {"port": 2022.5}}),
            json!({"theme": "pink"}),
            json!({"updates": {"nightTime": "25:00"}}),
            json!({"remote": {"maxRole": "owner"}}),
            json!({"remote": {"allowedOrigins": ["http://boese.example"]}}),
            json!({"remote": {"allowedOrigins": ["https://x.example/pfad"]}}),
            json!({"remote": {"allowedOrigins": [5]}}),
        ] {
            assert_eq!(s.update(&p).unwrap_err().code, ErrorCode::InvalidArgs, "{p}");
        }
        s.update(
            &json!({"remote": {"allowedOrigins": ["https://trm.example.net", "http://localhost:3000"]}, "updates": {"nightTime": "23:59"}}),
        )
        .unwrap();
        // Ein ungültiger Wert in der Datei setzt nur sich selbst zurück.
        fs::write(&f, r#"{"sftp":{"port":1,"access":"tailscale"}}"#).unwrap();
        let g = SettingsStore::open(f).get();
        assert_eq!(
            (g["sftp"]["port"].clone(), g["sftp"]["access"].clone()),
            (json!(2022), json!("tailscale"))
        );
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
