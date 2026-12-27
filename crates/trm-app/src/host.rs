//! Was nur die Hülle mit Fenster kann: Hinweise zeigen, Programme öffnen, Dateien auswählen. So bleibt der Rest ohne Fenster testbar.

use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct Filter {
    pub name: String,
    pub extensions: Vec<String>,
}

pub trait Host: Send + Sync {
    fn notify(&self, title: &str, body: &str);
    /// Öffnet eine Adresse im Browser (die Aufrufer prüfen sie vorher).
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn open_folder(&self, dir: &Path) -> Result<(), String>;
    fn copy(&self, text: &str) -> Result<(), String>;
    /// `None`: Der Nutzer hat abgebrochen.
    fn pick_file(&self, filters: &[Filter]) -> Option<PathBuf>;
    fn save_file(&self, name: &str, filters: &[Filter]) -> Option<PathBuf>;
    fn pick_folder(&self) -> Option<PathBuf>;
    fn relaunch(&self);
    /// Befehle, die Fenster oder Tray brauchen (`window.*`, `popup.*`, `tray.*`). `None`: gibt es hier nicht.
    fn desktop(&self, _command: &str, _args: &Value) -> Option<Result<Value, String>> {
        None
    }
}

/// Merkt sich nur, was angezeigt oder geöffnet worden wäre.
#[derive(Default)]
pub struct QuietHost(pub std::sync::Mutex<Vec<String>>);

impl QuietHost {
    fn note(&self, s: String) {
        crate::servers::lock(&self.0).push(s);
    }
}

impl Host for QuietHost {
    fn notify(&self, title: &str, body: &str) {
        self.note(format!("Hinweis: {title}: {body}"));
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.note(format!("Adresse: {url}"));
        Ok(())
    }
    fn open_folder(&self, dir: &Path) -> Result<(), String> {
        self.note(format!("Ordner: {}", dir.display()));
        Ok(())
    }
    fn copy(&self, text: &str) -> Result<(), String> {
        self.note(format!("Kopiert: {text}"));
        Ok(())
    }
    fn pick_file(&self, _: &[Filter]) -> Option<PathBuf> {
        None
    }
    fn save_file(&self, _: &str, _: &[Filter]) -> Option<PathBuf> {
        None
    }
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn relaunch(&self) {
        self.note("Neustart".into());
    }
}
