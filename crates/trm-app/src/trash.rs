//! Papierkorb der App (`trash/manifest.json`), im selben Format wie die Electron-Version.

use serde_json::{json, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use trm_core::records::ServerRecord;

fn size_of(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    fs::read_dir(p).map_or(0, |d| d.flatten().map(|e| size_of(&e.path())).sum())
}

/// Verschiebt einen Server-Ordner in den Papierkorb und trägt ihn ins Verzeichnis ein. Der Datensatz wird mit abgelegt,
/// damit sich der Server vollständig wiederherstellen lässt. Liefert den neuen Ort.
pub fn put(trash: &Path, dir: &Path, label: &str, rec: &ServerRecord) -> io::Result<PathBuf> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let id = format!("{now}-server-{}", rec.id);
    let manifest = trash.join("manifest.json");
    let mut m: Value = match fs::read_to_string(&manifest) {
        Ok(t) => serde_json::from_str(&t).unwrap_or_else(|_| json!({})),
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    if !m["entries"].is_array() {
        m = json!({ "entries": [] });
    }
    let stored = trash.join(&id).join(dir.file_name().unwrap_or_default());
    if let Some(p) = stored.parent() {
        fs::create_dir_all(p)?;
    }
    let bytes = size_of(dir);
    fs::rename(dir, &stored)?;
    if let Some(a) = m["entries"].as_array_mut() {
        a.push(json!({ "id": id, "label": label, "original": dir, "stored": stored, "bytes": bytes, "deletedAt": now, "server": rec }));
    }
    let tmp = trash.join("manifest.json.tmp");
    let written = fs::write(&tmp, m.to_string()).and_then(|()| fs::rename(&tmp, &manifest));
    if let Err(e) = written {
        fs::rename(&stored, dir)?;
        return Err(e);
    }
    Ok(stored)
}
