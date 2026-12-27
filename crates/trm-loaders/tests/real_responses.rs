//! Prüft die Auswertung gegen echte Antworten von Mojang (am 27.12.2026 gespeichert), damit Formatänderungen auffallen.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use trm_loaders::mojang::{list_from_manifest, parse_manifest, resolve_from_json};

#[test]
fn real_manifest_and_new_version_naming() {
    let m = parse_manifest(include_str!("fixtures/manifest.json")).unwrap();
    assert!(m.versions.len() > 500);
    let releases = list_from_manifest(&m, false);
    assert!(releases.iter().any(|v| v.id == m.latest.release), "neueste Version fehlt");
    assert!(releases.iter().any(|v| v.id == "1.21.4"), "1.21.4 fehlt");
    assert!(releases.iter().any(|v| v.id == "1.8.9"));
    assert!(
        !releases.iter().any(|v| v.id.contains("-rc")),
        "Vorabversionen dürfen ohne Schnappschüsse nicht erscheinen"
    );
    // Neue Namen wie „26.4.1“ stehen vor „1.21.4“, weil die Liste in Mojangs Reihenfolge (neueste zuerst) bleibt.
    assert_eq!(releases[0].id, m.latest.release);
}

#[test]
fn real_version_json_gives_server_download_and_java_25() {
    let r = resolve_from_json("26.4.1", include_str!("fixtures/mojang-26.4.1.json")).unwrap();
    assert_eq!(r.java_major, 25);
    assert!(r.url.starts_with("https://piston-data.mojang.com/") && r.sha1.len() == 40 && r.size > 1_000_000);
}
