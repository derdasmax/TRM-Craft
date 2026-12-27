//! Server-Software: welche Versionen es gibt und woher das Programm kommt.
//! Dieses Crate wertet nur die Antworten der Anbieter aus (reine Funktionen, mit Beispielantworten getestet).
//! Das Herunterladen übernimmt der Downloader mit Prüfsumme; die Antworten kommen über das Trait [`Fetch`].

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod mojang;
pub mod paper;

use serde::Serialize;
use std::cmp::Ordering;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LoaderError {
    #[error("Die Antwort von {0} ist nicht lesbar.")]
    BadResponse(&'static str),
    #[error("Unbekannte Minecraft-Version: {0}")]
    UnknownVersion(String),
    #[error("Für {0} gibt es keinen Server-Download.")]
    NoServerDownload(String),
    #[error("Kein Build für {project} {version}.")]
    NoBuild { project: String, version: String },
    #[error("Die Adresse {0} ist nicht erlaubt (nur https).")]
    InsecureUrl(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionKind {
    Release,
    Snapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: VersionKind,
}

/// Holt Text von einer Adresse. Echte Umsetzung und Test-Attrappe teilen sich diese Schnittstelle.
pub trait Fetch {
    fn get(&self, url: &str) -> Result<String, String>;
}

/// Nur https ist erlaubt; sonst könnte eine manipulierte Antwort auf Klartext-Adressen umleiten.
pub fn require_https(url: &str) -> Result<(), LoaderError> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(LoaderError::InsecureUrl(url.to_string()))
    }
}

/// Vergleicht Versionen wie 1.21.4 numerisch (neueste zuerst).
pub fn compare_versions_desc(a: &str, b: &str) -> Ordering {
    let parse = |s: &str| s.split(['.', '-']).map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y {
            return y.cmp(&x);
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_versions_numerically_newest_first() {
        let mut v = vec!["1.9", "1.21.4", "1.21", "1.8.9", "1.21.10", "1.21.2"];
        v.sort_by(|a, b| compare_versions_desc(a, b));
        assert_eq!(v, vec!["1.21.10", "1.21.4", "1.21.2", "1.21", "1.9", "1.8.9"]);
    }

    #[test]
    fn only_https() {
        assert!(require_https("https://x").is_ok());
        assert!(require_https("http://x").is_err());
        assert!(require_https("file:///etc/passwd").is_err());
    }
}
