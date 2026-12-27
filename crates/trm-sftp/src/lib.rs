//! Eingebauter SFTP-Server: Benutzer sehen nur die Server-Ordner, die für sie freigegeben sind. Keine Shell, keine Befehle.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod audit;
mod files;
pub mod guard;
pub mod keys;
pub mod proxy;
pub mod server;
pub mod users;
pub mod vfs;

use std::sync::{Mutex, MutexGuard, PoisonError};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
