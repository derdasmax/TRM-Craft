//! Laden und Installieren von Updates über den Tauri-Updater. Jede Datei muss zum öffentlichen Schlüssel passen, sonst wird sie verworfen.

use crate::HANDLE;
use std::sync::{Mutex, PoisonError};
use tauri::Url;
use tauri_plugin_updater::{Update, UpdaterExt};
use trm_app::updater::{Found, Updates};

/// Der öffentliche Schlüssel kommt beim Bauen aus der Umgebung (siehe `.github/workflows/release.yml`).
pub const PUBKEY: Option<&str> = option_env!("TRM_UPDATE_PUBKEY");

#[derive(Default)]
pub struct TauriUpdates {
    found: Mutex<Option<Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Updates for TauriUpdates {
    fn find(&self, manifest: &str, any: bool) -> Result<Option<Found>, String> {
        let key = PUBKEY
            .filter(|k| !k.is_empty())
            .ok_or("Diese App wurde ohne Update-Schlüssel gebaut.")?;
        let app = HANDLE.get().ok_or("Die App ist noch nicht bereit.")?;
        let url: Url = manifest.parse().map_err(|_| "Ungültige Adresse.")?;
        let mut b = app.updater_builder().pubkey(key).endpoints(vec![url]).map_err(|e| e.to_string())?;
        if any {
            b = b.version_comparator(|current, update| update.version != current);
        }
        let updater = b.build().map_err(|e| e.to_string())?;
        let found = tauri::async_runtime::block_on(updater.check()).map_err(|e| e.to_string())?;
        let out = found.as_ref().map(|u| Found {
            version: u.version.clone(),
            notes: u.body.clone().unwrap_or_default(),
        });
        *lock(&self.found) = found;
        *lock(&self.bytes) = None;
        Ok(out)
    }

    fn download(&self, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
        let u = lock(&self.found).clone().ok_or("Es ist kein Update ausgewählt.")?;
        let mut got = 0;
        let part = |n: usize, all: Option<u64>| {
            got += n as u64;
            progress(got, all);
        };
        let b = tauri::async_runtime::block_on(u.download(part, || {})).map_err(|e| e.to_string())?;
        *lock(&self.bytes) = Some(b);
        Ok(())
    }

    fn install(&self, relaunch: bool) -> Result<(), String> {
        let u = lock(&self.found).clone().ok_or("Es ist kein Update ausgewählt.")?;
        let b = lock(&self.bytes);
        let b = b.as_ref().ok_or("Das Update ist noch nicht geladen.")?;
        u.restart_after_install(relaunch).install(b).map_err(|e| e.to_string())
    }

    /// Ein .deb braucht das Passwort. Beim Beenden soll keine Abfrage aufgehen.
    fn silent(&self) -> bool {
        trm_platform::WINDOWS || std::env::var_os("APPIMAGE").is_some()
    }
}
