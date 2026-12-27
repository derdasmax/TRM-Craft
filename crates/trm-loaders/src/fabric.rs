//! Fabric und Quilt: beide bieten dieselbe Art von Versionsverzeichnis.

use crate::{safe_segment, Fetch, LoaderError, VersionInfo, VersionKind};
use serde::Deserialize;

pub const FABRIC: &str = "https://meta.fabricmc.net/v2";
pub const QUILT: &str = "https://meta.quiltmc.org/v3";

/// Quilt liefert bei Loader und Installer kein `stable`-Feld. Fehlt es, gilt der Eintrag als stabil.
#[derive(Debug, Deserialize)]
struct Entry {
    version: String,
    #[serde(default = "yes")]
    stable: bool,
}
fn yes() -> bool {
    true
}

fn entries(name: &'static str, url: &str, f: &dyn Fetch) -> Result<Vec<Entry>, LoaderError> {
    let t = f.get(url).map_err(|_| LoaderError::Unreachable(name))?;
    serde_json::from_str(&t).map_err(|_| LoaderError::BadResponse(name))
}

fn first_stable(v: &[Entry]) -> Option<String> {
    v.iter().find(|e| e.stable).or(v.first()).map(|e| e.version.clone())
}

fn games(name: &'static str, base: &str, f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    Ok(entries(name, &format!("{base}/versions/game"), f)?
        .into_iter()
        .filter(|e| e.stable)
        .map(|e| VersionInfo {
            id: e.version,
            kind: VersionKind::Release,
        })
        .collect())
}

pub fn list_fabric(f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    games("Fabric", FABRIC, f)
}
pub fn list_quilt(f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    games("Quilt", QUILT, f)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFabric {
    pub url: String,
    pub loader: String,
}

pub fn resolve_fabric(mc: &str, pinned: Option<&str>, f: &dyn Fetch) -> Result<ResolvedFabric, LoaderError> {
    let none = || LoaderError::NoBuild {
        project: "Fabric".into(),
        version: mc.into(),
    };
    let loader = match pinned {
        Some(p) => p.to_string(),
        None => first_stable(&entries("Fabric", &format!("{FABRIC}/versions/loader"), f)?).ok_or_else(none)?,
    };
    let installer = first_stable(&entries("Fabric", &format!("{FABRIC}/versions/installer"), f)?).ok_or_else(none)?;
    if ![mc, &loader, &installer].iter().all(|s| safe_segment(s)) {
        return Err(none());
    }
    Ok(ResolvedFabric {
        url: format!("{FABRIC}/versions/loader/{mc}/{loader}/{installer}/server/jar"),
        loader,
    })
}

/// Quilt liefert nur einen Installer, der den Server einrichtet.
pub fn quilt_installer_url(f: &dyn Fetch) -> Result<String, LoaderError> {
    let v = first_stable(&entries("Quilt", &format!("{QUILT}/versions/installer"), f)?)
        .filter(|v| safe_segment(v))
        .ok_or(LoaderError::BadResponse("Quilt"))?;
    Ok(format!(
        "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/{v}/quilt-installer-{v}.jar"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn picks_stable_loader_and_builds_the_url() {
        let f = Map::new(&[
            (
                "https://meta.fabricmc.net/v2/versions/loader",
                r#"[{"version":"0.17.0-beta","stable":false},{"version":"0.16.9","stable":true}]"#,
            ),
            (
                "https://meta.fabricmc.net/v2/versions/installer",
                r#"[{"version":"1.0.1","stable":true}]"#,
            ),
            (
                "https://meta.fabricmc.net/v2/versions/game",
                r#"[{"version":"25w01a","stable":false},{"version":"1.21.4","stable":true}]"#,
            ),
        ]);
        let r = resolve_fabric("1.21.4", None, &f).unwrap();
        assert_eq!(r.loader, "0.16.9");
        assert_eq!(r.url, "https://meta.fabricmc.net/v2/versions/loader/1.21.4/0.16.9/1.0.1/server/jar");
        assert_eq!(resolve_fabric("1.21.4", Some("0.15.0"), &f).unwrap().loader, "0.15.0");
        assert!(resolve_fabric("1.21.4", Some("../x"), &f).is_err());
        assert_eq!(list_fabric(&f).unwrap().len(), 1);
    }

    #[test]
    fn quilt_without_stable_field() {
        let f = Map::new(&[("https://meta.quiltmc.org/v3/versions/installer", r#"[{"version":"0.12.1"}]"#)]);
        assert!(quilt_installer_url(&f).unwrap().ends_with("/0.12.1/quilt-installer-0.12.1.jar"));
    }
}
