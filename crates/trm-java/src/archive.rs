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

pub fn extract_zip(data: &[u8], dest: &Path) -> Result<usize, ArchiveError> {
    let mut z = zip::ZipArchive::new(io::Cursor::new(data)).map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
    fs::create_dir_all(dest)?;
    let mut n = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| ArchiveError::Corrupt(e.to_string()))?;
        let name = f.name().to_string();
        let target = safe_join(dest, &name)?;
        if f.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&target)?;
        io::copy(&mut f, &mut out)?;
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
        let kind = e.header().entry_type();
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::new();
            e.read_to_end(&mut buf)?;
            fs::write(&target, &buf)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(mode) = e.header().mode() {
                    fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o755))?;
                }
            }
            n += 1;
        } else if kind.is_symlink() {
            // Ein Link darf nur innerhalb des Zielordners zeigen.
            let link = e
                .link_name()
                .map_err(|e| ArchiveError::Corrupt(e.to_string()))?
                .map(|l| l.to_string_lossy().into_owned())
                .unwrap_or_default();
            let base = target.parent().unwrap_or(dest);
            let resolved = safe_join(base, &link).map_err(|_| ArchiveError::UnsafePath(format!("{name} → {link}")))?;
            if !resolved.starts_with(dest) {
                return Err(ArchiveError::UnsafePath(format!("{name} → {link}")));
            }
            #[cfg(unix)]
            {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let _ = fs::remove_file(&target);
                std::os::unix::fs::symlink(&link, &target)?;
            }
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(d2.path().join("jdk-21/bin/java"))
                .map(|m| m.permissions().mode())
                .unwrap_or(0);
            assert!(mode & 0o100 != 0, "java ist nicht ausführbar");
        }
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
    fn corrupt_archives_are_reported_not_panicking() {
        let d = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(extract_zip(b"kein zip", d.path()), Err(ArchiveError::Corrupt(_))));
        assert!(extract_tar_gz(b"kein tar", d.path()).is_err());
    }
}
