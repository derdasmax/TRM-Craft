//! Java finden, laden, prüfen: keine Admin- oder Root-Rechte nötig, alles pro Nutzer.
//! Die Java-Version kommt aus dem Mojang-Manifest (`javaVersion.majorVersion`); ohne Netz hilft eine eingebaute Tabelle.

pub mod archive;
pub mod select;

pub use select::{adoptium_assets_url, adoptium_jdk_url, fallback_major, major_from_version_json, pick_asset, Asset, JavaError};
