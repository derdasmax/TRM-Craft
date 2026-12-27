//! Backups als ZIP: anlegen, aufräumen, wiederherstellen. Dateinamen wie in der Electron-Version.

use crate::install::remove_tree;
use crate::paths;
use crate::ziputil::{self, Pack};
use chrono::{DateTime, Local};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Gehört nicht ins Backup (Cache, Logs, interne Daten) und bleibt beim Wiederherstellen unberührt.
pub const EXCLUDE: [&str; 6] = [".trm", "logs", "cache", "crash-reports", ".world-import", "bedrock-server.zip"];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Info {
    pub file: String,
    pub size: u64,
    pub created: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            o.push(c);
        } else if !o.ends_with('-') {
            o.push('-');
        }
    }
    o.trim_matches('-').chars().take(30).collect()
}

/// Beschriftung aus `2026-01-31_12-00-00_label.zip`.
fn label_of(file: &str) -> Option<String> {
    let stem = file.strip_suffix(".zip")?;
    let (stamp, rest) = (stem.get(..19)?, stem.get(19..)?);
    let shape = stamp.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>();
    (shape == "0000-00-00_00-00-00")
        .then(|| rest.strip_prefix('_'))
        .flatten()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
}

fn info(dir: &Path, file: String) -> Option<Info> {
    let m = fs::metadata(dir.join(&file)).ok()?;
    let created = m.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    Some(Info {
        label: label_of(&file),
        size: m.len(),
        created,
        file,
    })
}

pub fn list(dir: &Path) -> Vec<Info> {
    let mut v: Vec<Info> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| f.ends_with(".zip"))
        .filter_map(|f| info(dir, f))
        .collect();
    // Bei gleicher Zeit entscheidet der Name (er enthält das Datum).
    v.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.file.cmp(&a.file)));
    v
}

/// Legt ein Backup an und löscht überzählige. Das neue bleibt immer erhalten.
pub fn create(server: &Path, dir: &Path, keep: usize, label: Option<&str>, now: DateTime<Local>) -> Result<Info, String> {
    let label = label.map(slug).filter(|l| !l.is_empty());
    let base = now.format("%Y-%m-%d_%H-%M-%S").to_string();
    let tail = label.as_ref().map(|l| format!("_{l}")).unwrap_or_default();
    let mut file = format!("{base}{tail}.zip");
    let mut n = 2;
    while dir.join(&file).exists() {
        file = format!("{base}{}-{n}.zip", if tail.is_empty() { "_nr" } else { &tail });
        n += 1;
    }
    let p = Pack {
        exclude_top: &EXCLUDE,
        only: None,
        skip: Some(dir),
    };
    ziputil::pack(server, &dir.join(&file), &p).map_err(|e| format!("Das Backup konnte nicht angelegt werden: {e}"))?;
    prune(dir, keep, &file);
    info(dir, file).ok_or_else(|| "Das Backup konnte nicht gelesen werden.".into())
}

fn prune(dir: &Path, keep: usize, protect: &str) {
    for b in list(dir).into_iter().skip(keep.max(1)) {
        if b.file != protect {
            let _ = fs::remove_file(dir.join(b.file));
        }
    }
}

fn existing(dir: &Path, file: &str) -> Result<PathBuf, String> {
    let name = paths::file_name(file, &[".zip"])?;
    let p = dir.join(name);
    if p.is_file() {
        Ok(p)
    } else {
        Err("Backup nicht gefunden.".into())
    }
}

pub fn delete(dir: &Path, file: &str) -> Result<(), String> {
    fs::remove_file(existing(dir, file)?).map_err(|e| e.to_string())
}

/// Stellt ein Backup wieder her. Vorher wird der aktuelle Stand gesichert. Der alte Inhalt wird erst entfernt, wenn der neue
/// vollständig an seinem Platz liegt; geht etwas schief, steht danach alles wieder wie vorher.
pub fn restore(server: &Path, dir: &Path, keep: usize, file: &str) -> Result<(), String> {
    let zip = existing(dir, file)?;
    let (new, old) = (server.join(".trm/restore-tmp"), server.join(".trm/restore-old"));
    let io = |e: std::io::Error| format!("Wiederherstellen fehlgeschlagen: {e}");
    remove_tree(&new).map_err(io)?;
    recover(server)?;
    let entries = |d: &Path| -> Result<Vec<std::ffi::OsString>, String> {
        Ok(fs::read_dir(d).map_err(io)?.flatten().map(|e| e.file_name()).collect())
    };
    // Zuerst entpacken (prüft dabei die ganze Datei), dann erst etwas verändern.
    if let Err(e) = trm_java::archive::extract_zip_file(&zip, &new) {
        let _ = remove_tree(&new);
        return Err(format!("Das Backup lässt sich nicht lesen: {e}"));
    }
    create(server, dir, keep + 1, Some("vor-wiederherstellung"), Local::now())?;
    fs::create_dir_all(&old).map_err(io)?;
    let swap = (|| {
        for e in entries(server)? {
            if !EXCLUDE.iter().any(|x| e == *x) && server.join(&e) != dir {
                fs::rename(server.join(&e), old.join(&e)).map_err(io)?;
            }
        }
        for e in entries(&new)? {
            if !EXCLUDE.iter().any(|x| e == *x) {
                fs::rename(new.join(&e), server.join(&e)).map_err(io)?;
            }
        }
        Ok(())
    })();
    if let Err(e) = swap {
        recover(server)?;
        let _ = remove_tree(&new);
        return Err(e);
    }
    let _ = remove_tree(&new);
    // Umbenennen macht den Austausch gültig: Ein Rest unter diesem Namen wird nie zurückgespielt.
    let trash = server.join(".trm/restore-done");
    let _ = remove_tree(&trash);
    fs::rename(&old, &trash).map_err(io)?;
    let _ = remove_tree(&trash);
    Ok(())
}

/// Wurde ein Wiederherstellen unterbrochen (Fehler, Stromausfall), kommt der alte Inhalt zurück an seinen Platz.
pub fn recover(server: &Path) -> Result<(), String> {
    let old = server.join(".trm/restore-old");
    let Ok(rd) = fs::read_dir(&old) else { return Ok(()) };
    let io = |e: std::io::Error| format!("Der vorherige Stand konnte nicht zurückgeholt werden: {e}");
    for e in rd.flatten() {
        let to = server.join(e.file_name());
        if to.is_dir() {
            remove_tree(&to).map_err(io)?;
        } else if to.exists() {
            fs::remove_file(&to).map_err(io)?;
        }
        fs::rename(e.path(), to).map_err(io)?;
    }
    remove_tree(&old).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(d: &Path) -> PathBuf {
        let s = d.join("s");
        for (p, t) in [
            ("world/level.dat", "alt"),
            ("server.properties", "a=1\n"),
            ("logs/latest.log", "log"),
            (".trm/players.json", "{}"),
        ] {
            fs::create_dir_all(s.join(p).parent().unwrap()).unwrap();
            fs::write(s.join(p), t).unwrap();
        }
        s
    }

    #[test]
    fn create_restore_and_prune() {
        let d = tempfile::tempdir().unwrap();
        let (s, b) = (server(d.path()), d.path().join("b"));
        let i = create(&s, &b, 10, Some("Vor Update!"), Local::now()).unwrap();
        assert_eq!(i.label.as_deref(), Some("vor-update"));
        fs::write(s.join("world/level.dat"), "neu").unwrap();
        fs::write(s.join("neu.txt"), "x").unwrap();
        restore(&s, &b, 10, &i.file).unwrap();
        assert_eq!(fs::read_to_string(s.join("world/level.dat")).unwrap(), "alt");
        assert!(!s.join("neu.txt").exists(), "nach dem Backup Angelegtes ist weg");
        assert!(s.join("logs/latest.log").exists() && s.join(".trm/players.json").exists());
        assert!(!s.join(".trm/restore-old").exists() && !s.join(".trm/restore-tmp").exists());
        assert!(list(&b).iter().any(|x| x.label.as_deref() == Some("vor-wiederherstellung")));
        let now = Local::now();
        for k in 0..4 {
            create(&s, &b, 2, None, now + chrono::Duration::seconds(10 + k)).unwrap();
        }
        assert_eq!(list(&b).len(), 2);
    }

    #[test]
    fn broken_backup_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (s, b) = (server(d.path()), d.path().join("b"));
        fs::create_dir_all(&b).unwrap();
        fs::write(b.join("x.zip"), "kein zip").unwrap();
        assert!(restore(&s, &b, 5, "x.zip").is_err());
        assert_eq!(fs::read_to_string(s.join("world/level.dat")).unwrap(), "alt");
        assert!(restore(&s, &b, 5, "../s/server.properties").is_err());
        assert!(delete(&b, "fehlt.zip").is_err());
    }

    #[test]
    fn interrupted_restore_is_rolled_back() {
        let d = tempfile::tempdir().unwrap();
        let s = server(d.path());
        fs::create_dir_all(s.join(".trm/restore-old/world")).unwrap();
        fs::write(s.join(".trm/restore-old/world/level.dat"), "vorher").unwrap();
        recover(&s).unwrap();
        assert_eq!(fs::read_to_string(s.join("world/level.dat")).unwrap(), "vorher");
        assert!(!s.join(".trm/restore-old").exists());
    }

    #[test]
    fn two_backups_in_the_same_second_get_different_names() {
        let d = tempfile::tempdir().unwrap();
        let (s, b) = (server(d.path()), d.path().join("b"));
        let now = Local::now();
        let (x, y) = (create(&s, &b, 9, None, now).unwrap(), create(&s, &b, 9, None, now).unwrap());
        assert_ne!(x.file, y.file);
        assert_eq!(list(&b).len(), 2);
    }
}
