//! Dateirechte, Verknüpfungen und Zugriff an einer Position: überall gleich benutzbar, je System passend umgesetzt.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

/// Neue Datei, die nur der eigene Benutzer lesen darf. Die Rechte gelten schon beim Anlegen, dazwischen kann niemand mitlesen.
/// Unter Windows schützt das Benutzerprofil.
pub fn private() -> OpenOptions {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

/// Unix-Rechte (z. B. `0o644`); unter Windows gibt es keine.
pub fn mode(m: &Metadata) -> Option<u32> {
    #[cfg(unix)]
    return Some(std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o777);
    #[cfg(not(unix))]
    {
        let _ = m;
        None
    }
}

pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    return fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode));
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

/// Macht ein geladenes Programm ausführbar.
pub fn make_executable(path: &Path) -> io::Result<()> {
    match mode(&fs::metadata(path)?) {
        // NTFS und exFAT kennen keine Rechte je Datei: Dort ist alles ausführbar, und Ändern wäre ein Fehler.
        Some(m) if m & 0o100 == 0 => set_mode(path, m | 0o755),
        _ => Ok(()),
    }
}

/// Legt eine Verknüpfung an. `false`: Dieses System kann das nicht ohne Sonderrechte (Windows), der Aufrufer kopiert stattdessen.
pub fn symlink(target: &Path, link: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).map(|()| true);
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Ok(false)
    }
}

pub fn read_at(f: &File, b: &mut [u8], at: u64) -> io::Result<usize> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(f, b, at);
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(f, b, at);
}

pub fn write_at(f: &File, mut b: &[u8], mut at: u64) -> io::Result<()> {
    while !b.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(f, b, at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(f, b, at)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        b = &b[n..];
        at += n as u64;
    }
    Ok(())
}

/// Löscht einen Ordner auch dann, wenn schreibgeschützte Dateien darin liegen (Git legt solche an; Windows verweigert sonst das Löschen).
pub fn remove_tree(dir: &Path) -> io::Result<()> {
    #[cfg(windows)]
    unlock(dir);
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(windows)]
fn unlock(p: &Path) {
    for e in fs::read_dir(p).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            unlock(&e.path());
        } else if m.permissions().readonly() {
            let mut pr = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            pr.set_readonly(false);
            let _ = fs::set_permissions(e.path(), pr);
        }
    }
}

/// Der ausgeschriebene Pfad: ohne Verknüpfungen und ohne Windows-Kurznamen wie `MAXMUS~1`, die manche Programme ablehnen.
pub fn full_path(p: &Path) -> std::path::PathBuf {
    let Ok(full) = p.canonicalize() else { return p.to_path_buf() };
    // Windows stellt `\\?\` voran; damit kommt Java als Arbeitsordner nicht zurecht.
    match full
        .to_str()
        .and_then(|t| t.strip_prefix(r"\\?\"))
        .filter(|t| !t.starts_with("UNC"))
    {
        Some(t) => t.into(),
        None => full,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn private_files_and_executables() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("geheim");
        private().open(&f).unwrap().write_all(b"x").unwrap();
        assert!(mode(&f.metadata().unwrap()).is_none_or(|m| m == 0o600));
        make_executable(&f).unwrap();
        assert!(mode(&f.metadata().unwrap()).is_none_or(|m| m & 0o111 == 0o111));
        assert!(make_executable(&d.path().join("fehlt")).is_err());
    }

    #[test]
    fn reads_and_writes_at_a_position() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        let f = File::options().read(true).write(true).create_new(true).open(&p).unwrap();
        write_at(&f, b"hallo welt", 0).unwrap();
        write_at(&f, b"WELT", 6).unwrap();
        let mut b = [0; 4];
        assert_eq!((read_at(&f, &mut b, 6).unwrap(), &b), (4, b"WELT"));
        assert_eq!(read_at(&f, &mut b, 99).unwrap(), 0);
    }

    #[test]
    fn removes_read_only_files_too() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("a");
        fs::create_dir_all(t.join("b")).unwrap();
        fs::write(t.join("b/c"), "x").unwrap();
        let mut p = fs::metadata(t.join("b/c")).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(t.join("b/c"), p).unwrap();
        remove_tree(&t).unwrap();
        assert!(!t.exists());
        remove_tree(&t).unwrap();
    }
}
