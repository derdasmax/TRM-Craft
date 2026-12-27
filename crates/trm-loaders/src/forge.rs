//! Forge und NeoForge: Beide liefern einen Installer, der den Server einrichtet.

use crate::{compare_versions_desc, safe_segment, Fetch, LoaderError, VersionInfo, VersionKind};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const PROMOS_URL: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
pub const NEO_URL: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";

#[derive(Deserialize)]
struct Promos {
    promos: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct NeoVersions {
    versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInstaller {
    pub version: String,
    pub url: String,
}

fn sorted(set: BTreeSet<String>) -> Vec<VersionInfo> {
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by(|a, b| compare_versions_desc(a, b));
    v.into_iter()
        .map(|id| VersionInfo {
            id,
            kind: VersionKind::Release,
        })
        .collect()
}

fn plain_version(v: &str) -> bool {
    v.contains('.') && v.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn promos(f: &dyn Fetch) -> Result<BTreeMap<String, String>, LoaderError> {
    let t = f.get(PROMOS_URL).map_err(|_| LoaderError::Unreachable("Forge"))?;
    serde_json::from_str::<Promos>(&t)
        .map(|p| p.promos)
        .map_err(|_| LoaderError::BadResponse("Forge"))
}

pub fn list_forge(f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    Ok(sorted(
        promos(f)?
            .keys()
            .filter_map(|k| k.strip_suffix("-latest").or_else(|| k.strip_suffix("-recommended")))
            .filter(|v| plain_version(v))
            .map(str::to_string)
            .collect(),
    ))
}

/// Bevorzugt die empfohlene Version, sonst die neueste.
pub fn resolve_forge(mc: &str, pinned: Option<&str>, f: &dyn Fetch) -> Result<ResolvedInstaller, LoaderError> {
    let none = || LoaderError::NoBuild {
        project: "Forge".into(),
        version: mc.into(),
    };
    let v = match pinned {
        Some(p) => p.to_string(),
        None => {
            let p = promos(f)?;
            p.get(&format!("{mc}-recommended"))
                .or_else(|| p.get(&format!("{mc}-latest")))
                .cloned()
                .ok_or_else(none)?
        }
    };
    if !safe_segment(mc) || !safe_segment(&v) {
        return Err(none());
    }
    Ok(ResolvedInstaller {
        url: format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{mc}-{v}/forge-{mc}-{v}-installer.jar"),
        version: v,
    })
}

/// NeoForge 21.1.77 gehört zu Minecraft 1.21.1 und 21.0.x zu 1.21. Seit der Jahreszählung hat NeoForge vier Stellen:
/// 26.1.0.x gehört zu 26.1 und 26.1.2.x zu 26.1.2.
pub fn neoforge_to_mc(v: &str) -> Option<String> {
    let base = v.split(['-', '+']).next()?;
    let n: Vec<u32> = base.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match n[..] {
        [a, b, c, _] if a >= 26 => Some(if c == 0 { format!("{a}.{b}") } else { format!("{a}.{b}.{c}") }),
        // „0.25w14craftmine“ und Ähnliches ist keine echte Version.
        [a, b, _] if (20..26).contains(&a) => Some(if b == 0 { format!("1.{a}") } else { format!("1.{a}.{b}") }),
        _ => None,
    }
}

fn stable(v: &str) -> bool {
    let l = v.to_lowercase();
    !["-beta", "-alpha", "-rc"].iter().any(|p| l.contains(p))
}

fn neo_versions(f: &dyn Fetch) -> Result<Vec<String>, LoaderError> {
    let t = f.get(NEO_URL).map_err(|_| LoaderError::Unreachable("NeoForge"))?;
    serde_json::from_str::<NeoVersions>(&t)
        .map(|n| n.versions)
        .map_err(|_| LoaderError::BadResponse("NeoForge"))
}

pub fn list_neoforge(f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    Ok(sorted(
        neo_versions(f)?
            .iter()
            .filter(|v| stable(v))
            .filter_map(|v| neoforge_to_mc(v))
            .collect(),
    ))
}

pub fn resolve_neoforge(mc: &str, pinned: Option<&str>, f: &dyn Fetch) -> Result<ResolvedInstaller, LoaderError> {
    let none = || LoaderError::NoBuild {
        project: "NeoForge".into(),
        version: mc.into(),
    };
    let v = match pinned {
        Some(p) => p.to_string(),
        None => {
            let mut c: Vec<String> = neo_versions(f)?
                .into_iter()
                .filter(|v| stable(v) && neoforge_to_mc(v).as_deref() == Some(mc))
                .collect();
            c.sort_by(|a, b| compare_versions_desc(a, b));
            c.into_iter().next().ok_or_else(none)?
        }
    };
    if !safe_segment(&v) {
        return Err(none());
    }
    Ok(ResolvedInstaller {
        url: format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{v}/neoforge-{v}-installer.jar"),
        version: v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn forge_prefers_recommended() {
        let f = Map::new(&[(
            PROMOS_URL,
            r#"{"promos":{"1.20.1-latest":"47.3.12","1.20.1-recommended":"47.3.0","1.21.4-latest":"54.0.6","1.7.10_pre4-latest":"1"}}"#,
        )]);
        let ids: Vec<String> = list_forge(&f).unwrap().into_iter().map(|v| v.id).collect();
        assert_eq!(ids, ["1.21.4", "1.20.1"]);
        let r = resolve_forge("1.20.1", None, &f).unwrap();
        assert_eq!(r.version, "47.3.0");
        assert!(r.url.ends_with("/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar"));
        assert!(resolve_forge("1.5", None, &f).is_err());
        assert!(resolve_forge("1.5", Some("a/b"), &f).is_err());
    }

    #[test]
    fn neoforge_versions_map_to_minecraft_versions() {
        for (n, m) in [
            ("21.1.77", Some("1.21.1")),
            ("21.0.10", Some("1.21")),
            ("20.4.237", Some("1.20.4")),
            ("26.1.0.7", Some("26.1")),
            ("26.4.1.3", Some("26.4.1")),
            ("0.25w14craftmine.3", None),
        ] {
            assert_eq!(neoforge_to_mc(n).as_deref(), m, "{n}");
        }
        let f = Map::new(&[(
            NEO_URL,
            r#"{"versions":["21.1.9","21.1.77","21.4.1-beta","26.1.0.2-beta","26.1.0.1"]}"#,
        )]);
        let ids: Vec<String> = list_neoforge(&f).unwrap().into_iter().map(|v| v.id).collect();
        assert_eq!(ids, ["26.1", "1.21.1"]);
        assert_eq!(resolve_neoforge("1.21.1", None, &f).unwrap().version, "21.1.77");
        assert!(resolve_neoforge("1.21.4", None, &f).is_err());
    }
}
