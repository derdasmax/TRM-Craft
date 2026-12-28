//! Übersetzt SFTP-Pfade in Orte auf der Platte. Kein Weg führt aus den freigegebenen Server-Ordnern heraus.

use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// Ein Server-Ordner, den ein Benutzer sehen darf.
#[derive(Debug, Clone)]
pub struct Share {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    pub write: bool,
    pub slug: String,
}

/// Ordnername für einen Server im Wurzelverzeichnis.
fn slugify(name: &str) -> String {
    let mut s = String::new();
    for c in name.nfkd() {
        if c.is_ascii_alphanumeric() || "_.-".contains(c) {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_start_matches(['-', '.']).trim_end_matches('-').chars().take(40).collect();
    let s = s.trim_end_matches(['.', '-']);
    if s.is_empty() { "server" } else { s }.to_string()
}

/// Vergibt eindeutige Ordnernamen. Bei gleichen Namen wird die Server-ID angehängt.
pub fn with_slugs(mut list: Vec<Share>) -> Vec<Share> {
    let slugs: Vec<String> = list.iter().map(|s| slugify(&s.name)).collect();
    for (s, slug) in list.iter_mut().zip(&slugs) {
        let twice = slugs.iter().filter(|x| x.eq_ignore_ascii_case(slug)).count() > 1;
        s.slug = if twice { format!("{slug}-{}", s.id) } else { slug.clone() };
    }
    list
}

#[derive(Debug, Clone)]
pub enum Target<'a> {
    Root,
    In(&'a Share, String),
}

/// Bereinigter virtueller Pfad: `/a/../b` wird zu `/b`. `..` kann die Wurzel nie verlassen.
pub fn normalize(input: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for s in input.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    format!("/{}", out.join("/"))
}

/// Zeichen, die unter Windows verboten sind oder Umwege erlauben (Alternate Data Streams `datei:strom`).
pub fn bad_name(s: &str) -> bool {
    s.contains([':', '*', '?', '"', '<', '>', '|', '\0', '\\']) || s.ends_with(['.', ' ']) || (trm_platform::WINDOWS && device(s))
}

/// Interne Ordner von TRM-Craft: Sicherheitsstand, Quarantäne und Zwischenstände. Von außen gibt es sie nicht.
/// Windows vergleicht ohne Groß-/Kleinschreibung und kennt die Ordner auch unter ihrem Kurznamen (`TRM~1`).
pub fn protected(name: &str) -> bool {
    let n = name.to_lowercase();
    [".trm", ".world-import"].contains(&n.trim_end_matches(['.', ' ']))
        || (trm_platform::WINDOWS && (n.starts_with("trm~") || n.starts_with("world-~")))
}

/// Gerätenamen wie `CON` oder `NUL.txt`, die Windows nie als Datei behandelt.
fn device(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or(s).trim_end().to_ascii_uppercase();
    let numbered = |p: &str| {
        stem.strip_prefix(p)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
}

/// `None` bei unbekanntem Server oder unzulässigen Zeichen.
pub fn resolve<'a>(shares: &'a [Share], input: &str) -> Option<Target<'a>> {
    if input.contains(['\0', '\\']) {
        return None;
    }
    let path = normalize(input);
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let Some(first) = parts.next() else { return Some(Target::Root) };
    let share = shares.iter().find(|s| s.slug == first)?;
    let rest: Vec<&str> = parts.collect();
    (!rest.iter().any(|s| bad_name(s) || protected(s))).then(|| Target::In(share, rest.join("/")))
}

pub fn place(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/').filter(|s| !s.is_empty()).fold(dir.to_path_buf(), |p, s| p.join(s))
}

/// Prüft Schritt für Schritt, ob auf dem Weg eine Verknüpfung oder Junction liegt. Solche Wege sind komplett gesperrt.
pub fn free_of_links(dir: &Path, rel: &str) -> bool {
    let mut cur = dir.to_path_buf();
    for s in rel.split('/').filter(|s| !s.is_empty()) {
        cur.push(s);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => return false,
            Ok(_) => {}
            // Ab hier existiert nichts mehr, also auch keine Verknüpfung.
            Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(id: &str, name: &str) -> Share {
        Share {
            id: id.into(),
            name: name.into(),
            dir: "/x".into(),
            write: true,
            slug: String::new(),
        }
    }

    #[test]
    fn slugs_are_unique_and_plain() {
        let l = with_slugs(vec![
            share("a", "Mein Überserver!"),
            share("b", "Test"),
            share("c", "test"),
            share("d", ".."),
        ]);
        let s: Vec<&str> = l.iter().map(|s| s.slug.as_str()).collect();
        assert_eq!(s, ["Mein-U-berserver", "Test-b", "test-c", "server"]);
    }

    #[test]
    fn paths_stay_inside() {
        let l = with_slugs(vec![share("a", "Survival")]);
        let rel = |p: &str| match resolve(&l, p) {
            Some(Target::In(_, r)) => Some(r),
            Some(Target::Root) => Some("ROOT".into()),
            None => None,
        };
        assert_eq!(rel("/../../Survival/./mods//x.jar").as_deref(), Some("mods/x.jar"));
        assert_eq!(rel("Survival/../../..").as_deref(), Some("ROOT"));
        for p in [
            "/Survival/../etc/passwd",
            "/Survival/a:b",
            "/Survival/..\\..\\x",
            "/Survival/x. ",
            "/Survival/ab\0",
            "/Survival/.trm",
            "/Survival/.TRM/quarantine/x.jar",
            "/Survival/world/.world-import/a",
        ] {
            assert_eq!(rel(p), None, "{p}");
        }
        assert!(device("con") && device("LPT1.txt") && !device("config") && !device("COM"));
    }
}
