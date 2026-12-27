use crate::{compare_versions_desc, safe_segment, Fetch, LoaderError, VersionInfo, VersionKind};
use serde::Deserialize;

const API: &str = "https://api.purpurmc.org/v2/purpur";

#[derive(Deserialize)]
struct Project {
    versions: Vec<String>,
}
#[derive(Deserialize)]
struct Version {
    builds: Builds,
}
#[derive(Deserialize)]
struct Builds {
    latest: String,
}
#[derive(Deserialize)]
struct Build {
    md5: String,
}

fn get<T: serde::de::DeserializeOwned>(f: &dyn Fetch, url: &str) -> Result<T, LoaderError> {
    let t = f.get(url).map_err(|_| LoaderError::Unreachable("Purpur"))?;
    serde_json::from_str(&t).map_err(|_| LoaderError::BadResponse("Purpur"))
}

pub fn list_versions(f: &dyn Fetch) -> Result<Vec<VersionInfo>, LoaderError> {
    let mut v = get::<Project>(f, API)?.versions;
    v.sort_by(|a, b| compare_versions_desc(a, b));
    Ok(v.into_iter()
        .map(|id| VersionInfo {
            id,
            kind: VersionKind::Release,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPurpur {
    pub build: String,
    pub url: String,
    pub md5: String,
}

pub fn resolve(version: &str, f: &dyn Fetch) -> Result<ResolvedPurpur, LoaderError> {
    let none = || LoaderError::NoBuild {
        project: "Purpur".into(),
        version: version.into(),
    };
    if !safe_segment(version) {
        return Err(none());
    }
    let build = get::<Version>(f, &format!("{API}/{version}"))?.builds.latest;
    if !safe_segment(&build) {
        return Err(none());
    }
    let md5 = get::<Build>(f, &format!("{API}/{version}/{build}"))?.md5;
    Ok(ResolvedPurpur {
        url: format!("{API}/{version}/{build}/download"),
        build,
        md5,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn resolves_the_latest_build() {
        let f = Map::new(&[
            ("https://api.purpurmc.org/v2/purpur", r#"{"versions":["1.20.1","1.21.4"]}"#),
            (
                "https://api.purpurmc.org/v2/purpur/1.21.4",
                r#"{"builds":{"latest":"2400","all":["2400"]}}"#,
            ),
            (
                "https://api.purpurmc.org/v2/purpur/1.21.4/2400",
                r#"{"result":"SUCCESS","md5":"ab"}"#,
            ),
        ]);
        assert_eq!(list_versions(&f).unwrap()[0].id, "1.21.4");
        let r = resolve("1.21.4", &f).unwrap();
        assert_eq!((r.build.as_str(), r.md5.as_str()), ("2400", "ab"));
        assert!(r.url.ends_with("/1.21.4/2400/download"));
        assert_eq!(resolve("../x", &f).unwrap_err().to_string(), "Kein Build für Purpur ../x.");
    }
}
