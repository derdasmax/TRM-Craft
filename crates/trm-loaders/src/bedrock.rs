//! Bedrock Dedicated Server: Mojang bietet nur die jeweils aktuelle Version an, für Windows und für Linux (Ubuntu, läuft auch auf Debian).

use crate::{require_https, Fetch, LoaderError};
use serde::Deserialize;

pub const LINKS_URL: &str = "https://net-secondary.web.minecraft-services.net/api/v1.0/download/links";

#[derive(Deserialize)]
struct Links {
    result: Inner,
}
#[derive(Deserialize)]
struct Inner {
    links: Vec<Link>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    download_type: String,
    download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBedrock {
    pub version: String,
    pub url: String,
}

pub fn resolve(windows: bool, f: &dyn Fetch) -> Result<ResolvedBedrock, LoaderError> {
    let t = f.get(LINKS_URL).map_err(|_| LoaderError::Unreachable("Minecraft Bedrock"))?;
    let l: Links = serde_json::from_str(&t).map_err(|_| LoaderError::BadResponse("Minecraft Bedrock"))?;
    let want = if windows { "serverBedrockWindows" } else { "serverBedrockLinux" };
    let link = l
        .result
        .links
        .into_iter()
        .find(|l| l.download_type == want)
        .ok_or(LoaderError::BadResponse("Minecraft Bedrock"))?;
    require_https(&link.download_url)?;
    let version = link
        .download_url
        .rsplit('/')
        .next()
        .and_then(|n| n.strip_prefix("bedrock-server-"))
        .and_then(|n| n.strip_suffix(".zip"))
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .ok_or(LoaderError::BadResponse("Minecraft Bedrock"))?
        .to_string();
    Ok(ResolvedBedrock {
        version,
        url: link.download_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn picks_the_download_for_the_system() {
        let f = Map::new(&[(
            LINKS_URL,
            r#"{"result":{"links":[
              {"downloadType":"serverBedrockWindows","downloadUrl":"https://www.minecraft.net/bedrockdedicatedserver/bin-win/bedrock-server-1.21.50.7.zip"},
              {"downloadType":"serverBedrockLinux","downloadUrl":"https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.21.50.7.zip"}]}}"#,
        )]);
        assert!(resolve(true, &f).unwrap().url.contains("bin-win"));
        let l = resolve(false, &f).unwrap();
        assert!(l.url.contains("bin-linux"));
        assert_eq!(l.version, "1.21.50.7");
    }
}
