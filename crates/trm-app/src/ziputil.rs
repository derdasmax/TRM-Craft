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
pub fn pack(src: &Path, dest: &Path, o: &Pack) -> io::Result<()> {
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p)?;
    }
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let tmp = dest.with_file_name(name);
    let done = (|| {
        let mut z = zip::ZipWriter::new(BufWriter::new(File::create(&tmp)?));
        for e in sorted(src)? {
            let top = e.file_name().to_string_lossy().into_owned();
            if o.exclude_top.contains(&top.as_str()) || o.only.is_some_and(|l| !l.contains(&top)) {
                continue;
            }
            add(&mut z, &e.path(), &top, o.skip, &tmp)?;
        }
        z.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()
    })();
    match done.and_then(|()| fs::rename(&tmp, dest)) {
        Ok(()) => Ok(()),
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

fn add(z: &mut zip::ZipWriter<BufWriter<File>>, path: &Path, name: &str, skip: Option<&Path>, tmp: &Path) -> io::Result<()> {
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
            add(z, &e.path(), &sub, skip, tmp)?;
        }
    } else if meta.is_file() {
        let mut f = match File::open(path) {
            Err(e) if gone(&e) => return Ok(()),
            f => f?,
        };
        #[cfg(unix)]
        let opts = {
            use std::os::unix::fs::PermissionsExt;
            opts.unix_permissions(meta.permissions().mode() & 0o777)
        };
        z.start_file(name, opts)?;
        io::copy(&mut f, z)?;
    }
    Ok(())
}
