//! Was jedes System für sich selbst festhält: gewähltes System, Dual-Boot und der Ort des gemeinsamen Datenordners.
//! Liegt in `boot.json` im Einstellungsordner des Systems, nie im gemeinsamen Ordner: Dessen Pfad ist ja je System anders.

use crate::dirs::DirsError;
use crate::{AppDirs, DirsInput, Os};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "boot.json";
/// Kennzeichnet einen gemeinsamen Ordner. Fehlt die Datei, ist die Partition nicht eingebunden.
pub const MARK: &str = ".trm-shared.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Boot {
    /// Beim ersten Start gewähltes System.
    pub choice: Option<Os>,
    pub dual: bool,
    pub shared: Option<PathBuf>,
}

/// Wer den gemeinsamen Ordner zuletzt benutzt hat, je System.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Visit {
    pub host: String,
    pub version: String,
    pub last_ms: u64,
}

fn write(path: &Path, v: &impl Serialize) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(tmp, path)
}

fn read<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    let t = std::fs::read(path).ok();
    t.and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
}

impl Boot {
    pub fn load(config: &Path) -> Boot {
        read(&config.join(FILE))
    }
    pub fn save(&self, config: &Path) -> std::io::Result<()> {
        write(&config.join(FILE), self)
    }
}

pub fn visits(shared: &Path) -> BTreeMap<String, Visit> {
    read(&shared.join(MARK))
}

pub fn visit(shared: &Path, os: Os, v: Visit) -> std::io::Result<()> {
    let mut all = visits(shared);
    all.insert(os.folder().into(), v);
    write(&shared.join(MARK), &all)
}

/// Die Ordner für diesen Start. Ist der gemeinsame Ordner gerade nicht da, gelten die eigenen; die Oberfläche weist darauf hin.
pub fn resolve(os: Os, input: &DirsInput) -> Result<AppDirs, DirsError> {
    let own = AppDirs::compute(os, input)?;
    if input.shared_data_dir.is_some() {
        return Ok(own);
    }
    match Boot::load(&own.config).shared.filter(|p| p.join(MARK).is_file()) {
        None => Ok(own),
        // Java und andere Programme bleiben auf der eigenen Platte: exFAT kennt keine Verknüpfungen, und dort sind sie schneller.
        Some(p) => Ok(AppDirs { data: p, ..own }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_folder_counts_only_when_mounted() {
        let d = tempfile::tempdir().unwrap();
        let i = DirsInput {
            home: Some(d.path().join("home")),
            ..DirsInput::default()
        };
        let own = resolve(Os::Linux, &i).unwrap();
        let shared = d.path().join("mnt/TRM-Craft");
        let b = Boot {
            choice: Some(Os::Linux),
            dual: true,
            shared: Some(shared.clone()),
        };
        b.save(&own.config).unwrap();
        assert_eq!(Boot::load(&own.config), b);
        assert_eq!(resolve(Os::Linux, &i).unwrap(), own, "nicht eingebunden: eigene Ordner");
        std::fs::create_dir_all(&shared).unwrap();
        visit(&shared, Os::Windows, Visit::default()).unwrap();
        let now = resolve(Os::Linux, &i).unwrap();
        assert_eq!((now.data.clone(), now.tools), (shared.clone(), own.tools));
        visit(&shared, Os::Linux, Visit::default()).unwrap();
        assert_eq!(visits(&shared).len(), 2);
    }

    #[test]
    fn damaged_file_is_like_none() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(FILE), "{kaputt").unwrap();
        assert_eq!(Boot::load(d.path()), Boot::default());
    }
}
