//! PocketMine-MP: Bedrock-Server in PHP. Läuft als eine Datei (`PocketMine-MP.phar`) mit einem eigenen PHP des Projekts.

use crate::{Fetch, LoaderError};
use serde::Deserialize;

/// Beschreibung der neuesten Veröffentlichung; dieselben Felder liefert auch der Update-Server des Projekts.
pub const INFO_URL: &str = "https://github.com/pmmp/PocketMine-MP/releases/latest/download/build_info.json";
pub const UPDATE_URL: &str = "https://update.pmmp.io/api?channel=stable";
pub const FILE: &str = "PocketMine-MP.phar";
pub const REPO: &str = "pmmp/PocketMine-MP";
pub const PHP_REPO: &str = "pmmp/PHP-Binaries";
const NAME: &str = "PocketMine";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    /// Version von PocketMine, zugleich der Name der Veröffentlichung.
    #[serde(rename = "base_version")]
    pub build: String,
    /// Bedrock-Version, mit der sich Spieler verbinden können.
    #[serde(rename = "mcpe_version")]
    pub mc: String,
    #[serde(rename = "php_version")]
    pub php: String,
}

fn version_ok(v: &str) -> bool {
    !v.is_empty() && v.len() < 20 && v.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Die aktuelle stabile Version. Ältere passen nicht mehr zu den Bedrock-Clients, die sich selbst aktualisieren.
pub fn resolve(f: &dyn Fetch) -> Result<Release, LoaderError> {
    let read = |url: &str| -> Result<Release, LoaderError> {
        let t = f.get(url).map_err(|_| LoaderError::Unreachable(NAME))?;
        serde_json::from_str(&t).map_err(|_| LoaderError::BadResponse(NAME))
    };
    let r = read(INFO_URL).or_else(|_| read(UPDATE_URL))?;
    // Die Angaben landen in Adressen und Ordnernamen.
    [&r.build, &r.mc, &r.php]
        .iter()
        .all(|v| version_ok(v))
        .then_some(r)
        .ok_or(LoaderError::BadResponse(NAME))
}

/// Veröffentlichung mit dem passenden PHP, z. B. `pm5-php-8.2-latest`.
pub fn php_tag(r: &Release) -> String {
    format!("pm{}-php-{}-latest", r.build.split('.').next().unwrap_or("5"), minor(&r.php))
}

/// `8.2.25` → `8.2`
fn minor(v: &str) -> String {
    v.splitn(3, '.').take(2).collect::<Vec<_>>().join(".")
}

/// Ist das die PHP-Datei für dieses System? Es gibt sie nur für 64-Bit-Prozessoren von Intel und AMD.
pub fn is_php_archive(windows: bool, name: &str) -> bool {
    let (system, end) = if windows {
        ("Windows-x64", ".zip")
    } else {
        ("Linux-x86_64", ".tar.gz")
    };
    name.starts_with("PHP-") && name.contains(system) && name.ends_with(end) && !name.to_lowercase().contains("debug")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Map;

    #[test]
    fn reads_the_release_and_finds_php() {
        let ok =
            r#"{"php_version":"8.2","base_version":"5.21.0","build":1,"is_dev":false,"mcpe_version":"1.21.40","download_url":"https://x"}"#;
        let r = resolve(&Map::new(&[(UPDATE_URL, ok)])).unwrap();
        assert_eq!((r.build.as_str(), r.mc.as_str()), ("5.21.0", "1.21.40"));
        assert_eq!(php_tag(&r), "pm5-php-8.2-latest");
        assert_eq!(resolve(&Map::new(&[(INFO_URL, ok)])).unwrap(), r);
        let evil = ok.replace("5.21.0", "../x");
        assert!(resolve(&Map::new(&[(UPDATE_URL, &evil)])).is_err());
        assert!(resolve(&Map::new(&[])).is_err());
        assert!(is_php_archive(false, "PHP-8.2-Linux-x86_64-PM5.tar.gz") && is_php_archive(true, "PHP-8.2-Windows-x64-PM5.zip"));
        assert!(
            !is_php_archive(false, "PHP-8.2-Windows-x64-PM5.zip")
                && !is_php_archive(false, "PHP-8.2-Linux-x86_64-debugging-symbols.tar.gz")
        );
    }
}
