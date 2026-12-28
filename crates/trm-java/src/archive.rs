//! Entpacken von zip (Windows) und tar.gz (Linux) mit Schutz vor Pfad-Ausbruch („Zip-Slip“) und Verknüpfungen nach draußen.

use flate2::read::GzDecoder;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("Das Archiv enthält einen unerlaubten Pfad: {0}")]
    UnsafePath(String),
    #[error("Das Archiv ist beschädigt: {0}")]
    Corrupt(String),
    #[error("Dateifehler beim Entpacken: {0}")]
    Io(#[from] io::Error),
}

/// Der Zielpfad für einen Eintrag, oder ein Fehler, wenn er aus dem Zielordner ausbrechen würde.
pub fn safe_join(root: &Path, entry: &str) -> Result<PathBuf, ArchiveError> {
    let p = Path::new(entry);
    let mut out = root.to_path_buf();
    for c in p.components() {
        match c {
            Component::Normal(x) => out.push(x),
            Component::CurDir => {}
            _ => return Err(ArchiveError::UnsafePath(entry.to_string())),
        }
    }
    if entry.contains('\0') || entry.contains('\\') && entry.split('\\').any(|s| s == "..") {
        return Err(ArchiveError::UnsafePath(entry.to_string()));
    }
    Ok(out)
}

/// Ob ein Link-Ziel, vom Ordner `base` aus gesehen, innerhalb von `root` bleibt (rein rechnerisch, ohne Dateizugriff).
pub fn link_stays_inside(root: &Path, base: &Path, link: &str) -> bool {
    if link.is_empty() || link.contains('\0') {
        return false;
    }
    let Ok(rel_base) = base.strip_prefix(root) else { return false };
    let mut depth: Vec<std::ffi::OsString> = rel_base
        .components()
        .filter_map(|c| {
            if let Component::Normal(x) = c {
                Some(x.to_os_string())
            } else {
                None
            }
        })
        .collect();
    for c in Path::new(link).components() {
        match c {
            Component::Normal(x) => depth.push(x.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                if depth.pop().is_none() {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

pub fn extract_zip(data: &[u8], dest: &Path) -> Result<usize, ArchiveError> {
    extract_zip_from(io::Cursor::new(data), dest)
}

/// Entpackt eine ZIP-Datei von der Festplatte, ohne sie ganz in den Speicher zu laden (Welten sind oft mehrere GB groß).
pub fn extract_zip_file(zip: &Path, dest: &Path) -> Result<usize, ArchiveError> {
    extract_zip_from(io::BufReader::new(fs::File::open(zip)?), dest)
}

fn extract_zip_from<R: Read + io::Seek>(src: R, dest: &Path) -> Result<usize, ArchiveError> {
    let mut z = zip::ZipArchive::new(src).map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
    fs::create_dir_all(dest)?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
        // Manche Windows-Programme schreiben `\\` statt `/` in ZIP-Dateien.
        let name = f.name().map_err(|e| ArchiveError::Corrupt(e.to_string()))?.replace('\\', "/");
        let target = safe_join(dest, &name)?;
        if f.is_dir() || name.ends_with('/') {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&target)?;
        // Der Leser von `zip` prüft beim Ende die CRC-Summe; ein beschädigter Eintrag wird so zum Fehler.
        io::copy(&mut f, &mut out)?;
        drop(out);
        // Programme bleiben ausführbar, z. B. der Bedrock-Server nach dem Wiederherstellen eines Backups.
        if f.unix_mode().is_some_and(|m| m & 0o100 != 0) {
            trm_platform::files::make_executable(&target)?;
        }
        n += 1;
    }
    Ok(n)
}

pub fn extract_tar_gz(data: &[u8], dest: &Path) -> Result<usize, ArchiveError> {
    let mut ar = tar::Archive::new(GzDecoder::new(data));
    fs::create_dir_all(dest)?;
    let mut n = 0;
    let entries = ar.entries().map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
    for e in entries {
        let mut e = e.map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
        let name = e
            .path()
            .map_err(|e| ArchiveError::Corrupt(e.to_string()))?
            .to_string_lossy()
            .into_owned();
        let target = safe_join(dest, &name)?;
        // Nie durch eine zuvor entpackte Verknüpfung hindurch schreiben: Verkettete Links könnten sonst doch nach draußen führen.
        let mut up = target.parent();
        while let Some(p) = up.filter(|p| *p != dest) {
            if p.is_symlink() {
                return Err(ArchiveError::UnsafePath(name));
            }
            up = p.parent();
        }
        let kind = e.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::new();
            e.read_to_end(&mut buf)?;
            if target.is_symlink() {
                fs::remove_file(&target)?;
            }
            fs::write(&target, &buf)?;
            if let Ok(mode) = e.header().mode() {
                trm_platform::files::set_mode(&target, mode & 0o755)?;
            }
            n += 1;
        } else if kind.is_symlink() {
            // Ein Link darf nur innerhalb des Zielordners zeigen. Relative Ziele wie „../java.base/x“ sind normal (Java liefert viele davon),
            // werden aber vom Ordner des Links aus aufgelöst und dürfen den Zielordner nie verlassen.
            let link = e
                .link_name()
                .map_err(|e| ArchiveError::Corrupt(e.to_string()))?
                .map(|l| l.to_string_lossy().into_owned())
                .unwrap_or_default();
            let base = target.parent().unwrap_or(dest);
            if !link_stays_inside(dest, base, &link) {
                return Err(ArchiveError::UnsafePath(format!("{name} → {link}")));
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let _ = fs::remove_file(&target);
            trm_platform::files::symlink(Path::new(&link), &target)?;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            for (n, d) in entries {
                w.start_file(*n, zip::write::SimpleFileOptions::default())
                    .unwrap_or_else(|e| panic!("{e}"));
                w.write_all(d).unwrap_or_else(|e| panic!("{e}"));
            }
            w.finish().unwrap_or_else(|e| panic!("{e}"));
        }
        buf.into_inner()
    }

    fn tgz_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut raw = Vec::new();
        {
            let mut b = tar::Builder::new(&mut raw);
            for (n, d) in entries {
                let mut h = tar::Header::new_gnu();
                h.set_size(d.len() as u64);
                h.set_mode(0o755);
                h.set_cksum();
                b.append_data(&mut h, n, *d).unwrap_or_else(|e| panic!("{e}"));
            }
            b.finish().unwrap_or_else(|e| panic!("{e}"));
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap_or_else(|e| panic!("{e}"));
        gz.finish().unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn extracts_zip_and_tar_gz() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let z = zip_with(&[("jdk-21/bin/java.exe", b"MZ"), ("jdk-21/release", b"x")]);
        assert_eq!(extract_zip(&z, d.path()).unwrap_or_else(|e| panic!("{e}")), 2);
        assert!(d.path().join("jdk-21/bin/java.exe").is_file());
        let t = tgz_with(&[("jdk-21/bin/java", b"#!"), ("jdk-21/lib/x", b"y")]);
        let d2 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(extract_tar_gz(&t, d2.path()).unwrap_or_else(|e| panic!("{e}")), 2);
        assert!(d2.path().join("jdk-21/bin/java").is_file());
        let m = fs::metadata(d2.path().join("jdk-21/bin/java")).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            trm_platform::files::mode(&m).is_none_or(|m| m & 0o100 != 0),
            "java ist nicht ausführbar"
        );
    }

    #[test]
    fn zip_slip_is_refused() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let z = zip_with(&[("../evil.txt", b"x")]);
        assert!(matches!(extract_zip(&z, &d.path().join("ziel")), Err(ArchiveError::UnsafePath(_))));
        assert!(!d.path().join("evil.txt").exists());
        let z2 = zip_with(&[("/abs/evil.txt", b"x")]);
        assert!(matches!(
            extract_zip(&z2, &d.path().join("ziel2")),
            Err(ArchiveError::UnsafePath(_))
        ));
    }

    #[test]
    fn safe_join_rules() {
        let r = Path::new("/r");
        assert!(safe_join(r, "a/b/c").is_ok());
        assert!(safe_join(r, "./a").is_ok());
        assert!(safe_join(r, "a/../../b").is_err());
        assert!(safe_join(r, "..").is_err());
        assert!(safe_join(r, "/etc/passwd").is_err());
        assert!(safe_join(r, "a\0b").is_err());
    }

    #[test]
    fn relative_links_inside_the_folder_are_fine_but_escapes_are_not() {
        let r = Path::new("/r");
        assert!(link_stays_inside(r, Path::new("/r/legal/mod"), "../java.base/LICENSE"));
        assert!(link_stays_inside(r, Path::new("/r/a"), "b/c"));
        assert!(!link_stays_inside(r, Path::new("/r/a"), "../../etc/passwd"));
        assert!(!link_stays_inside(r, Path::new("/r"), ".."));
        assert!(!link_stays_inside(r, Path::new("/r/a"), "/etc/passwd"));
        assert!(!link_stays_inside(r, Path::new("/elsewhere"), "x"));
        assert!(!link_stays_inside(r, Path::new("/r"), ""));
    }

    #[test]
    fn tar_with_inner_symlink_extracts_and_escaping_symlink_fails() {
        fn tgz_link(link_target: &str) -> Vec<u8> {
            let mut raw = Vec::new();
            {
                let mut b = tar::Builder::new(&mut raw);
                let mut h = tar::Header::new_gnu();
                h.set_size(1);
                h.set_mode(0o644);
                h.set_cksum();
                b.append_data(&mut h, "jdk/java.base/LICENSE", &b"x"[..])
                    .unwrap_or_else(|e| panic!("{e}"));
                let mut l = tar::Header::new_gnu();
                l.set_entry_type(tar::EntryType::Symlink);
                l.set_size(0);
                l.set_mode(0o777);
                b.append_link(&mut l, "jdk/legal/mod/LICENSE", link_target)
                    .unwrap_or_else(|e| panic!("{e}"));
                b.finish().unwrap_or_else(|e| panic!("{e}"));
            }
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gz.write_all(&raw).unwrap_or_else(|e| panic!("{e}"));
            gz.finish().unwrap_or_else(|e| panic!("{e}"))
        }
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(extract_tar_gz(&tgz_link("../../java.base/LICENSE"), d.path()).is_ok());
        assert!(trm_platform::WINDOWS || d.path().join("jdk/legal/mod/LICENSE").is_symlink());
        let d2 = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(
            extract_tar_gz(&tgz_link("../../../../../etc/passwd"), d2.path()),
            Err(ArchiveError::UnsafePath(_))
        ));
    }

    #[test]
    fn programs_in_a_zip_stay_executable() {
        let mut buf = io::Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        for (n, m) in [("programm", 0o755), ("text", 0o644)] {
            w.start_file(n, zip::write::SimpleFileOptions::default().unix_permissions(m))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        w.finish().unwrap_or_else(|e| panic!("{e}"));
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        extract_zip(&buf.into_inner(), d.path()).unwrap_or_else(|e| panic!("{e}"));
        let mode = |n: &str| trm_platform::files::mode(&fs::metadata(d.path().join(n)).unwrap_or_else(|e| panic!("{e}")));
        assert!(mode("programm").is_none_or(|m| m & 0o111 == 0o111));
        assert!(mode("text").is_none_or(|m| m & 0o111 == 0));
    }

    #[test]
    fn corrupt_archives_are_reported_not_panicking() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(extract_zip(b"kein zip", d.path()), Err(ArchiveError::Corrupt(_))));
        assert!(extract_tar_gz(b"kein tar", d.path()).is_err());
    }
}
