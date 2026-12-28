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
pub fn restore(trash: &Path, servers: &Path, id: &str) -> io::Result<Option<Option<ServerRecord>>> {
    let _one = lock(&ONE);
    let mut all = read(trash)?;
    let Some(i) = all.iter().position(|e| e.id == id) else {
        return Ok(None);
    };
    let e = &all[i];
    let Some(folder) = own_folder(trash, e) else { return Ok(None) };
    let stored = folder.join(last(&e.stored));
    let original = match &e.server {
        Some(s) if plain(&s.id) => servers.join(&s.id),
        _ => e.original.clone(),
    };
    if !original.is_absolute() || !stored.exists() || original.exists() {
        return Ok(None);
    }
    move_to(&stored, &original)?;
    let _ = crate::install::remove_tree(&folder);
    let e = all.remove(i);
    save(trash, &all)?;
    Ok(Some(e.server))
}

/// Letzter Teil eines Pfads, auch wenn ihn das andere Betriebssystem geschrieben hat (Dual-Boot).
fn last(p: &Path) -> String {
    let t = p.to_string_lossy();
    t.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// Der Ordner des Eintrags im heutigen Papierkorb. Der gespeicherte Pfad gilt nicht mehr, wenn der Datenordner umgezogen ist oder
/// unter dem anderen System anders heißt. Ein verändertes Verzeichnis löscht so nichts Fremdes.
fn own_folder(trash: &Path, e: &Entry) -> Option<PathBuf> {
    let mut parts = e
        .stored
        .to_string_lossy()
        .rsplit(['/', '\\'])
        .map(str::to_string)
        .collect::<Vec<_>>()
        .into_iter();
    let (file, folder) = (parts.next()?, parts.next()?);
    (plain(&file) && plain(&folder)).then(|| trash.join(folder))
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
            own_folder(trash, e).is_some_and(|p| p.exists() && crate::install::remove_tree(&p).is_err())
        })
        .collect();
    let n = before - keep.len();
    if n > 0 && save(trash, &keep).is_err() {
        return 0;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, original: &str, stored: &str) -> Entry {
        Entry {
            id: id.into(),
            label: "Test".into(),
            original: original.into(),
            stored: stored.into(),
            bytes: 1,
            deleted_at: 1,
            server: None,
        }
    }

    /// Der Datenordner ist umgezogen, oder das andere System (Dual-Boot) hat den Eintrag geschrieben.
    #[test]
    fn restores_after_the_data_folder_moved() {
        let d = tempfile::tempdir().unwrap();
        let (trash, servers) = (d.path().join("trash"), d.path().join("servers"));
        let rec: ServerRecord = serde_json::from_value(json!({"id":"a1","name":"A","loader":"vanilla","mcVersion":"1.21.4","dir":"x","port":25565,"ramMb":1024,"javaMajor":21,"launch":{"type":"jar","jar":"server.jar"},"createdAt":"2026-01-01T00:00:00Z"})).unwrap();
        for (id, stored) in [("e1", r"D:\Alt\trash\e1\a1"), ("e2", "/alt/trash/e2/a1")] {
            fs::create_dir_all(trash.join(id).join("a1")).unwrap();
            fs::write(trash.join(id).join("a1/level.dat"), id).unwrap();
            let mut e = entry(id, r"D:\Alt\servers\a1", stored);
            e.server = Some(rec.clone());
            save(&trash, &[e]).unwrap();
            assert!(restore(&trash, &servers, id).unwrap().is_some());
            assert_eq!(fs::read_to_string(servers.join("a1/level.dat")).unwrap(), id);
            assert!(!trash.join(id).exists());
            fs::remove_dir_all(servers.join("a1")).unwrap();
        }
    }

    #[test]
    fn paths_never_leave_the_trash() {
        let t = Path::new("/t");
        for bad in ["/x/../a", "/x/./a", "/x/a/..", "a", "/", r"C:\"] {
            assert!(own_folder(t, &entry("e", "/o", bad)).is_none(), "{bad}");
        }
        assert_eq!(own_folder(t, &entry("e", "/o", "/ganz/woanders/e/a")), Some(t.join("e")));
    }
}
