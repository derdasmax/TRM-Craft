//! Remote-API für die TRM-Seite: Vertrag (Rollen, Sperrliste, Fehlercodes, Protokollversion), gekoppelte Geräte,
//! Uploads und der Server (REST und WebSocket). Alles muss exakt `docs/remote-api.md` entsprechen.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod devices;
pub mod guard;
pub mod protocol;
pub mod server;
pub mod share;
pub mod uploads;
