//! Geyser und Floodgate: Damit treten Bedrock-Spieler (Handy, Konsole, Windows) einem Java-Server bei.

use crate::{Fetch, LoaderError};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Build {
    downloads: BTreeMap<String, Download>,
}
#[derive(Deserialize)]
struct Download {
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedGeyser {
    pub url: String,
    pub sha256: String,
}

/// `project` ist `geyser` oder `floodgate`.
pub fn resolve(project: &str, f: &dyn Fetch) -> Result<ResolvedGeyser, LoaderError> {
    let base = format!("https://download.geysermc.org/v2/projects/{project}/versions/latest/builds/latest");
    let t = f.get(&base).map_err(|_| LoaderError::Unreachable("GeyserMC"))?;
    let b: Build = serde_json::from_str(&t).map_err(|_| LoaderError::BadResponse("GeyserMC"))?;
    let d = b.downloads.get("spigot").ok_or(LoaderError::BadResponse("GeyserMC"))?;
    Ok(ResolvedGeyser {
        url: format!("{base}/downloads/spigot"),
        sha256: d.sha256.clone(),
    })
}

/// Woran TRM-Craft seine eigene Konfiguration erkennt (nur die wird später angepasst).
pub const CONFIG_MARK: &str = "Von TRM-Craft erzeugt";

/// Minimale Konfiguration: Bedrock-Port, Weiterleitung an den Java-Server, Anmeldung über Floodgate.
pub fn config(bedrock_port: u16, java_port: u16) -> String {
    format!(
        "# {CONFIG_MARK}. Alle anderen Werte nutzen Geysers Standard.\nbedrock:\n  port: {bedrock_port}\n  clone-remote-port: false\nremote:\n  address: auto\n  port: {java_port}\n  auth-type: floodgate\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn resolves_the_spigot_build() {
        let base = "https://download.geysermc.org/v2/projects/geyser/versions/latest/builds/latest";
        let f = Map::new(&[(base, r#"{"downloads":{"spigot":{"name":"Geyser-Spigot.jar","sha256":"cd"}}}"#)]);
        let r = resolve("geyser", &f).unwrap();
        assert_eq!(r.sha256, "cd");
        assert_eq!(r.url, format!("{base}/downloads/spigot"));
        assert!(config(19132, 25565).contains("port: 19132"));
    }
}
