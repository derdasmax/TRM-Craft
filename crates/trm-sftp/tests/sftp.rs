//! Echte SSH-Verbindungen gegen den Server: Anmeldung, Dateien, Ausbruchsversuche, Sperren.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use russh::client;
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use trm_sftp::server::{Change, Host, Server, ServerDir};
use trm_sftp::users::{Create, Grant, Patch};
use trm_sftp::{audit, keys};

const PW: &str = "sehr-geheimes-Passwort";

struct App {
    dirs: Vec<(String, String, std::path::PathBuf)>,
    changes: Mutex<Vec<(String, String)>>,
    closed: AtomicBool,
}

impl Host for App {
    fn servers(&self) -> Vec<ServerDir> {
        let one = |(id, name, dir): &(String, String, std::path::PathBuf)| ServerDir {
            id: id.clone(),
            name: name.clone(),
            dir: dir.clone(),
        };
        self.dirs.iter().map(one).collect()
    }
    fn changed(&self, c: Change) {
        let k = serde_json::to_value(c.kind).unwrap().as_str().unwrap().to_string();
        self.changes.lock().unwrap().push((k, format!("{}:{}", c.server_id, c.rel)));
    }
    fn connections(&self) {}
    fn allowed(&self, peer: std::net::IpAddr) -> bool {
        assert!(peer.is_loopback(), "gefragt wird nach der echten Gegenstelle");
        !self.closed.load(Ordering::SeqCst)
    }
}

struct T {
    d: tempfile::TempDir,
    app: Arc<App>,
    srv: Server,
    port: u16,
    key: String,
}

impl T {
    fn new() -> T {
        let d = tempfile::tempdir().unwrap();
        let mut dirs = vec![];
        for (id, name) in [("a1", "Survival"), ("b2", "Creative"), ("c3", "Geheim")] {
            let dir = d.path().join(id);
            std::fs::create_dir_all(dir.join("mods")).unwrap();
            std::fs::write(dir.join("server.properties"), "motd=Hallo").unwrap();
            dirs.push((id.to_string(), name.to_string(), dir));
        }
        let app = Arc::new(App {
            dirs,
            changes: Mutex::default(),
            closed: AtomicBool::new(false),
        });
        let srv = Server::new(d.path().join("sftp-users.json"), d.path().join("logs/sftp-audit.log"), app.clone());
        let key = keys::generate_host_key().unwrap();
        let port = srv.start(&tokio::runtime::Handle::current(), 0, &key).unwrap();
        let g = |id: &str, write| Grant {
            server_id: id.into(),
            write,
        };
        let c = Create {
            name: "max".into(),
            password: Some(PW.into()),
            public_key: None,
            grants: vec![g("a1", true), g("b2", false)],
        };
        srv.shared.users.create(c).unwrap();
        T { d, app, srv, port, key }
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.d.path().join(rel)
    }

    fn audit(&self) -> Vec<audit::Entry> {
        self.srv.shared.audit.recent(500)
    }

    async fn connect(&self, head: &[u8]) -> client::Handle<Client> {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        s.write_all(head).await.unwrap();
        let want = keys::fingerprint(&self.key).unwrap();
        client::connect_stream(Arc::default(), s, Client(want)).await.unwrap()
    }

    async fn login(&self) -> (client::Handle<Client>, SftpSession) {
        let mut c = self.connect(b"").await;
        assert!(c.authenticate_password("max", PW).await.unwrap().success());
        let s = sftp(&c).await;
        (c, s)
    }
}

async fn sftp(c: &client::Handle<Client>) -> SftpSession {
    let ch = c.channel_open_session().await.unwrap();
    ch.request_subsystem(true, "sftp").await.unwrap();
    SftpSession::new(ch.into_stream()).await.unwrap()
}

/// Prüft bei jeder Verbindung, dass der angezeigte Fingerprint zum Server passt.
struct Client(String);

impl client::Handler for Client {
    type Error = russh::Error;
    async fn check_server_key(&mut self, k: &PublicKeyOrCertificate) -> Result<bool, russh::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = k else {
            return Ok(false);
        };
        Ok(key.fingerprint(russh::keys::HashAlg::Sha256).to_string() == self.0)
    }
}

async fn names(s: &SftpSession, p: &str) -> Vec<String> {
    let mut l: Vec<String> = s.read_dir(p).await.unwrap().map(|e| e.file_name()).collect();
    l.sort();
    l
}

async fn put(s: &SftpSession, p: &str, data: &[u8]) -> bool {
    let Ok(mut f) = s.create(p).await else { return false };
    f.write_all(data).await.is_ok() && f.shutdown().await.is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn files_can_be_managed_and_the_app_hears_about_it() {
    let t = T::new();
    let (_c, s) = t.login().await;
    assert_eq!(names(&s, "/").await, ["Creative", "Survival"]);
    assert_eq!(names(&s, "/Survival").await, ["mods", "server.properties"]);
    assert_eq!(s.canonicalize("/Survival/../x/.").await.unwrap(), "/x");
    let big: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    assert!(put(&s, "/Survival/mods/neu.jar", &big).await);
    assert_eq!(std::fs::read(t.path("a1/mods/neu.jar")).unwrap(), big);
    let mut back = vec![];
    let mut f = s.open("/Survival/mods/neu.jar").await.unwrap();
    f.read_to_end(&mut back).await.unwrap();
    f.shutdown().await.unwrap();
    assert!(back == big);
    let mut m = s.metadata("/Survival/mods/neu.jar").await.unwrap();
    assert_eq!((m.size, m.permissions), (Some(700_000), Some(0o100_644)));
    (m.mtime, m.atime) = (Some(1_600_000_000), Some(1_600_000_000));
    s.set_metadata("/Survival/mods/neu.jar", m).await.unwrap();
    assert_eq!(s.metadata("/Survival/mods/neu.jar").await.unwrap().mtime, Some(1_600_000_000));

    s.create_dir("/Survival/config").await.unwrap();
    s.rename("/Survival/mods/neu.jar", "/Survival/config/x.jar").await.unwrap();
    assert!(put(&s, "/Survival/a.txt", b"a").await);
    assert!(
        s.rename("/Survival/a.txt", "/Survival/server.properties").await.is_err(),
        "nicht überschreiben"
    );
    assert!(s.posix_rename("/Survival/a.txt", "/Survival/server.properties").await.unwrap());
    assert_eq!(std::fs::read(t.path("a1/server.properties")).unwrap(), b"a");
    assert!(s.remove_dir("/Survival/config").await.is_err(), "Ordner ist nicht leer");
    s.remove_file("/Survival/config/x.jar").await.unwrap();
    s.remove_dir("/Survival/config").await.unwrap();

    let ch = t.app.changes.lock().unwrap().clone();
    let has = |k: &str, p: &str| ch.contains(&(k.to_string(), p.to_string()));
    assert!(has("write", "a1:mods/neu.jar") && has("rename", "a1:config/x.jar") && has("mkdir", "a1:config"));
    assert!(has("delete", "a1:config/x.jar") && has("rmdir", "a1:config"), "{ch:?}");
    let a = t.audit();
    let up = a.iter().find(|e| e.kind == "upload" && e.bytes == Some(700_000)).unwrap();
    assert_eq!(up.path.as_deref(), Some("/Survival/mods/neu.jar"));
    assert!(a.iter().any(|e| e.kind == "download" && e.bytes == Some(700_000)));
    let log = std::fs::read_to_string(t.path("logs/sftp-audit.log")).unwrap();
    assert!(log.contains("\"serverId\":\"a1\"") && !log.contains(PW));
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_gets_out_of_the_shared_folders() {
    let t = T::new();
    std::fs::write(t.path("geheim.txt"), "x").unwrap();
    let (_c, s) = t.login().await;
    for p in [
        "/../geheim.txt",
        "/Survival/../../geheim.txt",
        "/Geheim/server.properties",
        "/etc/passwd",
    ] {
        assert!(s.read(p).await.is_err(), "{p}");
    }
    for p in ["/neu.txt", "/Survival/..\\..\\x", "/Survival/a.txt:strom", "/Creative/neu.txt"] {
        assert!(!put(&s, p, b"x").await, "{p}");
    }
    assert!(s.symlink("/Survival/link", "/etc").await.is_err());
    for p in ["/Survival", "/Creative/server.properties", "/Creative/mods"] {
        assert!(s.remove_dir(p).await.is_err() && s.remove_file(p).await.is_err() && s.rename(p, "/Survival/weg").await.is_err());
    }
    assert_eq!(s.read("/Creative/server.properties").await.unwrap(), b"motd=Hallo");
    let link = |to: &std::path::Path, name: &str| trm_platform::files::symlink(to, &t.path(name)).unwrap();
    // Windows erlaubt Verknüpfungen nur mit Sonderrechten.
    if link(t.d.path(), "a1/raus") && link(&t.path("gibtsnicht"), "a1/leer") {
        assert_eq!(names(&s, "/Survival").await, ["mods", "server.properties"]);
        assert!(s.read("/Survival/raus/geheim.txt").await.is_err());
        assert!(!put(&s, "/Survival/raus/neu.txt", b"x").await && !put(&s, "/Survival/leer", b"x").await);
        assert!(!t.path("gibtsnicht").exists() && !t.path("neu.txt").exists());
    }
    assert!(t.path("a1").is_dir() && !t.path("b2/neu.txt").exists());
    assert!(t.audit().iter().any(|e| e.kind == "denied"));
}

#[tokio::test(flavor = "multi_thread")]
async fn login_rules() {
    let t = T::new();
    // Schlüssel.
    let secret = keys::parse_host_key(&keys::generate_host_key().unwrap()).unwrap();
    let key = || PrivateKeyWithHashAlg::new(Arc::new(secret.clone()), None);
    assert!(!t.connect(b"").await.authenticate_publickey("max", key()).await.unwrap().success());
    let p = Patch {
        add_public_key: Some(secret.public_key().to_openssh().unwrap()),
        ..Patch::default()
    };
    t.srv.shared.users.update("max", p).unwrap();
    let mut c = t.connect(b"").await;
    assert!(c.authenticate_publickey("max", key()).await.unwrap().success());
    // Keine Shell, keine Befehle.
    let mut ch = c.channel_open_session().await.unwrap();
    ch.exec(true, "id").await.unwrap();
    assert!(matches!(ch.wait().await, Some(russh::ChannelMsg::Failure)));
    assert!(names(&sftp(&c).await, "/").await.len() == 2);

    // Verbindungen: anzeigen und trennen.
    let l = t.srv.shared.connections();
    assert_eq!((l.len(), l[0].user.as_str()), (1, "max"));
    assert!(t.srv.shared.disconnect(&l[0].id));
    for _ in 0..100 {
        if c.is_closed() && t.srv.shared.connections().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(c.is_closed() && t.srv.shared.connections().is_empty());
    assert_eq!(t.audit()[0].kind, "logout");

    let busy = Server::new(t.path("u2"), t.path("l2"), t.app.clone());
    let e = busy.start(&tokio::runtime::Handle::current(), t.port, &t.key).unwrap_err();
    assert!(e.contains("schon von einem anderen Programm"), "{e}");
    t.srv.stop();
    assert!(t.srv.port().is_none());
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", t.port)).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("der Port ist nach dem Stoppen noch offen");
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passwords_lock_only_the_attacker() {
    let t = T::new();
    let evil = b"PROXY TCP4 203.0.113.7 10.0.0.1 5000 2022\r\n";
    let mut c = t.connect(evil).await;
    for i in 0..5 {
        let r = c.authenticate_password("anna", format!("falsches-Passwort-{i}")).await;
        assert!(!r.is_ok_and(|r| r.success()));
    }
    let mut again = t.connect(evil).await;
    assert!(
        !again.authenticate_password("max", PW).await.is_ok_and(|r| r.success()),
        "die Adresse ist gesperrt"
    );
    assert!(t.audit().iter().any(|e| e.kind == "locked" && e.ip == "203.0.113.7"));
    let mut other = t.connect(b"PROXY TCP4 198.51.100.4 10.0.0.1 5000 2022\r\n").await;
    assert!(other.authenticate_password("max", PW).await.unwrap().success());
    assert_eq!(t.srv.shared.connections()[0].ip, "198.51.100.4");
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_connections_from_one_address() {
    let t = T::new();
    let mut open = vec![];
    for _ in 0..5 {
        open.push(t.connect(b"").await);
    }
    let mut s = TcpStream::connect(("127.0.0.1", t.port)).await.unwrap();
    let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut [0; 64])).await.unwrap();
    assert_eq!(n.unwrap_or(0), 0, "die sechste Verbindung wird sofort beendet");
    assert_eq!(open.len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn internal_folders_are_out_of_reach() {
    let t = T::new();
    let q = t.path("a1/.trm/quarantine");
    std::fs::create_dir_all(&q).unwrap();
    std::fs::write(q.join("boese.jar"), "x").unwrap();
    std::fs::write(t.path("a1/.trm/security.json"), "{}").unwrap();
    std::fs::create_dir_all(t.path("a1/.world-import")).unwrap();
    let (_c, s) = t.login().await;
    assert_eq!(names(&s, "/Survival").await, ["mods", "server.properties"]);
    assert!(s.read_dir("/Survival/.trm").await.is_err());
    assert!(s.read("/Survival/.trm/security.json").await.is_err());
    assert!(!put(&s, "/Survival/.trm/security.json", b"{\"ok\":1}").await);
    assert!(s
        .rename("/Survival/.trm/quarantine/boese.jar", "/Survival/mods/lieb.jar")
        .await
        .is_err());
    assert!(s.rename("/Survival/.trm", "/Survival/weg").await.is_err());
    assert!(s.create_dir("/Survival/.TRM").await.is_err());
    assert_eq!(std::fs::read(t.path("a1/.trm/security.json")).unwrap(), b"{}");
    assert!(q.join("boese.jar").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_without_close_is_still_reported() {
    let t = T::new();
    let (c, s) = t.login().await;
    let mut f = s.create("/Survival/mods/halb.jar").await.unwrap();
    f.write_all(b"halbe Datei").await.unwrap();
    f.flush().await.unwrap();
    // Die Verbindung reißt ab; ein CLOSE kommt nie an.
    c.disconnect(russh::Disconnect::ByApplication, "", "").await.unwrap();
    let want = ("write".to_string(), "a1:mods/halb.jar".to_string());
    for _ in 0..200 {
        if t.app.changes.lock().unwrap().contains(&want) {
            assert!(t.audit().iter().any(|e| e.kind == "upload" && e.bytes == Some(11)));
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("der Upload wurde nicht gemeldet");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_kind_of_access_decides_who_gets_in() {
    let t = T::new();
    let (c, _s) = t.login().await;
    t.srv.shared.recheck();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!c.is_closed(), "wer hereindarf, bleibt verbunden");
    t.app.closed.store(true, Ordering::SeqCst);
    t.srv.shared.recheck();
    for _ in 0..200 {
        if c.is_closed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(c.is_closed());
    // Auch ein PROXY-Kopf mit einer Heimnetz-Adresse hilft nicht.
    let mut s = TcpStream::connect(("127.0.0.1", t.port)).await.unwrap();
    let _ = s.write_all(b"PROXY TCP4 192.168.1.5 10.0.0.1 5000 2022\r\n").await;
    let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut [0; 64])).await.unwrap();
    assert_eq!(n.unwrap_or(0), 0, "abgewiesen ohne Banner");
}
