//! Datenübernahme aus der Electron-Version: Backup der Metadaten, Prüfung, Import aus einem anderen Ordner, Bericht.

use crate::records::ServerFile;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LegacyCandidate {
    pub path: PathBuf,
    pub servers: usize,
}

/// Dateien direkt im Datenordner (Einstellungen, Kopplungen, SFTP, playit …), die bei der Übernahme gesichert werden.
const MAX_META_FILE: u64 = 8 * 1024 * 1024;

/// Sucht alte Daten in den üblichen Orten (nur Ordner mit lesbarer `servers.json`).
pub fn find_legacy(candidates: &[PathBuf]) -> Vec<LegacyCandidate> {
    let mut seen = Vec::new();
    for c in candidates {
        let f = c.join("servers.json");
        if !f.is_file() || seen.iter().any(|x: &LegacyCandidate| x.path == *c) {
            continue;
        }
        if let Ok(file) = ServerFile::read(&f) {
            seen.push(LegacyCandidate {
                path: c.clone(),
                servers: file.servers.len(),
            });
        }
    }
    seen
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub backup_dir: Option<PathBuf>,
    pub servers_found: usize,
    pub servers_imported: Vec<String>,
    pub files_copied: usize,
    pub bytes_copied: u64,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error("Die alten Daten sind nicht lesbar: {0}")]
    Records(#[from] crate::records::RecordError),
    #[error("Dateifehler bei der Übernahme: {0}")]
    Io(#[from] std::io::Error),
    #[error("Quelle und Ziel sind derselbe Ordner. Es ist nichts zu kopieren.")]
    SameDir,
}

/// Sichert Metadaten (keine Welten, keine Server-Ordner) nach `<backup_root>/vor-rust-<zeit>/`.
pub fn backup_metadata(data_dir: &Path, backup_root: &Path, stamp: &str) -> Result<(PathBuf, usize), MigrateError> {
    let dest = backup_root.join(format!("vor-rust-{stamp}"));
    fs::create_dir_all(&dest)?;
    let mut n = 0;
    for e in fs::read_dir(data_dir)? {
        let e = e?;
        let meta = e.metadata()?;
        if meta.is_file() && meta.len() <= MAX_META_FILE {
            fs::copy(e.path(), dest.join(e.file_name()))?;
            n += 1;
        }
    }
    Ok((dest, n))
}

/// Kopiert erst unter anderem Namen: Bricht es mittendrin ab, hält der nächste Versuch die halbe Datei nicht für fertig.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<u64> {
    let mut part = to.file_name().unwrap_or_default().to_os_string();
    part.push(".trm-part");
    let part = to.with_file_name(part);
    let n = fs::copy(from, &part).and_then(|n| fs::rename(&part, to).map(|()| n));
    n.inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

fn copy_tree(
    src: &Path,
    dst: &Path,
    skip: &dyn Fn(&Path) -> bool,
    report: &mut MigrationReport,
    progress: &mut dyn FnMut(u64),
) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if skip(&e.path()) || e.file_name() == "session.lock" {
            continue;
        }
        if t.is_symlink() {
            // Verknüpfungen nie folgen: Sonst könnte eine Verknüpfung auf fremde Ordner Daten herausziehen.
            report.skipped.push(format!("{} (Verknüpfung)", e.path().display()));
        } else if t.is_dir() {
            copy_tree(&e.path(), &to, skip, report, progress)?;
        } else if to.exists() {
            report.skipped.push(format!("{} (existiert schon)", to.display()));
        } else {
            report.bytes_copied += copy_file(&e.path(), &to)?;
            report.files_copied += 1;
            progress(report.bytes_copied);
        }
    }
    Ok(())
}

/// Was übernommen wird. Der Rest eines Electron-Ordners sind Zwischenspeicher des Browsers, Sperren und Geheimnisse,
/// die nur am alten Ort lesbar sind.
const DIRS: [&str; 3] = ["servers", "backups", "trash"];
const FILES: [&str; 11] = [
    "servers.json",
    "settings.json",
    "schedules.json",
    "domains.json",
    "benchmarks.json",
    "errors-db.json",
    "problems-app.json",
    "security-rules.json",
    "sftp-users.json",
    "remote-devices.json",
    "remote-tunnel.json",
];

/// Gesamtgröße dessen, was [`import_legacy`] kopieren würde.
pub fn import_size(src: &Path) -> u64 {
    fn walk(d: &Path) -> u64 {
        let list = fs::read_dir(d).into_iter().flatten().flatten();
        list.map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => walk(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
    }
    DIRS.iter().map(|d| walk(&src.join(d))).sum()
}

/// Übernimmt einen alten Datenordner in den neuen. Server, die es im Ziel noch nicht gibt, kommen dazu. Bereits vorhandene Dateien im Ziel werden nie überschrieben.
/// Gleicher Ordner (Windows: `%APPDATA%\TRM-Craft` bleibt gleich) heißt: nur prüfen und sichern, nichts kopieren.
pub fn import_legacy(
    src: &Path,
    dst: &Path,
    backup_root: &Path,
    stamp: &str,
    progress: &mut dyn FnMut(u64),
) -> Result<MigrationReport, MigrateError> {
    let mut report = MigrationReport::default();
    let old = ServerFile::read(&src.join("servers.json"))?;
    report.servers_found = old.servers.len();
    let same = match (fs::canonicalize(src), fs::canonicalize(dst)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let (dir, _) = backup_metadata(src, backup_root, stamp)?;
    report.backup_dir = Some(dir);
    if same {
        report.servers_imported = old.servers.iter().map(|s| s.name.clone()).collect();
        report
            .warnings
            .push("Die Daten liegen schon am richtigen Ort. Es wurde nur geprüft und gesichert.".into());
        return Ok(report);
    }
    fs::create_dir_all(dst)?;
    let list = dst.join("servers.json");
    let mut merged = if list.is_file() {
        ServerFile::read(&list)?
    } else {
        ServerFile::default()
    };
    let new: Vec<_> = old
        .servers
        .iter()
        .filter(|s| !merged.servers.iter().any(|m| m.id == s.id))
        .cloned()
        .collect();
    for d in DIRS {
        let from = src.join(d);
        // Einen Server, den es im Ziel schon gibt, nie mit alten Dateien auffüllen: Seine Welt wäre danach gemischt.
        let known = |p: &Path| d == "servers" && merged.servers.iter().any(|m| p == from.join(&m.id));
        if from.is_dir() {
            copy_tree(&from, &dst.join(d), &known, &mut report, progress)?;
        }
    }
    for f in FILES {
        let (from, to) = (src.join(f), dst.join(f));
        if f == "servers.json" || !from.is_file() {
            continue;
        }
        if to.exists() {
            report.skipped.push(format!("{f} (existiert schon)"));
        } else {
            report.bytes_copied += copy_file(&from, &to)?;
            report.files_copied += 1;
        }
    }
    report.servers_imported = new.iter().map(|s| s.name.clone()).collect();
    merged.servers.extend(new);
    // Zuletzt: Erst wenn alle Dateien da sind, tauchen die Server auch in der Liste auf.
    merged.write(&list)?;
    for s in &merged.servers {
        let dir = dst.join("servers").join(&s.id);
        if !dir.is_dir() {
            report
                .warnings
                .push(format!("Server „{}“: Der Ordner {} fehlt.", s.name, dir.display()));
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SF: &str = r#"{"servers":[{"id":"a1","name":"Eins","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"launch":{"type":"jar","jar":"server.jar"}}],"resume":[]}"#;

    fn legacy(root: &Path) -> PathBuf {
        let l = root.join("old");
        fs::create_dir_all(l.join("servers").join("a1").join("world")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(l.join("servers.json"), SF).unwrap_or_else(|e| panic!("{e}"));
        fs::write(l.join("settings.json"), "{\"language\":\"de\"}").unwrap_or_else(|e| panic!("{e}"));
        fs::write(l.join("servers").join("a1").join("world").join("level.dat"), [1u8; 100]).unwrap_or_else(|e| panic!("{e}"));
        l
    }

    #[test]
    fn finds_legacy_data_and_ignores_the_rest() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let l = legacy(d.path());
        let empty = d.path().join("leer");
        fs::create_dir_all(&empty).unwrap_or_else(|e| panic!("{e}"));
        let found = find_legacy(&[l.clone(), empty, d.path().join("gibt-es-nicht"), l.clone()]);
        assert_eq!(found, vec![LegacyCandidate { path: l, servers: 1 }]);
    }

    /// Ein harter Abbruch beim ersten Versuch: Der zweite kopiert die angefangene Datei vollständig und räumt den Rest weg.
    #[test]
    fn interrupted_copy_is_finished_by_the_next_try() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let world = d.path().join("neu/servers/a1/world");
        fs::create_dir_all(&world).unwrap_or_else(|e| panic!("{e}"));
        fs::write(world.join("level.dat.trm-part"), [1u8; 10]).unwrap_or_else(|e| panic!("{e}"));
        import_legacy(&src, &d.path().join("neu"), &d.path().join("b"), "t", &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(fs::read(world.join("level.dat")).unwrap_or_else(|e| panic!("{e}")).len(), 100);
        assert!(!world.join("level.dat.trm-part").exists());
        // Während des Kopierens steht nie eine halbe Datei unter dem endgültigen Namen, auch nicht nach einem Fehler.
        let to = d.path().join("x");
        assert!(copy_file(&d.path().join("fehlt"), &to).is_err());
        assert!(!to.exists());
    }

    #[test]
    fn imports_into_a_new_folder_without_overwriting() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let dst = d.path().join("neu");
        fs::create_dir_all(&dst).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dst.join("settings.json"), "{\"language\":\"en\"}").unwrap_or_else(|e| panic!("{e}"));
        let r = import_legacy(&src, &dst, &d.path().join("backups"), "t1", &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.servers_imported, vec!["Eins".to_string()]);
        assert!(dst.join("servers").join("a1").join("world").join("level.dat").is_file());
        assert_eq!(
            fs::read_to_string(dst.join("settings.json")).unwrap_or_default(),
            "{\"language\":\"en\"}",
            "vorhandene Datei überschrieben"
        );
        assert!(r.skipped.iter().any(|s| s.contains("settings.json")));
        assert!(r
            .backup_dir
            .is_some_and(|b| b.join("servers.json").is_file() && b.join("settings.json").is_file()));
        // Welten gehören nicht ins Metadaten-Backup:
        assert!(!r.warnings.iter().any(|w| w.contains("fehlt")));
    }

    #[test]
    fn merges_into_a_folder_that_already_has_servers() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        fs::write(src.join("secrets.json"), "{}").unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir_all(src.join("GPUCache")).unwrap_or_else(|e| panic!("{e}"));
        let dst = d.path().join("neu");
        fs::create_dir_all(dst.join("servers/b2")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dst.join("servers.json"), SF.replace("a1", "b2").replace("Eins", "Zwei")).unwrap_or_else(|e| panic!("{e}"));
        let mut seen = 0;
        let r = import_legacy(&src, &dst, &d.path().join("b"), "t9", &mut |n| seen = n).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((r.servers_imported.clone(), seen), (vec!["Eins".to_string()], 100));
        let all = ServerFile::read(&dst.join("servers.json")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(all.servers.len(), 2);
        assert!(!dst.join("secrets.json").exists() && !dst.join("GPUCache").exists());
        // Noch einmal: nichts mehr zu tun, und eine inzwischen weitergespielte Welt bleibt unberührt.
        fs::remove_file(dst.join("servers/a1/world/level.dat")).unwrap_or_else(|e| panic!("{e}"));
        let r = import_legacy(&src, &dst, &d.path().join("b"), "t8", &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert!(r.servers_imported.is_empty() && !dst.join("servers/a1/world/level.dat").exists());
    }

    #[test]
    fn same_folder_only_checks_and_backs_up() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let r = import_legacy(&src, &src, &d.path().join("b"), "t2", &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((r.files_copied, r.servers_found), (0, 1));
        assert!(r.backup_dir.is_some_and(|b| b.join("servers.json").is_file()));
    }

    #[test]
    fn broken_servers_json_stops_before_touching_anything() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = d.path().join("old");
        fs::create_dir_all(&src).unwrap_or_else(|e| panic!("{e}"));
        fs::write(src.join("servers.json"), "{kaputt").unwrap_or_else(|e| panic!("{e}"));
        let dst = d.path().join("neu");
        assert!(import_legacy(&src, &dst, &d.path().join("b"), "t3", &mut |_| ()).is_err());
        assert!(!dst.exists() && !d.path().join("b").exists());
    }

    #[test]
    fn symlinks_are_never_followed() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let secret = d.path().join("geheim");
        fs::create_dir_all(&secret).unwrap_or_else(|e| panic!("{e}"));
        fs::write(secret.join("passwort.txt"), "x").unwrap_or_else(|e| panic!("{e}"));
        if !trm_platform::files::symlink(&secret, &src.join("servers").join("link")).unwrap_or_else(|e| panic!("{e}")) {
            return; // Windows erlaubt Verknüpfungen nur mit Sonderrechten.
        }
        let dst = d.path().join("neu");
        let r = import_legacy(&src, &dst, &d.path().join("b"), "t4", &mut |_| ()).unwrap_or_else(|e| panic!("{e}"));
        assert!(!dst.join("servers").join("link").exists());
        assert!(r.skipped.iter().any(|s| s.contains("Verknüpfung")));
    }
}
