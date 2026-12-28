//! Uploads von der Webseite: Stücke annehmen, Fortsetzen, Prüfsumme prüfen, ablegen und rückgängig machen.

use crate::protocol::{classify, ApiError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub const EXTENSIONS: [&str; 5] = ["jar", "zip", "mrpack", "mcpack", "mcaddon"];
const MAX_HISTORY: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Undo {
    Files { paths: Vec<String> },
    Backup { file: String },
}

#[derive(Debug)]
pub struct Placed {
    pub kind: &'static str,
    pub undo: Undo,
    pub warnings: Vec<String>,
}

/// Was die App zu einem Upload beiträgt.
pub trait UploadHost: Send + Sync {
    fn limit_bytes(&self) -> u64;
    fn server_name(&self, id: &str) -> Option<String>;
    /// Verschiebt die geprüfte Datei an ihren Platz im Server-Ordner.
    fn place(&self, id: &str, file: &Path, name: &str) -> Result<Placed, String>;
    /// Startet einen laufenden Server mit Vorwarnung neu. `false`: Er lief nicht.
    fn restart(&self, id: &str) -> Result<bool, String>;
    fn undo(&self, id: &str, kind: &str, undo: &Undo) -> Result<(), String>;
    fn upload_changed(&self, record: &Value);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    time: u64,
    uploader: String,
    server_id: String,
    server_name: String,
    file_name: String,
    kind: String,
    pub size: u64,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    undoable: bool,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    rec: Record,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    undo: Option<Undo>,
}

#[derive(Default, Serialize, Deserialize)]
struct History {
    items: Vec<Stored>,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct PartMeta {
    size: u64,
    sha256: String,
}

#[derive(Clone)]
struct Active {
    server_id: String,
    file_name: String,
    size: u64,
    sha256: String,
    restart: bool,
    received: u64,
    last: Option<Instant>,
}

pub struct Begin {
    pub id: String,
    pub server_id: String,
    pub file_name: String,
    pub size: u64,
    pub sha256: String,
    pub restart_after: bool,
    pub uploader: String,
}

pub enum End {
    Done {
        kind: &'static str,
        warnings: Vec<String>,
    },
    /// Es fehlen noch Daten; so viele sind da.
    Incomplete(u64),
}

#[derive(Default)]
struct Inner {
    active: HashMap<String, Active>,
    /// Werden gerade geprüft und abgelegt; so lange darf niemand dieselbe Datei neu beginnen.
    finishing: HashSet<String>,
    history: History,
}

pub struct Uploads {
    host: Arc<dyn UploadHost>,
    parts: PathBuf,
    file: PathBuf,
    st: Mutex<Inner>,
}

/// Gibt die Kennung frei, egal wie das Ablegen ausgeht.
struct Finishing<'a>(&'a Uploads, &'a str);

impl Drop for Finishing<'_> {
    fn drop(&mut self) {
        self.0.lock().finishing.remove(self.1);
    }
}

fn fail(m: impl Into<String>) -> ApiError {
    let m = m.into();
    ApiError::new(classify(&m), m)
}

fn unknown() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "Unbekannter Upload.")
}

fn sha_file(p: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p)?, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

fn now_ms() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    d.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Uploads {
    pub fn open(dir: &Path, host: Arc<dyn UploadHost>) -> Uploads {
        let (parts, file) = (dir.join("parts"), dir.join("uploads.json"));
        let _ = fs::create_dir_all(&parts);
        let mut history: History = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for i in history.items.iter_mut().filter(|i| i.rec.status == "receiving") {
            i.rec.status = "failed".into();
            i.rec.error = Some("Unterbrochen. Wird bei erneuter Verbindung fortgesetzt.".into());
        }
        // Wer eine Woche nicht weitermacht, setzt nicht mehr fort.
        for e in fs::read_dir(&parts).into_iter().flatten().flatten() {
            let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > Duration::from_secs(7 * 86_400)) {
                let _ = fs::remove_file(e.path());
            }
        }
        Uploads {
            host,
            parts,
            file,
            st: Mutex::new(Inner {
                history,
                ..Inner::default()
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.st.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn history(&self) -> Value {
        let st = self.lock();
        serde_json::to_value(st.history.items.iter().map(|i| &i.rec).collect::<Vec<_>>()).unwrap_or_default()
    }

    pub fn record(&self, id: &str) -> Option<Record> {
        self.lock().history.items.iter().find(|i| i.rec.id == id).map(|i| i.rec.clone())
    }

    fn part(&self, id: &str) -> PathBuf {
        self.parts.join(format!("{id}.part"))
    }

    fn drop_part(&self, id: &str) {
        let _ = fs::remove_file(self.part(id));
        let _ = fs::remove_file(self.parts.join(format!("{id}.part.json")));
    }

    /// Ändert den Verlaufseintrag, speichert ihn und meldet ihn an Oberfläche und Webseite.
    fn note(&self, id: &str, f: impl FnOnce(&mut Stored)) {
        let rec = {
            let mut st = self.lock();
            let Some(i) = st.history.items.iter_mut().find(|i| i.rec.id == id) else {
                return;
            };
            f(i);
            let v = serde_json::to_value(&i.rec).unwrap_or_default();
            st.history.items.truncate(MAX_HISTORY);
            let tmp = self.file.with_extension("json.tmp");
            if let Ok(t) = serde_json::to_vec(&st.history) {
                let _ = fs::write(&tmp, t).and_then(|()| fs::rename(&tmp, &self.file));
            }
            v
        };
        self.host.upload_changed(&rec);
    }

    fn failed(&self, id: &str, e: ApiError) -> ApiError {
        self.lock().active.remove(id);
        self.drop_part(id);
        self.note(id, |i| {
            i.rec.status = "failed".into();
            i.rec.error = Some(e.error.clone());
            i.rec.undoable = false;
        });
        e
    }

    /// Bereitet den Empfang vor. Liefert, wie viele Bytes schon da sind.
    pub fn begin(&self, b: Begin) -> Result<u64, ApiError> {
        let file_name = b.file_name.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
        let name = self.host.server_name(&b.server_id);
        let ext = Path::new(&file_name).extension().map(|e| e.to_string_lossy().to_lowercase());
        {
            let mut st = self.lock();
            if st.finishing.contains(&b.id) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "Diese Datei wird gerade eingebaut. Warte, bis das fertig ist.",
                ));
            }
            let items = &mut st.history.items;
            let old = items.iter().position(|i| i.rec.id == b.id).map(|i| items.remove(i));
            // Ein fertiger Upload bleibt rückgängig machbar, auch wenn dieselbe Datei noch einmal kommt.
            if let Some(mut o) = old.filter(|o| o.undo.is_some() && o.rec.status == "done") {
                o.rec.id = format!("{}-{}", b.id, o.rec.time);
                items.insert(0, o);
            }
            let rec = Record {
                id: b.id.clone(),
                time: now_ms(),
                uploader: b.uploader,
                server_id: b.server_id.clone(),
                server_name: name.clone().unwrap_or_else(|| b.server_id.clone()),
                file_name: file_name.clone(),
                kind: String::new(),
                size: b.size,
                status: "receiving".into(),
                received: None,
                error: None,
                warnings: vec![],
                undoable: false,
            };
            items.insert(0, Stored { rec, undo: None });
        }
        let limit = self.host.limit_bytes();
        let refuse = if name.is_none() {
            Some("Server nicht gefunden.".to_string())
        } else if !ext.as_deref().is_some_and(|e| EXTENSIONS.contains(&e)) {
            Some(format!(
                "Dateityp nicht erlaubt: {}",
                ext.map_or(file_name.clone(), |e| format!(".{e}"))
            ))
        } else if b.size > limit {
            Some(format!("Die Datei ist größer als das Limit von {} MB.", limit / 1_048_576))
        } else {
            None
        };
        if let Some(m) = refuse {
            return Err(self.failed(&b.id, fail(m)));
        }
        let part = self.part(&b.id);
        let meta_file = self.parts.join(format!("{}.part.json", b.id));
        let meta = PartMeta {
            size: b.size,
            sha256: b.sha256.to_lowercase(),
        };
        let same = fs::read(&meta_file)
            .ok()
            .and_then(|t| serde_json::from_slice::<PartMeta>(&t).ok())
            .is_some_and(|k| k == meta);
        // Fortsetzen nur bei gleicher Größe und Prüfsumme.
        let received = if same {
            fs::metadata(&part).map_or(0, |m| m.len().min(b.size))
        } else {
            0
        };
        let io = |e: std::io::Error| ApiError::new(ErrorCode::Internal, format!("Die Datei konnte nicht gespeichert werden: {e}"));
        let prepare = || {
            if received == 0 {
                fs::write(&part, b"")?;
            }
            fs::write(&meta_file, serde_json::to_vec(&meta).map_err(std::io::Error::other)?)
        };
        prepare().map_err(|e| self.failed(&b.id, io(e)))?;
        let a = Active {
            server_id: b.server_id,
            file_name,
            size: b.size,
            sha256: meta.sha256,
            restart: b.restart_after,
            received,
            last: None,
        };
        self.lock().active.insert(b.id.clone(), a);
        self.note(&b.id, |i| i.rec.received = Some(received));
        Ok(received)
    }

    /// Nimmt ein Stück an. Passt der Versatz nicht, kommt der aktuelle Stand zurück; der Absender sendet ab dort erneut.
    pub fn chunk(&self, id: &str, offset: u64, data: &[u8]) -> Result<u64, ApiError> {
        let mut st = self.lock();
        let a = st.active.get_mut(id).ok_or_else(unknown)?;
        if offset != a.received {
            return Ok(a.received);
        }
        let len = data.len() as u64;
        if data.is_empty() || a.received + len > a.size {
            drop(st);
            return Err(self.failed(id, fail("Ungültige Datenmenge.")));
        }
        let write = || {
            let mut f = fs::OpenOptions::new().write(true).open(self.part(id))?;
            f.seek(SeekFrom::Start(offset))?;
            f.write_all(data)
        };
        if let Err(e) = write() {
            // Der Stand bleibt; ein neuer Versuch überschreibt das angefangene Stück.
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("Die Datei konnte nicht gespeichert werden: {e}"),
            ));
        }
        a.received += len;
        let n = a.received;
        let show = n == a.size || a.last.is_none_or(|t| t.elapsed() > Duration::from_millis(250));
        if show {
            a.last = Some(Instant::now());
        }
        drop(st);
        if show {
            self.note(id, |i| i.rec.received = Some(n));
        }
        Ok(n)
    }

    pub fn end(&self, id: &str) -> Result<End, ApiError> {
        let a = {
            let mut st = self.lock();
            let a = st.active.get(id).ok_or_else(unknown)?;
            if a.received != a.size {
                return Ok(End::Incomplete(a.received));
            }
            // Ab hier gehört die Datei nur noch diesem Aufruf.
            st.finishing.insert(id.to_string());
            st.active.remove(id).ok_or_else(unknown)?
        };
        let _busy = Finishing(self, id);
        let part = self.part(id);
        let place = || {
            if sha_file(&part).map_err(|e| e.to_string())? != a.sha256 {
                return Err("Die Prüfsumme stimmt nicht überein. Die Datei wurde nicht installiert.".to_string());
            }
            self.host.place(&a.server_id, &part, &a.file_name)
        };
        let Placed { kind, undo, mut warnings } = place().map_err(|e| self.failed(id, fail(e)))?;
        self.drop_part(id);
        if a.restart {
            match self.host.restart(&a.server_id) {
                Ok(true) => warnings.push("Server wurde neu gestartet.".into()),
                Ok(false) => warnings.push("Der Server lief nicht, daher kein Neustart.".into()),
                Err(e) => warnings.push(format!("Neustart fehlgeschlagen: {e}")),
            }
        }
        self.note(id, |i| {
            i.rec.status = "done".into();
            i.rec.kind = kind.into();
            i.rec.warnings.clone_from(&warnings);
            i.rec.error = None;
            i.rec.undoable = true;
            i.rec.received = Some(a.size);
            i.undo = Some(undo);
        });
        Ok(End::Done { kind, warnings })
    }

    pub fn cancel(&self, id: &str) {
        if self.lock().active.contains_key(id) {
            self.failed(id, fail("Abgebrochen."));
        }
    }

    pub fn undo(&self, id: &str) -> Result<(), ApiError> {
        let (server, kind, undo) = {
            let st = self.lock();
            let i = st.history.items.iter().find(|i| i.rec.id == id && i.rec.status == "done");
            i.and_then(|i| Some((i.rec.server_id.clone(), i.rec.kind.clone(), i.undo.clone()?)))
        }
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgs, "Dieser Upload kann nicht rückgängig gemacht werden."))?;
        if self.host.server_name(&server).is_none() {
            return Err(fail("Der Server existiert nicht mehr."));
        }
        self.host.undo(&server, &kind, &undo).map_err(fail)?;
        self.note(id, |i| {
            i.rec.status = "undone".into();
            i.rec.undoable = false;
        });
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    /// Der Neustart nach dem Ablegen dauert, bis der Test ihn weiterlässt.
    struct Slow(Barrier);

    impl UploadHost for Slow {
        fn limit_bytes(&self) -> u64 {
            100
        }
        fn server_name(&self, _: &str) -> Option<String> {
            Some("S".into())
        }
        fn place(&self, _: &str, _: &Path, _: &str) -> Result<Placed, String> {
            let undo = Undo::Files {
                paths: vec!["a.jar".into()],
            };
            Ok(Placed {
                kind: "mod",
                undo,
                warnings: vec![],
            })
        }
        fn restart(&self, _: &str) -> Result<bool, String> {
            self.0.wait();
            self.0.wait();
            Ok(true)
        }
        fn undo(&self, _: &str, _: &str, _: &Undo) -> Result<(), String> {
            Ok(())
        }
        fn upload_changed(&self, _: &Value) {}
    }

    #[test]
    fn beginning_again_while_it_is_being_placed_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let host = Arc::new(Slow(Barrier::new(2)));
        let u = Uploads::open(d.path(), host.clone());
        let begin = || {
            u.begin(Begin {
                id: "upl-1".into(),
                server_id: "s".into(),
                file_name: "a.jar".into(),
                size: 3,
                sha256: hex::encode(Sha256::digest(b"abc")),
                restart_after: true,
                uploader: "Max".into(),
            })
        };
        assert_eq!(begin().unwrap(), 0);
        assert_eq!(u.chunk("upl-1", 0, b"abc").unwrap(), 3);
        std::thread::scope(|s| {
            let end = s.spawn(|| u.end("upl-1"));
            host.0.wait();
            let again = begin();
            u.cancel("upl-1");
            host.0.wait();
            assert_eq!(again.unwrap_err().code, ErrorCode::Conflict);
            assert!(matches!(end.join().unwrap(), Ok(End::Done { .. })));
        });
        // Der Eintrag gehört noch zum ersten Durchgang und bleibt rückgängig machbar. Danach geht es wieder von vorn.
        assert_eq!(u.record("upl-1").unwrap().status, "done");
        assert_eq!(begin().unwrap(), 0);
        assert_eq!(u.history().as_array().unwrap().len(), 2);
    }
}
