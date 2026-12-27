//! Die Dateibefehle eines angemeldeten Benutzers. Jeder Pfad läuft durch `vfs::resolve` und die Prüfung auf Verknüpfungen.

use crate::audit::Entry;
use crate::lock;
use crate::server::{Change, ChangeKind, Shared};
use crate::vfs::{self, Share, Target};
use russh_sftp::protocol::{
    Attrs, Data, File as Item, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle, Status, StatusCode, Version,
};
use russh_sftp::server::{Handler, StatusReply};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_READ: usize = 255 * 1024;
const MAX_HANDLES: usize = 256;
const RENAME: &str = "posix-rename@openssh.com";

type Res<T> = Result<T, StatusReply>;

struct Loc {
    server: String,
    shown: String,
    abs: PathBuf,
    rel: String,
    write: bool,
}

struct Open {
    file: Arc<File>,
    loc: Arc<Loc>,
    writing: bool,
    read: u64,
    written: u64,
}

enum Any {
    File(Open),
    Dir(Vec<Item>),
}

struct Inner {
    srv: Arc<Shared>,
    shares: Vec<Share>,
    user: String,
    ip: IpAddr,
    open: Mutex<HashMap<Vec<u8>, Any>>,
    next: std::sync::atomic::AtomicU64,
}

#[derive(Clone)]
pub struct Files(Arc<Inner>);

fn denied() -> StatusReply {
    StatusCode::PermissionDenied.into()
}

fn failure() -> StatusReply {
    StatusCode::Failure.into()
}

fn code(e: &io::Error) -> StatusReply {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => StatusCode::NoSuchFile,
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
    .into()
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".into(),
        language_tag: "en-US".into(),
    }
}

fn secs(t: io::Result<SystemTime>) -> u32 {
    let d = t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    d.map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

fn attrs_of(dir: bool, size: u64, mtime: u32, atime: u32, write: bool) -> FileAttributes {
    let perm = match (dir, write) {
        (true, true) => 0o040_755,
        (true, false) => 0o040_555,
        (false, true) => 0o100_644,
        (false, false) => 0o100_444,
    };
    FileAttributes {
        size: Some(if dir { 4096 } else { size }),
        uid: Some(0),
        gid: Some(0),
        user: Some("trm".into()),
        group: Some("trm".into()),
        permissions: Some(perm),
        atime: Some(atime),
        mtime: Some(mtime),
    }
}

fn attrs(m: &fs::Metadata, write: bool) -> FileAttributes {
    attrs_of(m.is_dir(), m.len(), secs(m.modified()), secs(m.accessed()), write)
}

fn root_attrs() -> FileAttributes {
    let now = secs(Ok(SystemTime::now()));
    attrs_of(true, 0, now, now, true)
}

fn set_times(f: &File, a: &FileAttributes) -> io::Result<()> {
    let at = |s: u32| UNIX_EPOCH + Duration::from_secs(s.into());
    match a.mtime {
        Some(m) => f.set_times(fs::FileTimes::new().set_modified(at(m)).set_accessed(at(a.atime.unwrap_or(m)))),
        None => Ok(()),
    }
}

#[cfg(unix)]
fn read_at(f: &File, b: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, b, at)
}

#[cfg(windows)]
fn read_at(f: &File, b: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, b, at)
}

fn write_at(f: &File, mut b: &[u8], mut at: u64) -> io::Result<()> {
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

/// Zwei SSH-Zeichenketten (Länge, dann Bytes) aus einer Erweiterungsanfrage.
fn two_strings(b: &[u8]) -> Option<(String, String)> {
    let next = |b: &[u8]| {
        let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
        let s = b.get(4..4usize.checked_add(n)?)?;
        Some((String::from_utf8(s.to_vec()).ok()?, 4 + n))
    };
    let (a, used) = next(b)?;
    Some((a, next(&b[used..])?.0))
}

impl Inner {
    fn note(&self, kind: &'static str, l: Option<&Loc>, bytes: Option<u64>, detail: Option<String>) {
        self.srv.audit.record(Entry {
            kind,
            user: self.user.clone(),
            ip: self.ip.to_string(),
            server_id: l.map(|l| l.server.clone()),
            path: l.map(|l| l.shown.clone()),
            bytes,
            detail,
            ..Entry::default()
        });
    }

    fn changed(&self, l: &Loc, kind: ChangeKind) {
        self.srv.host.changed(Change {
            user: self.user.clone(),
            server_id: l.server.clone(),
            rel: l.rel.clone(),
            kind,
        });
    }

    /// `Ok(None)`: das virtuelle Wurzelverzeichnis.
    fn find(&self, path: &str, write: bool) -> Res<Option<Loc>> {
        let (share, rel) = match vfs::resolve(&self.shares, path) {
            None => return Err(StatusCode::NoSuchFile.into()),
            Some(Target::Root) if write => {
                self.note("denied", None, None, Some(format!("Wurzelverzeichnis: {path}")));
                return Err(denied());
            }
            Some(Target::Root) => return Ok(None),
            Some(Target::In(s, rel)) => (s, rel),
        };
        let l = Loc {
            server: share.id.clone(),
            shown: format!("/{}{}{rel}", share.slug, if rel.is_empty() { "" } else { "/" }),
            abs: vfs::place(&share.dir, &rel),
            write: share.write,
            rel,
        };
        let why = if write && !l.write {
            "nur lesen"
        } else if !vfs::free_of_links(&share.dir, &l.rel) {
            "Verknüpfung blockiert"
        } else {
            return Ok(Some(l));
        };
        self.note("denied", Some(&l), None, Some(why.into()));
        Err(denied())
    }

    /// Ein Ziel, das verändert werden soll. Der Server-Ordner selbst bleibt immer erhalten.
    fn target(&self, path: &str) -> Res<Loc> {
        self.find(path, true)?.filter(|l| !l.rel.is_empty()).ok_or_else(denied)
    }

    fn put(&self, a: Any) -> Res<SftpHandle> {
        let mut m = lock(&self.open);
        if m.len() >= MAX_HANDLES {
            return Err(failure());
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        m.insert(n.to_string().into_bytes(), a);
        Ok(n.to_string().into())
    }

    fn file<T>(&self, h: &SftpHandle, f: impl FnOnce(&mut Open) -> T) -> Res<T> {
        match lock(&self.open).get_mut(h.as_bytes()) {
            Some(Any::File(o)) => Ok(f(o)),
            _ => Err(failure()),
        }
    }

    fn writable(&self, h: &SftpHandle) -> Res<Arc<File>> {
        self.file(h, |o| o.writing.then(|| o.file.clone()))?.ok_or_else(denied)
    }

    fn stat(&self, path: &str) -> Res<FileAttributes> {
        match self.find(path, false)? {
            None => Ok(root_attrs()),
            Some(l) => fs::metadata(&l.abs).map(|m| attrs(&m, l.write)).map_err(|e| code(&e)),
        }
    }

    fn list(&self, path: &str) -> Res<Vec<Item>> {
        let Some(l) = self.find(path, false)? else {
            return Ok(self.shares.iter().map(|s| Item::new(s.slug.clone(), root_attrs())).collect());
        };
        let mut out = vec![];
        for e in fs::read_dir(&l.abs).map_err(|e| code(&e))?.flatten() {
            // Verknüpfungen und ungültige Namen bleiben unsichtbar.
            let Some(name) = e.file_name().to_str().filter(|n| !vfs::bad_name(n)).map(str::to_string) else {
                continue;
            };
            if let Ok(m) = fs::symlink_metadata(e.path()) {
                if !m.file_type().is_symlink() {
                    out.push(Item::new(name, attrs(&m, l.write)));
                }
            }
        }
        // Clients holen die Liste häppchenweise vom Ende her ab.
        out.sort_by(|a, b| b.filename.cmp(&a.filename));
        Ok(out)
    }

    fn open(&self, path: &str, flags: OpenFlags) -> Res<SftpHandle> {
        let writing = flags.intersects(OpenFlags::WRITE | OpenFlags::APPEND | OpenFlags::CREATE | OpenFlags::TRUNCATE);
        let l = self.find(path, writing)?.filter(|l| !l.rel.is_empty()).ok_or_else(failure)?;
        if l.abs.is_dir() {
            return Err(failure());
        }
        let file = fs::OpenOptions::from(flags).open(&l.abs).map_err(|e| code(&e))?;
        self.put(Any::File(Open {
            file: Arc::new(file),
            loc: Arc::new(l),
            writing,
            read: 0,
            written: 0,
        }))
    }

    fn read(&self, h: &SftpHandle, at: u64, len: u32) -> Res<Vec<u8>> {
        let f = self.file(h, |o| o.file.clone())?;
        let mut b = vec![0; (len as usize).min(MAX_READ)];
        let n = read_at(&f, &mut b, at).map_err(|e| code(&e))?;
        if n == 0 && len > 0 {
            return Err(StatusCode::Eof.into());
        }
        b.truncate(n);
        self.file(h, |o| o.read += n as u64)?;
        Ok(b)
    }

    fn write(&self, h: &SftpHandle, at: u64, data: &[u8]) -> Res<()> {
        let f = self.writable(h)?;
        write_at(&f, data, at).map_err(|e| code(&e))?;
        self.file(h, |o| o.written += data.len() as u64)
    }

    fn close(&self, h: &SftpHandle) -> Res<()> {
        let a = lock(&self.open).remove(h.as_bytes()).ok_or_else(failure)?;
        if let Any::File(o) = a {
            // Erst schließen, dann melden: Unter Windows wäre die Datei sonst für den Sicherheitscheck gesperrt.
            drop(o.file);
            if o.written > 0 || (o.writing && o.read == 0) {
                self.note("upload", Some(&o.loc), Some(o.written), None);
                self.changed(&o.loc, ChangeKind::Write);
            } else if o.read > 0 {
                self.note("download", Some(&o.loc), Some(o.read), None);
            }
        }
        Ok(())
    }

    fn act(&self, path: &str, kind: &'static str, what: ChangeKind, f: impl FnOnce(&Loc) -> io::Result<()>) -> Res<()> {
        let l = self.target(path)?;
        f(&l).map_err(|e| code(&e))?;
        self.note(kind, Some(&l), None, None);
        self.changed(&l, what);
        Ok(())
    }

    fn rename(&self, from: &str, to: &str, replace: bool) -> Res<()> {
        let (a, b) = (self.target(from)?, self.target(to)?);
        if !replace && fs::symlink_metadata(&b.abs).is_ok() {
            return Err(failure());
        }
        fs::rename(&a.abs, &b.abs).map_err(|e| code(&e))?;
        self.note("rename", Some(&a), None, Some(format!("→ {}", b.shown)));
        self.changed(&b, ChangeKind::Rename);
        Ok(())
    }
}

impl Files {
    pub fn new(srv: Arc<Shared>, shares: Vec<Share>, user: String, ip: IpAddr) -> Files {
        Files(Arc::new(Inner {
            srv,
            shares,
            user,
            ip,
            open: Mutex::default(),
            next: std::sync::atomic::AtomicU64::new(1),
        }))
    }

    /// Dateizugriffe können dauern und laufen deshalb abseits der Netzwerk-Fäden.
    async fn run<T: Send + 'static>(&self, f: impl FnOnce(&Inner) -> Res<T> + Send + 'static) -> Res<T> {
        let i = self.0.clone();
        tokio::task::spawn_blocking(move || f(&i)).await.unwrap_or_else(|_| Err(failure()))
    }
}

impl Handler for Files {
    type Error = StatusReply;

    fn unimplemented(&self) -> StatusReply {
        StatusCode::OpUnsupported.into()
    }

    async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Res<Version> {
        let mut v = Version::new();
        v.extensions.insert(RENAME.into(), "1".into());
        Ok(v)
    }

    async fn realpath(&mut self, id: u32, path: String) -> Res<Name> {
        let p = vfs::normalize(&path.replace('\\', "/"));
        Ok(Name {
            id,
            files: vec![Item::dummy(p)],
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Res<Attrs> {
        let attrs = self.run(move |i| i.stat(&path)).await?;
        Ok(Attrs { id, attrs })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Res<Attrs> {
        self.stat(id, path).await
    }

    async fn fstat(&mut self, id: u32, h: SftpHandle) -> Res<Attrs> {
        let attrs = self
            .run(move |i| {
                let (f, w) = i.file(&h, |o| (o.file.clone(), o.loc.write))?;
                f.metadata().map(|m| attrs(&m, w)).map_err(|e| code(&e))
            })
            .await?;
        Ok(Attrs { id, attrs })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Res<Handle> {
        let handle = self.run(move |i| i.put(Any::Dir(i.list(&path)?))).await?;
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, h: SftpHandle) -> Res<Name> {
        match lock(&self.0.open).get_mut(h.as_bytes()) {
            Some(Any::Dir(l)) if l.is_empty() => Err(StatusCode::Eof.into()),
            Some(Any::Dir(l)) => {
                let mut files = l.split_off(l.len().saturating_sub(100));
                files.reverse();
                Ok(Name { id, files })
            }
            _ => Err(failure()),
        }
    }

    async fn open(&mut self, id: u32, path: String, flags: OpenFlags, _: FileAttributes) -> Res<Handle> {
        let handle = self.run(move |i| i.open(&path, flags)).await?;
        Ok(Handle { id, handle })
    }

    async fn read(&mut self, id: u32, h: SftpHandle, at: u64, len: u32) -> Res<Data> {
        let data = self.run(move |i| i.read(&h, at, len)).await?;
        Ok(Data { id, data })
    }

    async fn write(&mut self, id: u32, h: SftpHandle, at: u64, data: Vec<u8>) -> Res<Status> {
        self.run(move |i| i.write(&h, at, &data)).await?;
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, h: SftpHandle) -> Res<Status> {
        self.run(move |i| i.close(&h)).await?;
        Ok(ok(id))
    }

    async fn fsetstat(&mut self, id: u32, h: SftpHandle, a: FileAttributes) -> Res<Status> {
        self.run(move |i| set_times(&*i.writable(&h)?, &a).map_err(|e| code(&e))).await?;
        Ok(ok(id))
    }

    async fn setstat(&mut self, id: u32, path: String, a: FileAttributes) -> Res<Status> {
        self.run(move |i| {
            let l = i.target(&path)?;
            // Nur die Änderungszeit zählt; Rechte vergibt allein die App.
            if a.mtime.is_none() || l.abs.is_dir() {
                return fs::metadata(&l.abs).map(|_| ()).map_err(|e| code(&e));
            }
            let f = fs::OpenOptions::new().write(true).open(&l.abs);
            f.and_then(|f| set_times(&f, &a)).map_err(|e| code(&e))
        })
        .await?;
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, path: String) -> Res<Status> {
        self.run(move |i| i.act(&path, "delete", ChangeKind::Delete, |l| fs::remove_file(&l.abs)))
            .await?;
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Res<Status> {
        self.run(move |i| i.act(&path, "rmdir", ChangeKind::Rmdir, |l| fs::remove_dir(&l.abs)))
            .await?;
        Ok(ok(id))
    }

    async fn mkdir(&mut self, id: u32, path: String, _: FileAttributes) -> Res<Status> {
        self.run(move |i| i.act(&path, "mkdir", ChangeKind::Mkdir, |l| fs::create_dir(&l.abs)))
            .await?;
        Ok(ok(id))
    }

    async fn rename(&mut self, id: u32, from: String, to: String) -> Res<Status> {
        self.run(move |i| i.rename(&from, &to, false)).await?;
        Ok(ok(id))
    }

    async fn extended(&mut self, id: u32, request: String, data: Vec<u8>) -> Res<Packet> {
        if request != RENAME {
            return Err(self.unimplemented());
        }
        let (from, to) = two_strings(&data).ok_or(StatusCode::BadMessage)?;
        self.run(move |i| i.rename(&from, &to, true)).await?;
        Ok(Packet::Status(ok(id)))
    }

    async fn symlink(&mut self, _: u32, _: String, _: String) -> Res<Status> {
        self.0.note("denied", None, None, Some("Verknüpfung anlegen".into()));
        Err(denied())
    }
}
