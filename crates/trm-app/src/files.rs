//! Datei-Manager: Zugriff nur innerhalb des Ordners eines Servers.

use crate::install::remove_tree;
use crate::paths;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_EDIT: u64 = 2 * 1024 * 1024;
const MAX_UPLOAD: u64 = 2 * 1024 * 1024 * 1024;
/// Interne Ordner von TRM-Craft (unter Windows ist Groß-/Kleinschreibung egal, deshalb Vergleich in Kleinbuchstaben).
const HIDDEN: [&str; 2] = [".trm", ".world-import"];

pub struct ServerFiles {
    root: PathBuf,
}

fn io(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "Die Datei oder der Ordner existiert nicht.".into(),
        std::io::ErrorKind::PermissionDenied => "Zugriff verweigert (Datei gesperrt oder keine Rechte).".into(),
        _ => e.to_string(),
    }
}

fn clean(rel: &str) -> String {
    rel.replace('\\', "/").trim_matches('/').to_string()
}

fn hidden(name: &str) -> bool {
    HIDDEN.contains(&name.to_lowercase().trim_end_matches(['.', ' ']))
}

impl ServerFiles {
    pub fn new(root: PathBuf) -> ServerFiles {
        ServerFiles { root }
    }

    pub fn path(&self, rel: &str) -> Result<PathBuf, String> {
        let n = clean(rel);
        if n.is_empty() {
            return Ok(self.root.clone());
        }
        if n.split('/').any(hidden) {
            return Err("Dieser Ordner ist geschützt.".into());
        }
        paths::join(&self.root, &n)
    }

    fn unprotected(rel: &str, what: &str) -> Result<(), String> {
        let n = clean(rel).to_lowercase();
        if n.is_empty() || n == "server.jar" {
            return Err(format!("Das kann nicht {what} werden."));
        }
        Ok(())
    }

    pub fn list(&self, rel: &str) -> Result<Value, String> {
        let mut v: Vec<(bool, String, u64, f64)> = fs::read_dir(self.path(rel)?)
            .map_err(io)?
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                // `metadata` des Ziels; eine tote Verknüpfung soll nicht die ganze Liste verhindern.
                let m = fs::metadata(e.path()).or_else(|_| e.metadata()).ok()?;
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0.0, |d| d.as_millis() as f64);
                (!hidden(&name)).then(|| (m.is_dir(), name, if m.is_dir() { 0 } else { m.len() }, t))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        Ok(v.into_iter()
            .map(|(dir, name, size, t)| json!({ "name": name, "dir": dir, "size": size, "modified": t }))
            .collect())
    }

    pub fn read(&self, rel: &str) -> Result<Value, String> {
        let p = self.path(rel)?;
        let m = fs::metadata(&p).map_err(io)?;
        if !m.is_file() {
            return Err("Keine Datei.".into());
        }
        if m.len() > MAX_EDIT {
            return Err("Die Datei ist zu groß zum Bearbeiten (über 2 MB).".into());
        }
        let b = fs::read(&p).map_err(io)?;
        if b.contains(&0) {
            return Err("Binärdateien können nicht bearbeitet werden.".into());
        }
        Ok(json!({ "content": String::from_utf8_lossy(&b), "size": m.len() }))
    }

    pub fn write(&self, rel: &str, content: &str) -> Result<(), String> {
        let p = self.path(rel)?;
        if p == self.root || p.is_dir() {
            return Err("Keine Datei.".into());
        }
        if content.len() as u64 > MAX_EDIT {
            return Err("Inhalt ist zu groß.".into());
        }
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).map_err(io)?;
        }
        write_atomic(&p, content.as_bytes()).map_err(io)
    }

    pub fn mkdir(&self, rel: &str) -> Result<(), String> {
        fs::create_dir_all(self.path(rel)?).map_err(io)
    }

    pub fn delete(&self, rel: &str) -> Result<(), String> {
        Self::unprotected(rel, "gelöscht")?;
        let p = self.path(rel)?;
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => remove_tree(&p).map_err(io),
            Ok(_) => fs::remove_file(&p).map_err(io),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(e)),
        }
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        Self::unprotected(from, "verschoben")?;
        let (a, b) = (self.path(from)?, self.path(to)?);
        if b.starts_with(&a) && a != b {
            return Err("Ein Ordner kann nicht in sich selbst verschoben werden.".into());
        }
        // Nur Groß-/Kleinschreibung ändern ist unter Windows dieselbe Datei und trotzdem erlaubt.
        let same = a.canonicalize().ok().is_some_and(|x| b.canonicalize().ok() == Some(x));
        if b.symlink_metadata().is_ok() && (!same || a == b) {
            return Err("Das Ziel existiert bereits.".into());
        }
        if let Some(d) = b.parent() {
            fs::create_dir_all(d).map_err(io)?;
        }
        fs::rename(a, b).map_err(io)
    }

    /// Entpackt eine ZIP in einen gleichnamigen Ordner neben der Datei.
    pub fn unzip(&self, rel: &str) -> Result<(), String> {
        let zip = self.path(rel)?;
        if !zip.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            return Err("Nur ZIP-Dateien können entpackt werden.".into());
        }
        let dest = zip.with_extension("");
        if dest.exists() {
            return Err("Der Zielordner existiert bereits.".into());
        }
        trm_java::archive::extract_zip_file(&zip, &dest).map(drop).map_err(|e| {
            let _ = remove_tree(&dest);
            e.to_string()
        })
    }

    /// Kopiert lokale Dateien in einen Unterordner. Liefert, wie viele es waren.
    pub fn upload(&self, dir: &str, sources: &[PathBuf]) -> Result<usize, String> {
        let dir = self.path(dir)?;
        fs::create_dir_all(&dir).map_err(io)?;
        let mut jobs = Vec::new();
        for src in sources {
            let name: String = src
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .chars()
                .map(|c| if c.is_control() || "<>:\"|?*\\/".contains(c) { '_' } else { c })
                .collect();
            let m = fs::metadata(src).map_err(io)?;
            if name.is_empty() || name.starts_with('.') || !m.is_file() || m.len() > MAX_UPLOAD {
                continue;
            }
            let dest = dir.join(paths::relative(&name)?);
            if dest.exists() {
                return Err(format!("{name} existiert bereits."));
            }
            jobs.push((src, dest));
        }
        for (src, dest) in &jobs {
            fs::copy(src, dest).map_err(io)?;
        }
        Ok(jobs.len())
    }
}

/// Erst daneben schreiben, dann umbenennen: Bei einem Absturz bleibt die alte Datei vollständig.
pub fn write_atomic(p: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut n = p.file_name().unwrap_or_default().to_os_string();
    n.push(".trm-tmp");
    let tmp = p.with_file_name(n);
    fs::write(&tmp, data)?;
    fs::rename(&tmp, p).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_round_and_protection() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("s");
        fs::create_dir_all(root.join(".trm")).unwrap();
        fs::write(root.join("server.jar"), [0u8, 1]).unwrap();
        let f = ServerFiles::new(root.clone());
        f.write("plugins/a/config.yml", "x: ä\n").unwrap();
        assert_eq!(f.read("plugins\\a\\config.yml").unwrap()["content"], "x: ä\n");
        let l = f.list("").unwrap();
        assert_eq!(l.as_array().unwrap().len(), 2, "interne Ordner sind unsichtbar: {l}");
        assert_eq!(l[0]["name"], "plugins");
        assert!(f.read("server.jar").unwrap_err().contains("Binär"));
        for p in ["", "server.jar", "/server.jar/", "SERVER.JAR"] {
            assert!(f.delete(p).is_err(), "{p}");
        }
        for p in ["../x", ".trm/players.json", ".TRM/x", "a/../../x"] {
            assert!(f.write(p, "x").is_err(), "{p}");
        }
        f.rename("plugins/a", "plugins/b").unwrap();
        assert!(f.rename("plugins", "plugins/b/c").is_err());
        assert!(f.rename("plugins/b", "server.jar").is_err());
        f.delete("plugins").unwrap();
        assert!(!root.join("plugins").exists());
    }

    #[test]
    fn upload_and_unzip() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("s");
        fs::create_dir_all(&root).unwrap();
        let src = d.path().join("q");
        fs::create_dir_all(src.join("tief")).unwrap();
        fs::write(src.join("tief/a.txt"), "hallo").unwrap();
        let zip = d.path().join("paket.zip");
        crate::ziputil::pack(
            &src,
            &zip,
            &crate::ziputil::Pack {
                exclude_top: &[],
                only: None,
                skip: None,
            },
        )
        .unwrap();
        let f = ServerFiles::new(root.clone());
        assert_eq!(f.upload("in", std::slice::from_ref(&zip)).unwrap(), 1);
        assert!(f.upload("in", std::slice::from_ref(&zip)).unwrap_err().contains("existiert"));
        f.unzip("in/paket.zip").unwrap();
        assert_eq!(fs::read_to_string(root.join("in/paket/tief/a.txt")).unwrap(), "hallo");
        assert!(f.unzip("in/paket.zip").is_err());
    }
}
