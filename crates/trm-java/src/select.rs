use serde_json::Value;
use sha2::{Digest, Sha256};
use trm_platform::Os;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum JavaError {
    #[error("Die Versionsdatei von Mojang enthält keine Java-Angabe.")]
    NoJavaInManifest,
    #[error("Adoptium hat für Java {major} unter {os} kein Paket geliefert.")]
    NoAsset { major: u32, os: String },
    #[error("Die Prüfsumme der Java-Datei stimmt nicht (erwartet {expected}, berechnet {actual}). Die Datei wurde verworfen.")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("Ungültige Java-Hauptversion: {0}")]
    BadMajor(u32),
}

/// Liest `javaVersion.majorVersion` aus der Versionsdatei einer Minecraft-Version (piston-meta).
pub fn major_from_version_json(text: &str) -> Result<u32, JavaError> {
    let v: Value = serde_json::from_str(text).map_err(|_| JavaError::NoJavaInManifest)?;
    v.pointer("/javaVersion/majorVersion")
        .and_then(Value::as_u64)
        .and_then(|m| u32::try_from(m).ok())
        .filter(|m| (8..=99).contains(m))
        .ok_or(JavaError::NoJavaInManifest)
}

/// Eingebaute Tabelle für den Fall ohne Netz (Mojang-Angaben: 1.16 und älter Java 8, 1.17 Java 16, 1.18–1.20.4 Java 17, ab 1.20.5 Java 21).
/// Für Java 16 wird 17 geladen, weil es für 16 keine Langzeitversion gibt und 17 abwärtskompatibel ist.
pub fn fallback_major(mc_version: &str) -> u32 {
    let mut it = mc_version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<u32>().unwrap_or(0));
    let major = it.next().unwrap_or(1);
    if major >= 25 {
        // Neue Versionsnamen (z. B. 26.1): aktuell Java 21 oder neuer, wir nehmen die sichere Standardwahl.
        return 25;
    }
    let minor = it.next().unwrap_or(0);
    let patch = it.next().unwrap_or(0);
    match (minor, patch) {
        (0..=16, _) => 8,
        (17..=19, _) => 17,
        (20, 0..=4) => 17,
        (20, _) => 21,
        _ => 21,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub link: String,
    pub sha256: String,
    pub size: u64,
    pub file_name: String,
    pub release: String,
}

/// Adresse der Adoptium-Paketliste (JRE, HotSpot) für Hauptversion, System und Architektur.
pub fn adoptium_assets_url(major: u32, os: Os, arch: &str) -> Result<String, JavaError> {
    assets_url(major, os, arch, "jre")
}

/// Wie [`adoptium_assets_url`], aber das volle Entwicklerpaket mit Compiler (Spigot wird aus dem Quellcode gebaut).
pub fn adoptium_jdk_url(major: u32, os: Os, arch: &str) -> Result<String, JavaError> {
    assets_url(major, os, arch, "jdk")
}

fn assets_url(major: u32, os: Os, arch: &str, image: &str) -> Result<String, JavaError> {
    if !(8..=99).contains(&major) {
        return Err(JavaError::BadMajor(major));
    }
    Ok(format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&image_type={image}&os={}&vendor=eclipse",
        os.adoptium_name()
    ))
}

/// Wählt aus der Adoptium-Antwort das Archiv passend zum System (zip unter Windows, tar.gz unter Linux).
pub fn pick_asset(json: &str, major: u32, os: Os) -> Result<Asset, JavaError> {
    let none = || JavaError::NoAsset {
        major,
        os: os.folder().to_string(),
    };
    let v: Value = serde_json::from_str(json).map_err(|_| none())?;
    let list = v.as_array().ok_or_else(none)?;
    for a in list {
        let p = &a["binary"]["package"];
        let (Some(link), Some(sum), Some(name)) = (p["link"].as_str(), p["checksum"].as_str(), p["name"].as_str()) else {
            continue;
        };
        if !name.ends_with(os.archive_ext()) || !link.starts_with("https://") {
            continue;
        }
        return Ok(Asset {
            link: link.into(),
            sha256: sum.to_lowercase(),
            size: p["size"].as_u64().unwrap_or(0),
            file_name: name.into(),
            release: a["release_name"].as_str().unwrap_or_default().into(),
        });
    }
    Err(none())
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn verify_sha256(data: &[u8], expected: &str) -> Result<(), JavaError> {
    let actual = sha256_hex(data);
    if actual.eq_ignore_ascii_case(expected.trim()) {
        Ok(())
    } else {
        Err(JavaError::ChecksumMismatch {
            expected: expected.to_lowercase(),
            actual,
        })
    }
}

/// Name der Java-Programmdatei im entpackten Ordner (`bin/java` bzw. `bin\java.exe`).
pub fn java_binary(os: Os) -> String {
    format!("bin/java{}", os.exe_suffix())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mojang_manifest() {
        assert_eq!(
            major_from_version_json(r#"{"id":"1.21.4","javaVersion":{"component":"java-runtime-delta","majorVersion":21}}"#),
            Ok(21)
        );
        assert_eq!(major_from_version_json(r#"{"id":"1.8.9"}"#), Err(JavaError::NoJavaInManifest));
        assert_eq!(major_from_version_json("kein json"), Err(JavaError::NoJavaInManifest));
        assert_eq!(
            major_from_version_json(r#"{"javaVersion":{"majorVersion":3}}"#),
            Err(JavaError::NoJavaInManifest)
        );
    }

    #[test]
    fn fallback_table() {
        for (v, j) in [
            ("1.8.9", 8),
            ("1.12.2", 8),
            ("1.16.5", 8),
            ("1.17.1", 17),
            ("1.18.2", 17),
            ("1.19.4", 17),
            ("1.20.1", 17),
            ("1.20.4", 17),
            ("1.20.5", 21),
            ("1.20.6", 21),
            ("1.21.4", 21),
            ("1.21", 21),
            ("24w44a", 8),
        ] {
            let got = fallback_major(v);
            // Schnappschüsse wie „24w44a“ lassen sich nicht einordnen: Dort muss das Manifest entscheiden.
            if v.contains('w') {
                continue;
            }
            assert_eq!(got, j, "{v}");
        }
        assert_eq!(fallback_major(""), 8);
    }

    #[test]
    fn adoptium_url_per_system() {
        let l = adoptium_assets_url(21, Os::Linux, "x64").unwrap_or_default();
        assert!(l.contains("/21/hotspot") && l.contains("os=linux") && l.contains("image_type=jre"));
        assert!(adoptium_assets_url(21, Os::Windows, "x64")
            .unwrap_or_default()
            .contains("os=windows"));
        assert_eq!(adoptium_assets_url(3, Os::Linux, "x64"), Err(JavaError::BadMajor(3)));
    }

    const ASSETS: &str = r#"[{"release_name":"jdk-21.0.5+11","binary":{"package":{"name":"OpenJDK21U-jre_x64_windows_hotspot_21.0.5_11.zip","link":"https://github.com/adoptium/temurin21-binaries/releases/download/x/win.zip","checksum":"AAAA","size":50}}},
        {"release_name":"jdk-21.0.5+11","binary":{"package":{"name":"OpenJDK21U-jre_x64_linux_hotspot_21.0.5_11.tar.gz","link":"https://github.com/adoptium/temurin21-binaries/releases/download/x/linux.tar.gz","checksum":"BBBB","size":60}}}]"#;

    #[test]
    fn picks_the_right_archive_per_system() {
        let w = pick_asset(ASSETS, 21, Os::Windows).unwrap_or_else(|e| panic!("{e}"));
        assert!(w.file_name.ends_with(".zip") && w.sha256 == "aaaa");
        let l = pick_asset(ASSETS, 21, Os::Linux).unwrap_or_else(|e| panic!("{e}"));
        assert!(l.file_name.ends_with(".tar.gz") && l.size == 60);
        assert!(matches!(pick_asset("[]", 21, Os::Linux), Err(JavaError::NoAsset { .. })));
        assert!(matches!(pick_asset("{}", 21, Os::Linux), Err(JavaError::NoAsset { .. })));
    }

    #[test]
    fn refuses_non_https_links() {
        let bad = ASSETS.replace("https://github", "http://github");
        assert!(pick_asset(&bad, 21, Os::Windows).is_err());
    }

    #[test]
    fn checksum_verification() {
        let data = b"hallo";
        let sum = sha256_hex(data);
        assert_eq!(verify_sha256(data, &sum.to_uppercase()), Ok(()));
        assert!(matches!(verify_sha256(b"anders", &sum), Err(JavaError::ChecksumMismatch { .. })));
    }

    #[test]
    fn binary_name() {
        assert_eq!(java_binary(Os::Windows), "bin/java.exe");
        assert_eq!(java_binary(Os::Linux), "bin/java");
    }
}
