//! Rückfall-Schutz: Startet eine neue Version mehrmals hintereinander nicht durch, kommt die letzte gute Version zurück.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_FAILED: u32 = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// Zuletzt gestartete Version.
    pub version: String,
    /// Letzte Version, die nachweislich lief.
    pub last_good_version: Option<String>,
    pub failed_starts: u32,
    /// Zurückgerollte Versionen: Sie werden nicht noch einmal installiert.
    pub bad_versions: Vec<String>,
    /// Von Hand verlassene Versionen: Sie kommen nicht von selbst wieder, lassen sich aber auswählen.
    pub left_versions: Vec<String>,
    /// Wird beim nächsten Start einmal gemeldet.
    pub rollback_notice: Option<String>,
}

pub struct Guard {
    file: PathBuf,
    version: String,
}

impl Guard {
    pub fn new(data: &Path, version: &str) -> Guard {
        Guard {
            file: data.join("guard.json"),
            version: version.into(),
        }
    }

    pub fn load(&self) -> State {
        let read = std::fs::read(&self.file).ok();
        read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, s: &State) {
        // Kann die Datei nicht geschrieben werden, fehlt nur der Schutz; starten soll die App trotzdem.
        let _ = crate::files::write_atomic(&self.file, serde_json::json!(s).to_string().as_bytes());
    }

    /// Bei jedem Start, bevor das Fenster aufgeht. Liefert die Version, zu der zurückgerollt werden soll.
    pub fn on_start(&self) -> Option<String> {
        let mut s = self.load();
        s.failed_starts = if s.version == self.version { s.failed_starts + 1 } else { 1 };
        s.version.clone_from(&self.version);
        // Wer eine verlassene Version wieder installiert, will sie behalten.
        s.left_versions.retain(|v| *v != self.version);
        let target = s
            .last_good_version
            .clone()
            .filter(|g| *g != self.version && s.failed_starts > MAX_FAILED);
        if target.is_some() {
            if !s.bad_versions.contains(&self.version) {
                s.bad_versions.push(self.version.clone());
            }
            s.failed_starts = 0;
            s.rollback_notice = Some(self.version.clone());
        }
        self.save(&s);
        target
    }

    /// `bad` ist beim Update nicht gestartet: nie wieder anbieten und beim nächsten Start melden.
    pub fn reject(&self, bad: &str) {
        let mut s = self.load();
        if !s.bad_versions.iter().any(|v| v == bad) {
            s.bad_versions.push(bad.into());
        }
        s.failed_starts = 0;
        s.version.clone_from(&self.version);
        s.rollback_notice = Some(bad.into());
        self.save(&s);
    }

    /// Die App lief lange genug oder wurde normal beendet.
    pub fn healthy(&self) {
        let mut s = self.load();
        s.failed_starts = 0;
        s.last_good_version = Some(self.version.clone());
        self.save(&s);
    }

    /// Version, von der zurückgerollt wurde (nur einmal).
    pub fn take_notice(&self) -> Option<String> {
        let mut s = self.load();
        let n = s.rollback_notice.take().filter(|n| *n != self.version);
        if n.is_some() {
            self.save(&s);
        }
        n
    }

    /// Der Nutzer holt eine ältere Version zurück und lässt diese hinter sich.
    pub fn leave(&self) {
        let mut s = self.load();
        if !s.left_versions.contains(&self.version) {
            s.left_versions.push(self.version.clone());
            self.save(&s);
        }
    }

    pub fn was_left(&self, version: &str) -> bool {
        self.load().left_versions.iter().any(|v| v == version)
    }

    pub fn is_bad(&self, version: &str) -> bool {
        self.load().bad_versions.iter().any(|v| v == version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_back_after_three_failed_starts() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (Guard::new(d.path(), "2.0.0"), Guard::new(d.path(), "2.1.0"));
        assert_eq!(old.on_start(), None);
        old.healthy();
        assert_eq!(old.load().last_good_version.as_deref(), Some("2.0.0"));
        for _ in 0..3 {
            assert_eq!(new.on_start(), None);
        }
        assert_eq!(new.on_start().as_deref(), Some("2.0.0"));
        assert!(old.is_bad("2.1.0") && !old.is_bad("2.0.0"));
        assert_eq!(old.on_start(), None);
        assert_eq!((old.take_notice().as_deref(), old.take_notice()), (Some("2.1.0"), None));
    }

    #[test]
    fn without_a_good_version_nothing_happens() {
        let d = tempfile::tempdir().unwrap();
        let g = Guard::new(d.path(), "2.0.0");
        (0..10).for_each(|_| assert_eq!(g.on_start(), None));
    }

    #[test]
    fn reads_the_electron_file() {
        let d = tempfile::tempdir().unwrap();
        let t = r#"{"version":"1.1.0","lastGoodVersion":"1.1.0","failedStarts":1,"badVersions":["1.0.9"],"rollbackNotice":null}"#;
        std::fs::write(d.path().join("guard.json"), t).unwrap();
        let g = Guard::new(d.path(), "2.0.0");
        assert_eq!(g.on_start(), None);
        assert!(g.is_bad("1.0.9") && g.load().last_good_version.as_deref() == Some("1.1.0"));
    }
}
