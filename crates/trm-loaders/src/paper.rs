use crate::{compare_versions_desc, require_https, safe_segment, Fetch, LoaderError, VersionInfo, VersionKind};
use serde::Deserialize;
use std::collections::BTreeMap;

const V3: &str = "https://fill.papermc.io/v3/projects";
const V2: &str = "https://api.papermc.io/v2/projects";

#[derive(Debug, Deserialize)]
struct V3Project {
    versions: BTreeMap<String, Vec<String>>,
}
#[derive(Debug, Deserialize)]
struct V2Project {
    versions: Vec<String>,
}
#[derive(Debug, Deserialize)]
struct V3Build {
    id: u64,
    channel: String,
    downloads: BTreeMap<String, V3Download>,
}
#[derive(Debug, Deserialize)]
struct V3Download {
    url: String,
    checksums: V3Sums,
}
#[derive(Debug, Deserialize)]
struct V3Sums {
    sha256: String,
}
#[derive(Debug, Deserialize)]
struct V2Builds {
    builds: Vec<V2Build>,
}
#[derive(Debug, Deserialize)]
struct V2Build {
    build: u64,
    channel: String,
    downloads: V2Downloads,
}
#[derive(Debug, Deserialize)]
struct V2Downloads {
    application: V2App,
}
#[derive(Debug, Deserialize)]
struct V2App {
    name: String,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBuild {
    pub build: String,
    pub url: String,
    pub sha256: String,
}

fn kind_of(id: &str) -> VersionKind {
    let l = id.to_lowercase();
    if l.contains("-pre") || l.contains("-rc") {
        VersionKind::Snapshot
    } else {
        VersionKind::Release
    }
}

fn to_infos(ids: Vec<String>) -> Vec<VersionInfo> {
    let mut seen: Vec<String> = Vec::new();
    for i in ids {
        if !seen.contains(&i) {
            seen.push(i);
        }
    }
    seen.sort_by(|a, b| compare_versions_desc(a, b));
    seen.into_iter().map(|id| VersionInfo { kind: kind_of(&id), id }).collect()
}

pub fn parse_versions_v3(json: &str) -> Result<Vec<VersionInfo>, LoaderError> {
    let p: V3Project = serde_json::from_str(json).map_err(|_| LoaderError::BadResponse("PaperMC"))?;
    Ok(to_infos(p.versions.into_values().flatten().collect()))
}
pub fn parse_versions_v2(json: &str) -> Result<Vec<VersionInfo>, LoaderError> {
    let p: V2Project = serde_json::from_str(json).map_err(|_| LoaderError::BadResponse("PaperMC"))?;
    Ok(to_infos(p.versions))
}

/// Neue Schnittstelle zuerst, bei Fehlern die alte: So überlebt TRM-Craft die Umstellung der PaperMC-API.
pub fn list_versions(project: &str, f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    if let Ok(v) = f
        .get(&format!("{V3}/{project}"))
        .map_err(|_| ())
        .and_then(|t| parse_versions_v3(&t).map_err(|_| ()))
    {
        return Ok(v);
    }
    parse_versions_v2(&f.get(&format!("{V2}/{project}")).map_err(|_| LoaderError::Unreachable("PaperMC"))?)
}

pub fn pick_v3(project: &str, version: &str, json: &str) -> Result<ResolvedBuild, LoaderError> {
    let none = || LoaderError::NoBuild {
        project: project.into(),
        version: version.into(),
    };
    let mut builds: Vec<V3Build> = serde_json::from_str(json).map_err(|_| LoaderError::BadResponse("PaperMC"))?;
    let stable = builds.iter().any(|b| b.channel == "STABLE");
    builds.retain(|b| !stable || b.channel == "STABLE");
    builds.sort_by_key(|b| std::cmp::Reverse(b.id));
    let pick = builds.into_iter().next().ok_or_else(none)?;
    let dl = pick
        .downloads
        .get("server:default")
        .or_else(|| pick.downloads.values().next())
        .ok_or_else(none)?;
    require_https(&dl.url)?;
    Ok(ResolvedBuild {
        build: pick.id.to_string(),
        url: dl.url.clone(),
        sha256: dl.checksums.sha256.to_lowercase(),
    })
}

pub fn pick_v2(project: &str, version: &str, json: &str) -> Result<ResolvedBuild, LoaderError> {
    let mut b = serde_json::from_str::<V2Builds>(json)
        .map_err(|_| LoaderError::BadResponse("PaperMC"))?
        .builds;
    let stable = b.iter().any(|x| x.channel == "default");
    b.retain(|x| !stable || x.channel == "default");
    b.sort_by_key(|x| std::cmp::Reverse(x.build));
    let pick = b.into_iter().next().ok_or(LoaderError::NoBuild {
        project: project.into(),
        version: version.into(),
    })?;
    let url = format!(
        "{V2}/{project}/versions/{version}/builds/{}/downloads/{}",
        pick.build, pick.downloads.application.name
    );
    Ok(ResolvedBuild {
        build: pick.build.to_string(),
        url,
        sha256: pick.downloads.application.sha256.to_lowercase(),
    })
}

/// Welches Java diese Version laut PaperMC mindestens braucht. Neue Velocity-Versionen heben es an, ohne dass Mojangs Liste davon weiß.
pub fn java_minimum(project: &str, version: &str, f: &dyn Fetch) -> Option<u32> {
    if !safe_segment(project) || !safe_segment(version) {
        return None;
    }
    let t = f.get(&format!("{V3}/{project}/versions/{version}")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&t).ok()?;
    let min = v.pointer("/version/java/version/minimum")?.as_u64()?;
    u32::try_from(min).ok().filter(|m| (8..100).contains(m))
}

pub fn resolve_build(project: &str, version: &str, f: &dyn Fetch) -> Result<ResolvedBuild, LoaderError> {
    if !safe_segment(project) || !safe_segment(version) {
        return Err(LoaderError::UnknownVersion(version.into()));
    }
    if let Ok(t) = f.get(&format!("{V3}/{project}/versions/{version}/builds")) {
        if let Ok(b) = pick_v3(project, version, &t) {
            return Ok(b);
        }
    }
    pick_v2(
        project,
        version,
        &f.get(&format!("{V2}/{project}/versions/{version}/builds"))
            .map_err(|_| LoaderError::BadResponse("PaperMC"))?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const P3: &str = r#"{"versions":{"1.21":["1.21.4","1.21.3","1.21.4-rc1"],"1.20":["1.20.6","1.20.4"]}}"#;
    const B3: &str = r#"[{"id":10,"channel":"ALPHA","downloads":{"server:default":{"name":"paper-10.jar","url":"https://fill-data.papermc.io/a","checksums":{"sha256":"AA"}}}},
        {"id":9,"channel":"STABLE","downloads":{"server:default":{"name":"paper-9.jar","url":"https://fill-data.papermc.io/b","checksums":{"sha256":"BB"}}}},
        {"id":8,"channel":"STABLE","downloads":{"other":{"name":"x","url":"https://x/c","checksums":{"sha256":"CC"}}}}]"#;
    const B2: &str = r#"{"builds":[{"build":5,"channel":"experimental","downloads":{"application":{"name":"paper-5.jar","sha256":"E5"}}},{"build":4,"channel":"default","downloads":{"application":{"name":"paper-4.jar","sha256":"D4"}}}]}"#;

    #[test]
    fn versions_sorted_deduped_with_prereleases_marked() {
        let v = parse_versions_v3(P3).unwrap();
        let ids: Vec<&str> = v.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["1.21.4", "1.21.4-rc1", "1.21.3", "1.20.6", "1.20.4"]);
        assert_eq!(v[1].kind, VersionKind::Snapshot);
        assert_eq!(v[0].kind, VersionKind::Release);
        assert_eq!(parse_versions_v2(r#"{"versions":["1.8.8","1.21","1.8.8"]}"#).unwrap().len(), 2);
    }

    #[test]
    fn reads_the_needed_java() {
        let u = format!("{V3}/velocity/versions/4.4.2-SNAPSHOT");
        let t = r#"{"version":{"id":"4.4.2-SNAPSHOT","java":{"version":{"minimum":25},"flags":{}}},"builds":[3]}"#;
        assert_eq!(
            java_minimum("velocity", "4.4.2-SNAPSHOT", &crate::testing::Map::new(&[(&u, t)])),
            Some(25)
        );
        assert_eq!(java_minimum("velocity", "../x", &crate::testing::Map::new(&[])), None);
    }

    #[test]
    fn prefers_the_newest_stable_build() {
        let b = pick_v3("paper", "1.21.4", B3).unwrap();
        assert_eq!((b.build.as_str(), b.sha256.as_str()), ("9", "bb"));
        assert!(b.url.starts_with("https://"));
        // Nur Vorabbauten vorhanden: dann der neueste davon.
        let only_alpha =
            r#"[{"id":3,"channel":"ALPHA","downloads":{"server:default":{"name":"p","url":"https://x/p","checksums":{"sha256":"11"}}}}]"#;
        assert_eq!(pick_v3("paper", "x", only_alpha).unwrap().build, "3");
    }

    #[test]
    fn old_api_fallback_builds_the_download_url() {
        let b = pick_v2("paper", "1.8.8", B2).unwrap();
        assert_eq!(b.build, "4");
        assert_eq!(
            b.url,
            "https://api.papermc.io/v2/projects/paper/versions/1.8.8/builds/4/downloads/paper-4.jar"
        );
    }

    #[test]
    fn empty_and_broken_answers_are_errors() {
        assert!(matches!(pick_v3("paper", "9", "[]"), Err(LoaderError::NoBuild { .. })));
        assert!(matches!(
            pick_v2("paper", "9", r#"{"builds":[]}"#),
            Err(LoaderError::NoBuild { .. })
        ));
        assert_eq!(parse_versions_v3("müll").err(), Some(LoaderError::BadResponse("PaperMC")));
        let http = B3.replace("https://fill-data.papermc.io/b", "http://fill-data.papermc.io/b");
        assert!(matches!(pick_v3("paper", "1", &http), Err(LoaderError::InsecureUrl(_))));
    }

    struct Mock(Vec<(String, String)>);
    impl Fetch for Mock {
        fn get(&self, url: &str) -> Result<String, String> {
            self.0
                .iter()
                .find(|(u, _)| u == url)
                .map(|(_, b)| b.clone())
                .ok_or_else(|| format!("404 {url}"))
        }
    }

    #[test]
    fn falls_back_to_v2_when_v3_is_gone_and_rejects_unsafe_names() {
        let f = Mock(vec![
            (
                "https://api.papermc.io/v2/projects/paper".into(),
                r#"{"versions":["1.21.4"]}"#.into(),
            ),
            ("https://api.papermc.io/v2/projects/paper/versions/1.21.4/builds".into(), B2.into()),
        ]);
        assert_eq!(list_versions("paper", &f).unwrap()[0].id, "1.21.4");
        assert_eq!(resolve_build("paper", "1.21.4", &f).unwrap().build, "4");
        assert!(resolve_build("paper", "../../etc/passwd", &f).is_err());
        assert!(resolve_build("pa per", "1.21.4", &f).is_err());
    }
}
