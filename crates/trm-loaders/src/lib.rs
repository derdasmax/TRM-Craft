//! Server-Software: welche Versionen es gibt und woher das Programm kommt.
//! Dieses Crate wertet nur die Antworten der Anbieter aus (reine Funktionen, mit Beispielantworten getestet).
//! Das Herunterladen übernimmt der Downloader mit Prüfsumme; die Antworten kommen über das Trait [`Fetch`].

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod bedrock;
pub mod fabric;
pub mod forge;
pub mod geyser;
pub mod info;
pub mod mojang;
pub mod paper;
pub mod pocketmine;
pub mod purpur;

use serde::Serialize;
use std::cmp::Ordering;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LoaderError {
    #[error("{0} ist gerade nicht erreichbar. Prüfe deine Internetverbindung.")]
    Unreachable(&'static str),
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

/// Ob die Angabe nur aus harmlosen Zeichen besteht (sie landet in einer Adresse).
pub fn safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 60
        && !s.contains("..")
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

/// Vergleicht Versionen wie 1.21.4 oder 26.4-rc-2 (neueste zuerst). Ein Release steht immer vor seinen Vorabversionen,
/// und ein Release-Candidate mit höherer Nummer vor einem mit niedrigerer.
pub fn compare_versions_desc(a: &str, b: &str) -> Ordering {
    fn split(s: &str) -> (Vec<u64>, Option<Vec<u64>>) {
        let lower = s.to_lowercase();
        let (base, pre) = match lower.find(['-', '+']) {
            Some(i) => (&lower[..i], Some(&lower[i + 1..])),
            None => (lower.as_str(), None),
        };
        let nums = |t: &str| {
            t.split(|c: char| !c.is_ascii_digit())
                .filter(|x| !x.is_empty())
                .map(|x| x.parse::<u64>().unwrap_or(0))
                .collect::<Vec<_>>()
        };
        (nums(base), pre.map(nums))
    }
    let ((na, pa), (nb, pb)) = (split(a), split(b));
    for i in 0..na.len().max(nb.len()) {
        let (x, y) = (na.get(i).copied().unwrap_or(0), nb.get(i).copied().unwrap_or(0));
        if x != y {
            return y.cmp(&x);
        }
    }
    match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => y.cmp(&x),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeMap;
    pub struct Map(BTreeMap<String, String>);
    impl Map {
        pub fn new(e: &[(&str, &str)]) -> Map {
            Map(e.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
        }
    }
    impl crate::Fetch for Map {
        fn get(&self, url: &str) -> Result<String, String> {
            self.0.get(url).cloned().ok_or_else(|| format!("404 {url}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_versions_numerically_newest_first() {
        let mut v = vec!["1.9", "1.21.4", "1.21", "1.8.9", "1.21.10", "1.21.2"];
        v.sort_by(|a, b| compare_versions_desc(a, b));
        assert_eq!(v, vec!["1.21.10", "1.21.4", "1.21.2", "1.21", "1.9", "1.8.9"]);
        let mut r = vec!["26.4-rc-1", "26.4", "26.4.1", "26.4-rc-2", "26.3"];
        r.sort_by(|a, b| compare_versions_desc(a, b));
        assert_eq!(r, vec!["26.4.1", "26.4", "26.4-rc-2", "26.4-rc-1", "26.3"]);
    }

    #[test]
    fn only_https() {
        assert!(require_https("https://x").is_ok());
        assert!(require_https("http://x").is_err());
        assert!(require_https("file:///etc/passwd").is_err());
    }
}
