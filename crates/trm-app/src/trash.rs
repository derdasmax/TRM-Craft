//! Papierkorb der App (`trash/manifest.json`), im selben Format wie die Electron-Version.

use crate::files::write_atomic;
use crate::servers::{lock, now_ms};
use crate::worlds::dir_size;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use trm_core::records::ServerRecord;

/// Lesen, Ändern und Schreiben des Verzeichnisses gehören zusammen.
static ONE: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub original: PathBuf,
    pub stored: PathBuf,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub deleted_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerRecord>,
}

fn read(trash: &Path) -> io::Result<Vec<Entry>> {
    #[derive(Deserialize)]
    struct File {
        entries: Vec<Entry>,
    }
    match fs::read_to_string(trash.join("manifest.json")) {
        Ok(t) => Ok(serde_json::from_str::<File>(&t).map(|f| f.entries).unwrap_or_default()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

fn save(trash: &Path, e: &[Entry]) -> io::Result<()> {
    fs::create_dir_all(trash)?;
    write_atomic(&trash.join("manifest.json"), json!({ "entries": e }).to_string().as_bytes())
}

pub fn list(trash: &Path) -> Vec<Entry> {
    read(trash).unwrap_or_default()
}

fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    if m.is_dir() {
        fs::create_dir_all(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    if m.is_symlink() && trm_platform::files::symlink(&fs::read_link(from)?, to)? {
        return Ok(());
    }
    fs::copy(from, to).map(drop)
}

/// Verschiebt; auf ein anderes Laufwerk wird erst vollständig kopiert und danach gelöscht.
fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p)?;
    }
    // Windows gibt Dateien eines eben beendeten Servers erst nach einem Moment frei (Virenscanner, Aufräumen des Prozesses).
    let mut tries = 0;
    let moved = loop {
        match fs::rename(from, to) {
            Err(e) if trm_platform::WINDOWS && e.kind() == io::ErrorKind::PermissionDenied && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            r => break r,
        }
    };
    match moved {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
        r => return r,
    }
    let is_dir = from.is_dir();
    if let Err(e) = copy_all(from, to) {
        let _ = if is_dir {
            crate::install::remove_tree(to)
        } else {
            fs::remove_file(to)
        };
        return Err(e);
    }
    if is_dir {
        crate::install::remove_tree(from)
    } else {
        fs::remove_file(from)
    }
}

/// Verschiebt etwas in den Papierkorb und trägt es ins Verzeichnis ein. Bei Servern liegt der Datensatz bei,
/// damit sie sich vollständig wiederherstellen lassen. Liefert den neuen Ort.
pub fn put(trash: &Path, path: &Path, label: &str, key: &str, server: Option<&ServerRecord>) -> io::Result<PathBuf> {
    let _one = lock(&ONE);
    let now = now_ms();
    let id = format!("{now}-{key}");
    let mut all = read(trash)?;
    let stored = trash.join(&id).join(path.file_name().unwrap_or_default());
    let bytes = if path.is_dir() { dir_size(path) } else { path.metadata()?.len() };
    move_to(path, &stored)?;
    all.push(Entry {
        id,
        label: label.into(),
        original: path.into(),
        stored: stored.clone(),
        bytes,
        deleted_at: now,
        server: server.cloned(),
    });
    if let Err(e) = save(trash, &all) {
        move_to(&stored, path)?;
        return Err(e);
    }
    Ok(stored)
}

/// Bringt etwas an seinen alten Ort zurück, wenn dort nichts liegt. Bei Servern kommt der Datensatz mit zurück.
#[allow(clippy::option_option)]
pub fn restore(trash: &Path, id: &str) -> io::Result<Option<Option<ServerRecord>>> {
    let _one = lock(&ONE);
    let mut all = read(trash)?;
    let Some(i) = all.iter().position(|e| e.id == id) else {
        return Ok(None);
    };
    let e = &all[i];
    if !e.stored.exists() || e.original.exists() {
        return Ok(None);
    }
    move_to(&e.stored, &e.original)?;
    if let Some(p) = own_folder(trash, e) {
        let _ = crate::install::remove_tree(p);
    }
    let e = all.remove(i);
    save(trash, &all)?;
    Ok(Some(e.server))
}

/// Der Ordner des Eintrags, nur wenn er wirklich direkt im Papierkorb liegt. Ein verändertes Verzeichnis löscht so nichts Fremdes.
fn own_folder<'a>(trash: &Path, e: &'a Entry) -> Option<&'a Path> {
    e.stored
        .parent()
        .filter(|p| p.parent() == Some(trash) && p.file_name().is_some_and(|n| n != ".." && n != "."))
}

/// Löscht endgültig, was länger als `max_age` ms im Papierkorb liegt. Liefert die Anzahl.
pub fn empty(trash: &Path, max_age: u64, now: u64) -> usize {
    let _one = lock(&ONE);
    let Ok(all) = read(trash) else { return 0 };
    let before = all.len();
    let keep: Vec<Entry> = all
        .into_iter()
        .filter(|e| {
            if now.saturating_sub(e.deleted_at) < max_age {
                return true;
            }
            // Lässt sich etwas nicht löschen, bleibt der Eintrag sichtbar.
            own_folder(trash, e).is_some_and(|p| p.exists() && crate::install::remove_tree(p).is_err())
        })
        .collect();
    let n = before - keep.len();
    if n > 0 && save(trash, &keep).is_err() {
        return 0;
    }
    n
}
