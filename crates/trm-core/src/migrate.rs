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

fn copy_tree(src: &Path, dst: &Path, report: &mut MigrationReport) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if t.is_symlink() {
            // Verknüpfungen nie folgen: Sonst könnte eine Verknüpfung auf fremde Ordner Daten herausziehen.
            report.skipped.push(format!("{} (Verknüpfung)", e.path().display()));
        } else if t.is_dir() {
            copy_tree(&e.path(), &to, report)?;
        } else if to.exists() {
            report.skipped.push(format!("{} (existiert schon)", to.display()));
        } else {
            report.bytes_copied += fs::copy(e.path(), &to)?;
            report.files_copied += 1;
        }
    }
    Ok(())
}

/// Übernimmt einen alten Datenordner in den neuen. Bereits vorhandene Dateien im Ziel werden nie überschrieben.
/// Gleicher Ordner (Windows: `%APPDATA%\TRM-Craft` bleibt gleich) heißt: nur prüfen und sichern, nichts kopieren.
pub fn import_legacy(src: &Path, dst: &Path, backup_root: &Path, stamp: &str) -> Result<MigrationReport, MigrateError> {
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
    copy_tree(src, dst, &mut report)?;
    let merged = ServerFile::read(&dst.join("servers.json"))?;
    report.servers_imported = merged.servers.iter().map(|s| s.name.clone()).collect();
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

    #[test]
    fn imports_into_a_new_folder_without_overwriting() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let dst = d.path().join("neu");
        fs::create_dir_all(&dst).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dst.join("settings.json"), "{\"language\":\"en\"}").unwrap_or_else(|e| panic!("{e}"));
        let r = import_legacy(&src, &dst, &d.path().join("backups"), "t1").unwrap_or_else(|e| panic!("{e}"));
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
    fn same_folder_only_checks_and_backs_up() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let r = import_legacy(&src, &src, &d.path().join("b"), "t2").unwrap_or_else(|e| panic!("{e}"));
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
        assert!(import_legacy(&src, &dst, &d.path().join("b"), "t3").is_err());
        assert!(!dst.exists() && !d.path().join("b").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_never_followed() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let src = legacy(d.path());
        let secret = d.path().join("geheim");
        fs::create_dir_all(&secret).unwrap_or_else(|e| panic!("{e}"));
        fs::write(secret.join("passwort.txt"), "x").unwrap_or_else(|e| panic!("{e}"));
        std::os::unix::fs::symlink(&secret, src.join("servers").join("link")).unwrap_or_else(|e| panic!("{e}"));
        let dst = d.path().join("neu");
        let r = import_legacy(&src, &dst, &d.path().join("b"), "t4").unwrap_or_else(|e| panic!("{e}"));
        assert!(!dst.join("servers").join("link").exists());
        assert!(r.skipped.iter().any(|s| s.contains("Verknüpfung")));
    }
}
