//! Prüft die Paketauswahl gegen echte Adoptium-Antworten (am 27.12.2026 gespeichert).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use trm_java::pick_asset;
use trm_platform::Os;

#[test]
fn real_linux_and_windows_packages() {
    let l = pick_asset(include_str!("fixtures/adoptium-21-linux.json"), 21, Os::Linux).unwrap();
    assert!(l.file_name.ends_with(".tar.gz") && l.sha256.len() == 64 && l.link.starts_with("https://github.com/adoptium/"));
    let w = pick_asset(include_str!("fixtures/adoptium-21-windows.json"), 21, Os::Windows).unwrap();
    assert!(w.file_name.ends_with(".zip") && w.sha256.len() == 64);
    assert!(
        pick_asset(include_str!("fixtures/adoptium-21-windows.json"), 21, Os::Linux).is_err(),
        "Windows-Antwort darf unter Linux kein Paket liefern"
    );
}
