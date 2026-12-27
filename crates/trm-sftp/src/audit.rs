//! Verlauf aller Anmeldungen und Dateiänderungen: im Speicher (letzte 500) und als JSON-Zeilen in einer Datei.

use crate::{iso_now, lock};
use serde::Serialize;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const KEEP: usize = 500;
const MAX_FILE: u64 = 2_000_000;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub ts: String,
    pub kind: &'static str,
    pub user: String,
    pub ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub struct Audit {
    file: PathBuf,
    ring: Mutex<VecDeque<Entry>>,
}

impl Audit {
    pub fn new(file: PathBuf) -> Audit {
        Audit {
            file,
            ring: Mutex::default(),
        }
    }

    pub fn record(&self, mut e: Entry) {
        e.ts = iso_now();
        let mut ring = lock(&self.ring);
        // Protokollieren darf den Betrieb nie stören, deshalb ohne Fehlerbehandlung.
        if let Ok(line) = serde_json::to_string(&e) {
            let _ = self.append(&line);
        }
        ring.push_back(e);
        if ring.len() > KEEP {
            ring.pop_front();
        }
    }

    fn append(&self, line: &str) -> std::io::Result<()> {
        if let Some(d) = self.file.parent() {
            fs::create_dir_all(d)?;
        }
        if fs::metadata(&self.file).is_ok_and(|m| m.len() > MAX_FILE) {
            fs::rename(&self.file, self.file.with_extension("log.1"))?;
        }
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&self.file)?;
        writeln!(f, "{line}")
    }

    /// Neueste zuerst.
    pub fn recent(&self, limit: usize) -> Vec<Entry> {
        lock(&self.ring).iter().rev().take(limit).cloned().collect()
    }
}
