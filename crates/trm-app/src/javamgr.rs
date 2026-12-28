//! Java pro Nutzer: ohne Administrator- oder Root-Rechte in den Tools-Ordner des jeweiligen Systems.

use crate::http::{verify_sha_file, Http};
use std::fs;
use std::path::{Path, PathBuf};
use trm_java::select::{adoptium_assets_url, adoptium_jdk_url, java_binary};
use trm_java::{archive, pick_asset};
use trm_platform::Os;

pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "aarch64",
        _ => "x64",
    }
}

pub fn java_home(java_dir: &Path, major: u32) -> PathBuf {
    java_dir.join(format!("java-{major}"))
}

pub fn java_path(java_dir: &Path, os: Os, major: u32) -> PathBuf {
    java_home(java_dir, major).join(java_binary(os))
}

/// Vorhandene Laufzeiten: `[{major, path}]`.
pub fn list(java_dir: &Path, os: Os) -> Vec<(u32, PathBuf)> {
    let Ok(rd) = fs::read_dir(java_dir) else { return vec![] };
    let mut out: Vec<(u32, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let m: u32 = e.file_name().to_string_lossy().strip_prefix("java-")?.parse().ok()?;
            let p = java_path(java_dir, os, m);
            p.is_file().then_some((m, p))
        })
        .collect();
    out.sort_by_key(|(m, _)| *m);
    out
}

fn home(java_dir: &Path, major: u32, jdk: bool) -> PathBuf {
    if jdk {
        java_dir.join(format!("jdk-{major}"))
    } else {
        java_home(java_dir, major)
    }
}

/// Java, wenn es schon da ist. Es kommt erst fertig entpackt an seinen Platz, ist hier also nie halb.
pub fn present(java_dir: &Path, os: Os, major: u32, jdk: bool) -> Option<PathBuf> {
    Some(home(java_dir, major, jdk).join(java_binary(os))).filter(|p| p.is_file())
}

/// Gibt den Pfad zu Java `major` zurück und lädt es bei Bedarf (Adoptium, SHA-256 geprüft).
pub fn ensure(
    java_dir: &Path,
    cache: &Path,
    os: Os,
    major: u32,
    http: &dyn Http,
    progress: &mut dyn FnMut(&str, Option<f64>),
) -> Result<PathBuf, String> {
    install(java_dir, cache, os, major, false, http, progress)
}

/// Wie [`ensure`], aber mit Compiler (nur zum Bauen von Spigot). Liegt getrennt in `jdk-<major>`.
pub fn ensure_jdk(
    java_dir: &Path,
    cache: &Path,
    os: Os,
    major: u32,
    http: &dyn Http,
    progress: &mut dyn FnMut(&str, Option<f64>),
) -> Result<PathBuf, String> {
    install(java_dir, cache, os, major, true, http, progress)
}

/// Entfernt alle Laufzeiten; beim nächsten Start werden sie frisch geladen. Liefert die Anzahl.
pub fn remove_all(java_dir: &Path) -> Result<usize, String> {
    let Ok(rd) = fs::read_dir(java_dir) else { return Ok(0) };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["java-", "jdk-", ".install-"].iter().any(|p| name.starts_with(p)) {
            fs::remove_dir_all(e.path()).map_err(|x| format!("{name} konnte nicht entfernt werden: {x}"))?;
            n += usize::from(!name.starts_with('.'));
        }
    }
    Ok(n)
}

fn install(
    java_dir: &Path,
    cache: &Path,
    os: Os,
    major: u32,
    jdk: bool,
    http: &dyn Http,
    progress: &mut dyn FnMut(&str, Option<f64>),
) -> Result<PathBuf, String> {
    let home = home(java_dir, major, jdk);
    let bin = home.join(java_binary(os));
    if bin.is_file() {
        return Ok(bin);
    }
    progress(&format!("Java {major} wird gesucht …"), None);
    let url = if jdk { adoptium_jdk_url } else { adoptium_assets_url }(major, os, arch()).map_err(|e| e.to_string())?;
    let asset = pick_asset(&http.get_text(&url)?, major, os).map_err(|e| e.to_string())?;
    let archive_path = cache.join("downloads").join(&asset.file_name);
    progress(&format!("Java {major} wird geladen …"), Some(0.0));
    let mut last = -1i64;
    http.download(&asset.link, &archive_path, &mut |d, t| {
        if let Some(t) = t.filter(|t| *t > 0) {
            let pc = (d as f64 / t as f64 * 100.0).floor() as i64;
            if pc != last {
                last = pc;
                progress(&format!("Java {major} wird geladen …"), Some(pc as f64));
            }
        }
    })?;
    verify_sha_file(&archive_path, &asset.sha256)?;
    progress(&format!("Java {major} wird entpackt …"), None);
    let tmp = java_dir.join(format!(".install-{major}"));
    let _ = fs::remove_dir_all(&tmp);
    let n = if os == Os::Windows {
        archive::extract_zip_file(&archive_path, &tmp)
    } else {
        fs::read(&archive_path)
            .map_err(Into::into)
            .and_then(|data| archive::extract_tar_gz(&data, &tmp))
    }
    .map_err(|e| {
        let _ = fs::remove_dir_all(&tmp);
        e.to_string()
    })?;
    let _ = fs::remove_file(&archive_path);
    if n == 0 {
        let _ = fs::remove_dir_all(&tmp);
        return Err("Das Java-Archiv war leer.".into());
    }
    // Das Archiv enthält genau einen Ordner (z. B. jdk-21.0.5+11-jre): Er wird zu java-<major>.
    let inner = fs::read_dir(&tmp)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .find(|e| e.path().is_dir())
        .map(|e| e.path())
        .ok_or("Das Java-Archiv hat eine unerwartete Struktur.")?;
    let _ = fs::remove_dir_all(&home);
    fs::rename(&inner, &home).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&tmp);
    if !bin.is_file() {
        return Err("Java wurde entpackt, aber das Programm fehlt im Ordner.".into());
    }
    progress(&format!("Java {major} ist bereit"), Some(100.0));
    Ok(bin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use crate::http::{file_hash, Algo};
    use std::io::Write;

    fn tgz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut raw = Vec::new();
        {
            let mut b = tar::Builder::new(&mut raw);
            for (n, d) in entries {
                let mut h = tar::Header::new_gnu();
                h.set_size(d.len() as u64);
                h.set_mode(0o755);
                h.set_cksum();
                b.append_data(&mut h, n, *d).unwrap();
            }
            b.finish().unwrap();
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        gz.finish().unwrap()
    }

    fn setup(corrupt: bool) -> (MockHttp, String) {
        let archive = tgz(&[("jdk-21.0.5+11-jre/bin/java", b"#!/bin/sh\n"), ("jdk-21.0.5+11-jre/release", b"x")]);
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a");
        std::fs::write(&f, &archive).unwrap();
        let sum = if corrupt {
            "0".repeat(64)
        } else {
            file_hash(&f, Algo::Sha256).unwrap()
        };
        let mut m = MockHttp::default();
        let url = adoptium_assets_url(21, Os::Linux, arch()).unwrap();
        m.texts.insert(url, format!(r#"[{{"release_name":"x","binary":{{"package":{{"name":"jre.tar.gz","link":"https://example.org/jre.tar.gz","checksum":"{sum}","size":1}}}}}}]"#));
        m.files.insert("https://example.org/jre.tar.gz".into(), archive);
        (m, sum)
    }

    #[test]
    fn downloads_verifies_and_installs_java_without_admin_rights() {
        let d = tempfile::tempdir().unwrap();
        let (http, _) = setup(false);
        let mut labels = vec![];
        let p = ensure(
            &d.path().join("java"),
            &d.path().join("cache"),
            Os::Linux,
            21,
            &http,
            &mut |l, _| labels.push(l.to_string()),
        )
        .unwrap();
        assert!(p.ends_with("java-21/bin/java") && p.is_file());
        assert!(labels.iter().any(|l| l.contains("geladen")) && labels.last().unwrap().contains("bereit"));
        assert_eq!(
            list(&d.path().join("java"), Os::Linux).iter().map(|(m, _)| *m).collect::<Vec<_>>(),
            vec![21]
        );
        // Zweiter Aufruf lädt nichts mehr.
        let n = http.log.lock().unwrap().len();
        ensure(
            &d.path().join("java"),
            &d.path().join("cache"),
            Os::Linux,
            21,
            &http,
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(http.log.lock().unwrap().len(), n);
        assert!(trm_platform::files::mode(&std::fs::metadata(&p).unwrap()).is_none_or(|m| m & 0o100 != 0));
    }

    #[test]
    fn wrong_checksum_installs_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (http, _) = setup(true);
        let e = ensure(
            &d.path().join("java"),
            &d.path().join("cache"),
            Os::Linux,
            21,
            &http,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(e.contains("Prüfsumme"), "{e}");
        assert!(list(&d.path().join("java"), Os::Linux).is_empty());
        assert!(!java_home(&d.path().join("java"), 21).exists());
    }

    #[test]
    fn network_error_is_reported() {
        let d = tempfile::tempdir().unwrap();
        let e = ensure(
            &d.path().join("j"),
            &d.path().join("c"),
            Os::Linux,
            21,
            &MockHttp::default(),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(e.contains("404"));
    }
}
