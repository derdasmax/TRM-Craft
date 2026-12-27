use crate::{require_https, Fetch, LoaderError, VersionInfo, VersionKind};
use serde::Deserialize;

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
/// Ältere Versionen als 1.2.5 haben kein Server-JAR zum Download.
const MIN_SERVER_DATE: &str = "2012-03-29";

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub latest: Latest,
    pub versions: Vec<Entry>,
}
#[derive(Debug, Deserialize)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}
#[derive(Debug, Deserialize)]
pub struct Entry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
}

#[derive(Debug, Deserialize)]
struct VersionJson {
    downloads: Downloads,
    #[serde(default, rename = "javaVersion")]
    java_version: Option<Java>,
}
#[derive(Debug, Deserialize)]
struct Downloads {
    #[serde(default)]
    server: Option<Server>,
}
#[derive(Debug, Deserialize)]
struct Server {
    url: String,
    sha1: String,
    size: u64,
}
#[derive(Debug, Deserialize)]
struct Java {
    #[serde(rename = "majorVersion")]
    major: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedVanilla {
    pub url: String,
    pub sha1: String,
    pub size: u64,
    pub java_major: u32,
}

pub fn parse_manifest(json: &str) -> Result<Manifest, LoaderError> {
    serde_json::from_str(json).map_err(|_| LoaderError::BadResponse("Mojang"))
}

pub fn list_from_manifest(m: &Manifest, include_snapshots: bool) -> Vec<VersionInfo> {
    m.versions
        .iter()
        .filter(|v| (v.kind == "release" || (include_snapshots && v.kind == "snapshot")) && v.release_time.as_str() >= MIN_SERVER_DATE)
        .map(|v| VersionInfo {
            id: v.id.clone(),
            kind: if v.kind == "release" {
                VersionKind::Release
            } else {
                VersionKind::Snapshot
            },
        })
        .collect()
}

pub fn resolve_from_json(version: &str, json: &str) -> Result<ResolvedVanilla, LoaderError> {
    let v: VersionJson = serde_json::from_str(json).map_err(|_| LoaderError::BadResponse("Mojang"))?;
    let s = v
        .downloads
        .server
        .ok_or_else(|| LoaderError::NoServerDownload(version.to_string()))?;
    require_https(&s.url)?;
    Ok(ResolvedVanilla {
        url: s.url,
        sha1: s.sha1.to_lowercase(),
        size: s.size,
        java_major: v.java_version.map_or(8, |j| j.major),
    })
}

pub fn resolve_vanilla(version: &str, f: &dyn Fetch) -> Result<ResolvedVanilla, LoaderError> {
    let manifest = parse_manifest(&f.get(MANIFEST_URL).map_err(|_| LoaderError::BadResponse("Mojang"))?)?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == version)
        .ok_or_else(|| LoaderError::UnknownVersion(version.to_string()))?;
    require_https(&entry.url)?;
    resolve_from_json(version, &f.get(&entry.url).map_err(|_| LoaderError::BadResponse("Mojang"))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const MANIFEST: &str = r#"{"latest":{"release":"1.21.4","snapshot":"25w02a"},"versions":[
      {"id":"25w02a","type":"snapshot","url":"https://piston-meta.mojang.com/v1/packages/a/25w02a.json","releaseTime":"2025-01-08T12:00:00+00:00"},
      {"id":"1.21.4","type":"release","url":"https://piston-meta.mojang.com/v1/packages/b/1.21.4.json","releaseTime":"2024-12-03T10:00:00+00:00"},
      {"id":"1.2.5","type":"release","url":"https://piston-meta.mojang.com/v1/packages/c/1.2.5.json","releaseTime":"2012-03-29T00:00:00+00:00"},
      {"id":"1.2.4","type":"release","url":"https://piston-meta.mojang.com/v1/packages/d/1.2.4.json","releaseTime":"2012-03-21T00:00:00+00:00"},
      {"id":"b1.7.3","type":"old_beta","url":"https://piston-meta.mojang.com/v1/packages/e/b1.7.3.json","releaseTime":"2011-07-01T00:00:00+00:00"}]}"#;
    const VJSON: &str = r#"{"id":"1.21.4","downloads":{"server":{"url":"https://piston-data.mojang.com/v1/objects/AB12/server.jar","sha1":"AB12CD","size":55000000}},"javaVersion":{"component":"java-runtime-delta","majorVersion":21}}"#;

    struct Mock(BTreeMap<&'static str, &'static str>);
    impl Fetch for Mock {
        fn get(&self, url: &str) -> Result<String, String> {
            self.0.get(url).map(|s| (*s).to_string()).ok_or_else(|| format!("404 {url}"))
        }
    }

    #[test]
    fn lists_releases_and_optionally_snapshots_without_too_old_versions() {
        let m = parse_manifest(MANIFEST).unwrap();
        let r: Vec<String> = list_from_manifest(&m, false).into_iter().map(|v| v.id).collect();
        assert_eq!(r, vec!["1.21.4", "1.2.5"]);
        let s: Vec<String> = list_from_manifest(&m, true).into_iter().map(|v| v.id).collect();
        assert_eq!(s, vec!["25w02a", "1.21.4", "1.2.5"]);
        assert_eq!(m.latest.release, "1.21.4");
    }

    #[test]
    fn resolves_the_server_download_with_java_version() {
        let f = Mock(BTreeMap::from([
            (MANIFEST_URL, MANIFEST),
            ("https://piston-meta.mojang.com/v1/packages/b/1.21.4.json", VJSON),
        ]));
        let r = resolve_vanilla("1.21.4", &f).unwrap();
        assert_eq!((r.java_major, r.size), (21, 55_000_000));
        assert_eq!(r.sha1, "ab12cd");
        assert_eq!(resolve_vanilla("9.9.9", &f), Err(LoaderError::UnknownVersion("9.9.9".into())));
    }

    #[test]
    fn missing_server_download_and_insecure_links_are_errors() {
        assert!(matches!(
            resolve_from_json("1.2.4", r#"{"downloads":{}}"#),
            Err(LoaderError::NoServerDownload(_))
        ));
        let http = VJSON.replace("https://piston-data", "http://piston-data");
        assert!(matches!(resolve_from_json("1.21.4", &http), Err(LoaderError::InsecureUrl(_))));
        assert_eq!(resolve_from_json("x", "{}").err(), Some(LoaderError::BadResponse("Mojang")));
    }

    #[test]
    fn old_versions_without_java_info_default_to_java_8() {
        let j = r#"{"downloads":{"server":{"url":"https://x/s.jar","sha1":"aa","size":1}}}"#;
        assert_eq!(resolve_from_json("1.8", j).unwrap().java_major, 8);
    }
}
