use crate::Os;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Wer hält die Sperre auf dem gemeinsamen Datenordner (Dual-Boot)?
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockInfo {
    pub os: Os,
    pub host: String,
    pub pid: u32,
    pub started_ms: u64,
    /// Wird regelmäßig erneuert. Ein altes Lebenszeichen heißt: Das andere System ist abgestürzt oder aus.
    pub heartbeat_ms: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("Die Server-Daten werden gerade unter {os:?} auf „{host}“ benutzt. Beende dort zuerst die Server und TRM-Craft.")]
    HeldByOther { os: Os, host: String },
    #[error("Die Sperrdatei konnte nicht gelesen oder geschrieben werden: {0}")]
    Io(#[from] std::io::Error),
}

/// Sperre gegen gleichzeitige Nutzung eines gemeinsamen Datenordners durch Windows und Linux.
#[derive(Debug)]
pub struct DataLock {
    path: PathBuf,
    me: LockInfo,
}

/// Nach so langer Zeit ohne Lebenszeichen gilt die Sperre als verwaist.
pub const STALE_AFTER_MS: u64 = 90_000;

impl DataLock {
    /// Versucht die Sperre zu bekommen. `now_ms` kommt von außen (testbar).
    pub fn acquire(path: &Path, os: Os, host: &str, pid: u32, now_ms: u64) -> Result<DataLock, LockError> {
        let me = LockInfo {
            os,
            host: host.to_string(),
            pid,
            started_ms: now_ms,
            heartbeat_ms: now_ms,
        };
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(other) = serde_json::from_str::<LockInfo>(&text) {
                let mine = other.os == os && other.host == host && other.pid == pid;
                // `abs_diff`: Windows stellt die Uhr des PCs auf Ortszeit, Linux auf Weltzeit. Nach dem Wechsel kann das letzte
                // Lebenszeichen deshalb scheinbar Stunden in der Zukunft liegen; auch dann ist es keins.
                let stale = now_ms.abs_diff(other.heartbeat_ms) > STALE_AFTER_MS;
                if !mine && !stale {
                    return Err(LockError::HeldByOther {
                        os: other.os,
                        host: other.host,
                    });
                }
            }
            // Kaputte Datei oder verwaiste Sperre: übernehmen.
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(path, &me)?;
        Ok(DataLock {
            path: path.to_path_buf(),
            me,
        })
    }

    /// Lebenszeichen erneuern (alle paar Sekunden aufrufen).
    pub fn heartbeat(&mut self, now_ms: u64) -> Result<(), LockError> {
        self.me.heartbeat_ms = now_ms;
        write_atomic(&self.path, &self.me)?;
        Ok(())
    }

    /// Gibt die Sperre frei, aber nur, wenn sie noch uns gehört.
    pub fn release(self) -> Result<(), LockError> {
        if let Ok(text) = fs::read_to_string(&self.path) {
            if let Ok(cur) = serde_json::from_str::<LockInfo>(&text) {
                if cur.os == self.me.os && cur.host == self.me.host && cur.pid == self.me.pid {
                    fs::remove_file(&self.path)?;
                }
            }
        }
        Ok(())
    }

    /// Schaut nur nach, wer die Sperre hält (für die Anzeige).
    pub fn peek(path: &Path) -> Option<LockInfo> {
        serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
    }
}

fn write_atomic(path: &Path, info: &LockInfo) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(info).map_err(std::io::Error::other)?)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_system_is_refused_until_first_releases() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let f = d.path().join(".trm-lock.json");
        let win = DataLock::acquire(&f, Os::Windows, "PC", 10, 1_000).unwrap_or_else(|e| panic!("{e}"));
        match DataLock::acquire(&f, Os::Linux, "PC", 20, 2_000) {
            Err(LockError::HeldByOther { os, .. }) => assert_eq!(os, Os::Windows),
            other => panic!("erwartet HeldByOther, bekam {other:?}"),
        }
        win.release().unwrap_or_else(|e| panic!("{e}"));
        assert!(DataLock::acquire(&f, Os::Linux, "PC", 20, 3_000).is_ok());
    }

    #[test]
    fn stale_lock_of_a_crashed_system_is_taken_over() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let f = d.path().join("lock.json");
        let _w = DataLock::acquire(&f, Os::Windows, "PC", 10, 0).unwrap_or_else(|e| panic!("{e}"));
        assert!(DataLock::acquire(&f, Os::Linux, "PC", 20, STALE_AFTER_MS - 1).is_err());
        assert!(DataLock::acquire(&f, Os::Linux, "PC", 20, STALE_AFTER_MS + 1).is_ok());
    }

    #[test]
    fn heartbeat_keeps_the_lock_alive() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let f = d.path().join("lock.json");
        let mut w = DataLock::acquire(&f, Os::Windows, "PC", 10, 0).unwrap_or_else(|e| panic!("{e}"));
        w.heartbeat(80_000).unwrap_or_else(|e| panic!("{e}"));
        assert!(DataLock::acquire(&f, Os::Linux, "PC", 20, 120_000).is_err());
    }

    #[test]
    fn same_process_may_reacquire_and_garbage_is_ignored() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let f = d.path().join("lock.json");
        std::fs::write(&f, "kein json").unwrap_or_else(|e| panic!("{e}"));
        let a = DataLock::acquire(&f, Os::Linux, "PC", 5, 0).unwrap_or_else(|e| panic!("{e}"));
        assert!(DataLock::acquire(&f, Os::Linux, "PC", 5, 10).is_ok());
        drop(a);
        assert_eq!(DataLock::peek(&f).map(|l| l.pid), Some(5));
    }

    #[test]
    fn release_does_not_remove_a_foreign_lock() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let f = d.path().join("lock.json");
        let w = DataLock::acquire(&f, Os::Windows, "PC", 10, 0).unwrap_or_else(|e| panic!("{e}"));
        // Das andere System hat die verwaiste Sperre übernommen:
        let _l = DataLock::acquire(&f, Os::Linux, "PC", 20, STALE_AFTER_MS + 1).unwrap_or_else(|e| panic!("{e}"));
        w.release().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(DataLock::peek(&f).map(|l| l.os), Some(Os::Linux));
    }
}
