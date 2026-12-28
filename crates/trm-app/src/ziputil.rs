//! ZIP-Dateien schreiben: Backups und Welt-Export. Große Welten werden gestreamt, nie ganz in den Speicher geladen.

use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::Path;
use zip::write::SimpleFileOptions;

pub struct Pack<'a> {
    /// Ordner und Dateien der obersten Ebene, die fehlen sollen.
    pub exclude_top: &'a [&'a str],
    /// Wenn gesetzt: nur diese Einträge der obersten Ebene.
    pub only: Option<&'a [String]>,
    /// Dieser Ordner wird übersprungen (z. B. ein Backup-Ordner innerhalb des Servers).
    pub skip: Option<&'a Path>,
}

/// Wird von laufenden Servern exklusiv gesperrt und gehört in kein Backup.
const LOCK_FILE: &str = "session.lock";

/// Packt den Inhalt von `src` nach `dest` (erst `.part`, dann umbenennen). Verknüpfungen werden nicht verfolgt.
/// Liefert, was fehlt, weil ein anderes Programm es gesperrt hält.
pub fn pack(src: &Path, dest: &Path, o: &Pack) -> io::Result<Vec<String>> {
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p)?;
    }
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let tmp = dest.with_file_name(name);
    let mut missing = Vec::new();
    let done = (|| {
        let mut z = zip::ZipWriter::new(BufWriter::new(File::create(&tmp)?));
        for e in sorted(src)? {
            let top = e.file_name().to_string_lossy().into_owned();
            if o.exclude_top.contains(&top.as_str()) || o.only.is_some_and(|l| !l.contains(&top)) {
                continue;
            }
            add(&mut z, &e.path(), &top, o.skip, &tmp, &mut missing)?;
        }
        z.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()
    })();
    match done.and_then(|()| fs::rename(&tmp, dest)) {
        Ok(()) => Ok(missing),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn sorted(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut v = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    v.sort_by_key(fs::DirEntry::file_name);
    Ok(v)
}

fn gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

/// Unter Windows sperren laufende Server einzelne Dateien, z. B. Plugins ihre Datenbank (`ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`).
fn locked(e: &io::Error) -> bool {
    trm_platform::WINDOWS && matches!(e.raw_os_error(), Some(32 | 33))
}

/// Unterscheidet beim Kopieren, ob das Lesen oder das Schreiben scheiterte: Nur eine nicht lesbare Datei darf fehlen.
struct Source {
    file: File,
    locked: bool,
}
impl io::Read for Source {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.file.read(b).inspect_err(|e| self.locked = locked(e))
    }
}

fn add(
    z: &mut zip::ZipWriter<BufWriter<File>>,
    path: &Path,
    name: &str,
    skip: Option<&Path>,
    tmp: &Path,
    missing: &mut Vec<String>,
) -> io::Result<()> {
    if skip == Some(path) || path == tmp || path.file_name().is_some_and(|n| n == LOCK_FILE) {
        return Ok(());
    }
    // Ein laufender Server legt ständig Dateien an und löscht sie: Was inzwischen fehlt, ist kein Fehler.
    let meta = match fs::symlink_metadata(path) {
        Err(e) if gone(&e) => return Ok(()),
        m => m?,
    };
    let opts = SimpleFileOptions::default().large_file(meta.len() >= u64::from(u32::MAX) / 2);
    if meta.is_dir() {
        z.add_directory(format!("{name}/"), opts)?;
        let list = match sorted(path) {
            Err(e) if gone(&e) => return Ok(()),
            l => l?,
        };
        for e in list {
            let sub = format!("{name}/{}", e.file_name().to_string_lossy());
            add(z, &e.path(), &sub, skip, tmp, missing)?;
        }
    } else if meta.is_file() {
        let mut f = match File::open(path) {
            Err(e) if gone(&e) => return Ok(()),
            Err(e) if locked(&e) => {
                missing.push(name.into());
                return Ok(());
            }
            f => Source { file: f?, locked: false },
        };
        let opts = match trm_platform::files::mode(&meta) {
            Some(m) => opts.unix_permissions(m),
            None => opts,
        };
        z.start_file(name, opts)?;
        match io::copy(&mut f, z) {
            Err(_) if f.locked => {
                z.abort_file()?;
                missing.push(name.into());
            }
            r => drop(r?),
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_locked_file_does_not_stop_the_backup() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("s");
        fs::create_dir_all(s.join("plugins")).unwrap();
        for f in ["plugins/a.db", "plugins/b.yml", "plugins/c.db"] {
            fs::write(s.join(f), "inhalt").unwrap();
        }
        // Gar nicht zu öffnen, und (wie H2) zu öffnen, aber nicht zu lesen.
        let _a = File::options().read(true).share_mode(0).open(s.join("plugins/a.db")).unwrap();
        let c = File::options().read(true).write(true).open(s.join("plugins/c.db")).unwrap();
        c.lock().unwrap();
        let p = Pack {
            exclude_top: &[],
            only: None,
            skip: None,
        };
        let zip = d.path().join("b.zip");
        assert_eq!(pack(&s, &zip, &p).unwrap(), ["plugins/a.db", "plugins/c.db"]);
        let z = zip::ZipArchive::new(File::open(zip).unwrap()).unwrap();
        let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(
            names.iter().any(|n| n == "plugins/b.yml") && !names.iter().any(|n| n.ends_with(".db")),
            "{names:?}"
        );
    }
}
