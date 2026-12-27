//! Sichere Pfade: Nichts, was aus der Oberfläche, der Fernsteuerung oder einem Archiv kommt, darf aus dem Server-Ordner ausbrechen.

use std::path::{Path, PathBuf};

const OUTSIDE: &str = "Pfad liegt außerhalb des Server-Ordners.";

/// Reservierte Gerätenamen unter Windows (gelten auch mit Endung, z. B. `con.txt`).
fn reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || base
            .strip_prefix("com")
            .or(base.strip_prefix("lpt"))
            .is_some_and(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit()))
}

/// Relativer Pfad mit `/`: keine absoluten Pfade, kein `..`, keine Laufwerksbuchstaben, keine Datenströme (`datei:strom`).
pub fn relative(p: &str) -> Result<String, String> {
    let n = p.replace('\\', "/");
    let bad = n.is_empty()
        || n.starts_with('/')
        || n.contains([':', '\0'])
        || n.split('/').any(|s| s.is_empty() || s == "." || s == ".." || reserved(s));
    if bad {
        Err(format!("Unzulässiger Pfad: {p}"))
    } else {
        Ok(n)
    }
}

/// `root` + geprüfter relativer Pfad. Verknüpfungen, die aus `root` herausführen, werden abgelehnt.
pub fn join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let full = root.join(relative(rel)?);
    let base = root.canonicalize().map_err(|e| e.to_string())?;
    let mut known = full.as_path();
    // Der tiefste vorhandene Teil entscheidet: Er muss auch nach dem Auflösen aller Verknüpfungen im Ordner liegen.
    while known.symlink_metadata().is_err() {
        known = known.parent().ok_or(OUTSIDE)?;
    }
    match known.canonicalize() {
        Ok(real) if real.starts_with(&base) => Ok(full),
        _ => Err(OUTSIDE.into()),
    }
}

/// Harmloser Dateiname mit erlaubter Endung (keine Pfade, keine Steuerzeichen, keine reservierten Namen).
pub fn file_name(name: &str, allowed: &[&str]) -> Result<String, String> {
    let wrong = || "Ungültiger Dateiname.".to_string();
    let base = name.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or("");
    let mut s: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_.+()[] -".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    while s.contains("..") {
        s = s.replace("..", ".");
    }
    let s = s.trim_start_matches('.').trim().to_string();
    if s.is_empty() || s.len() > 150 || reserved(&s) {
        return Err(wrong());
    }
    let low = s.to_ascii_lowercase();
    if !allowed.iter().any(|e| low.ends_with(e)) {
        return Err(format!("Dateityp nicht erlaubt: {s}"));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_never_escape() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "C:/x",
            "c:\\x",
            "a//b",
            "a\\..\\b",
            "x:strom",
            "a/nul.txt",
            "./a",
        ] {
            assert!(relative(bad).is_err(), "{bad}");
        }
        assert_eq!(relative("plugins\\a.yml").unwrap(), "plugins/a.yml");
    }

    #[test]
    fn links_to_the_outside_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let (root, out) = (d.path().join("s"), d.path().join("geheim"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let link = |to: &Path, name: &str| trm_platform::files::symlink(to, &root.join(name)).unwrap();
        if !link(&out, "link") {
            return; // Windows erlaubt Verknüpfungen nur mit Sonderrechten.
        }
        link(&d.path().join("fehlt"), "tot");
        assert!(join(&root, "link/x").is_err());
        assert!(join(&root, "tot").is_err());
        assert!(join(&root, "neu/tief/x.txt").is_ok());
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("../../a b.jar", &[".jar"]).unwrap(), "a b.jar");
        assert_eq!(file_name("..versteckt.jar", &[".jar"]).unwrap(), "versteckt.jar");
        assert!(file_name("con.jar", &[".jar"]).is_err());
        assert!(file_name("a.exe", &[".jar"]).is_err());
    }
}
