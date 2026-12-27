//! Remote-API für die TRM-Seite. Dieses Crate enthält den Vertrag (Rollen, Sperrliste, Fehlercodes, Protokollversion),
//! der exakt dem Verhalten der Electron-Version (`docs/remote-api.md`) entsprechen muss.

pub mod guard;
pub mod protocol;
