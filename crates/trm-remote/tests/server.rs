//! Der API-Server allein, mit einer Attrappe statt der App: Neustart auf demselben Port, WebSocket-Grenzen, Rechte an Ereignissen.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use trm_remote::devices::Perms;
use trm_remote::guard::Role;
use trm_remote::protocol::ApiError;
use trm_remote::server::{Backend, Config, Info, Server};
use trm_remote::uploads::{Placed, Undo, UploadHost};

struct App {
    port: u16,
    max_role: Mutex<Role>,
    /// Größe der Übersicht in `hello`.
    big: usize,
    changed: AtomicUsize,
    running: AtomicUsize,
    /// Solange `true`, warten alle Befehle.
    hold: Mutex<bool>,
    go: Condvar,
}

impl UploadHost for App {
    fn limit_bytes(&self) -> u64 {
        1 << 20
    }
    fn server_name(&self, _: &str) -> Option<String> {
        None
    }
    fn place(&self, _: &str, _: &Path, _: &str) -> Result<Placed, String> {
        Err("nicht nötig".into())
    }
    fn restart(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn undo(&self, _: &str, _: &str, _: &Undo) -> Result<(), String> {
        Ok(())
    }
    fn upload_changed(&self, _: &Value) {}
}

impl Backend for App {
    fn config(&self) -> Config {
        Config {
            enabled: true,
            direct: false,
            port: self.port,
            origins: vec![],
            public_host: String::new(),
            max_role: *self.max_role.lock().unwrap(),
        }
    }
    fn info(&self) -> Info {
        Info {
            app_version: "2".into(),
            device_name: "PC".into(),
        }
    }
    fn exec(&self, _: &str, _: Value) -> Result<Value, ApiError> {
        self.running.fetch_add(1, Ordering::SeqCst);
        let held = self.hold.lock().unwrap();
        drop(self.go.wait_while(held, |h| *h).unwrap());
        Ok(json!("fertig"))
    }
    fn summaries(&self) -> Value {
        json!(["x".repeat(self.big)])
    }
    fn changed(&self) {
        self.changed.fetch_add(1, Ordering::SeqCst);
    }
}

struct T {
    rt: tokio::runtime::Runtime,
    app: Arc<App>,
    srv: Arc<Server>,
    port: u16,
    _dir: tempfile::TempDir,
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl T {
    /// Zwischen „Port ist frei“ und dem Start kann ihn ein anderer Test belegen, dann eben mit dem nächsten.
    fn new(second: Duration, big: usize) -> T {
        (0..20).find_map(|_| T::attempt(second, big)).unwrap()
    }

    fn attempt(second: Duration, big: usize) -> Option<T> {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let app = Arc::new(App {
            port,
            max_role: Mutex::new(Role::Admin),
            big,
            changed: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            hold: Mutex::new(false),
            go: Condvar::new(),
        });
        let d = tempfile::tempdir().unwrap();
        let srv = Server::new(d.path().join("devices.json"), d.path(), app.clone(), app.clone(), second);
        let rt = tokio::runtime::Runtime::new().unwrap();
        srv.start(rt.handle(), None).ok()?;
        Some(T {
            rt,
            app,
            srv,
            port,
            _dir: d,
        })
    }

    fn token(&self, role: Role) -> String {
        let perms = Perms { upload: true };
        let (d, _) = self.srv.devices().add("Web", perms, Role::Admin, None, 0).unwrap();
        let far = 1_000_000_000;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let now = u64::try_from(now.as_millis()).unwrap();
        self.srv.sessions().mint(&d, "Max", role, Role::Admin, far, now).unwrap().0
    }

    fn hold(&self, on: bool) {
        *self.app.hold.lock().unwrap() = on;
        self.app.go.notify_all();
    }

    /// Verbindet und meldet sich an, liest aber noch nichts.
    fn ws(&self, token: &str) -> Ws {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let head = "GET /api/v1/ws HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        s.write_all(head.as_bytes()).unwrap();
        let mut got = vec![];
        while !got.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            s.read_exact(&mut b).unwrap();
            got.push(b[0]);
        }
        assert!(got.starts_with(b"HTTP/1.1 101"));
        let mut w = Ws(s);
        w.send(&json!({"type": "auth", "token": token}));
        w
    }

    fn hello(&self, role: Role) -> (Ws, String) {
        let token = self.token(role);
        let mut w = self.ws(&token);
        assert_eq!(w.next()["type"], "hello");
        (w, token)
    }
}

/// Schlägt ein Test fehl, dürfen wartende Befehle das Ende nicht aufhalten.
impl Drop for T {
    fn drop(&mut self) {
        self.hold(false);
    }
}

/// Kleiner WebSocket-Client. Die Maske ist null, der Inhalt bleibt also lesbar.
struct Ws(TcpStream);

impl Ws {
    fn send(&mut self, v: &Value) {
        let t = v.to_string();
        let mut f = vec![0x81, 0x80 | 126];
        f.extend(u16::try_from(t.len()).unwrap().to_be_bytes());
        f.extend([0; 4]);
        f.extend(t.as_bytes());
        self.0.write_all(&f).unwrap();
    }

    /// Nächster Text; beim Schließen `{"close": code}`.
    fn next(&mut self) -> Value {
        loop {
            let mut h = [0; 2];
            self.0.read_exact(&mut h).unwrap();
            let n = match h[1] {
                126 => {
                    let mut b = [0; 2];
                    self.0.read_exact(&mut b).unwrap();
                    u64::from(u16::from_be_bytes(b))
                }
                127 => {
                    let mut b = [0; 8];
                    self.0.read_exact(&mut b).unwrap();
                    u64::from_be_bytes(b)
                }
                n => n.into(),
            };
            let mut b = vec![0; usize::try_from(n).unwrap()];
            self.0.read_exact(&mut b).unwrap();
            match h[0] & 0x0f {
                1 => return serde_json::from_slice(&b).unwrap(),
                8 => return json!({"close": u16::from_be_bytes([b[0], b[1]])}),
                _ => {}
            }
        }
    }
}

const SEC: Duration = Duration::from_secs(1);

#[test]
fn restarting_on_the_same_port_always_works() {
    let t = T::new(SEC, 0);
    for i in 0..50 {
        // Eine offene Verbindung hält den alten Server noch kurz am Leben.
        let _open = TcpStream::connect(("127.0.0.1", t.port)).unwrap();
        if i % 2 == 0 {
            t.srv.stop();
        }
        t.srv.start(t.rt.handle(), None).unwrap_or_else(|e| panic!("Durchgang {i}: {e}"));
    }
    // Ein fremdes Programm auf dem Port bleibt ein Fehler.
    t.srv.stop();
    let mut other = None;
    until("Port frei", || {
        other = TcpListener::bind(("127.0.0.1", t.port)).ok();
        other.is_some()
    });
    assert!(t.srv.start(t.rt.handle(), None).unwrap_err().contains("schon belegt"));
}

#[test]
fn a_viewer_gets_no_admin_events() {
    let t = T::new(SEC, 0);
    let ((mut viewer, _), (mut admin, _)) = (t.hello(Role::Viewer), t.hello(Role::Admin));
    let secret = ["sftp.status", "net.tunnel", "problems.new", "bench.progress"];
    for w in [&mut viewer, &mut admin] {
        w.send(&json!({"type": "subscribe", "events": [secret[0], secret[1], secret[2], secret[3], "servers.status"]}));
        w.send(&json!({"type": "ping"}));
        assert_eq!(w.next()["type"], "pong");
    }
    let send = || {
        secret.iter().for_each(|e| t.srv.forward(e, &json!({"user": "max"})));
        t.srv.forward("servers.status", &json!({"id": "a"}));
    };
    send();
    assert_eq!(viewer.next()["event"], "servers.status", "alles andere darf nicht ankommen");
    for e in secret {
        assert_eq!(admin.next()["event"], e);
    }
    assert_eq!(admin.next()["event"], "servers.status");
    // Die Obergrenze wurde gesenkt: Sie gilt auch für bestehende Verbindungen.
    *t.app.max_role.lock().unwrap() = Role::Viewer;
    send();
    assert_eq!(admin.next()["event"], "servers.status");
}

#[test]
fn no_commands_after_logging_out() {
    let t = T::new(SEC, 0);
    let cmd = json!({"type": "cmd", "id": "c-01", "command": "servers.list"});
    // Abmelden trennt sofort.
    let (mut w, token) = t.hello(Role::Admin);
    w.send(&cmd);
    assert_eq!(w.next()["ok"], true);
    let mut http = TcpStream::connect(("127.0.0.1", t.port)).unwrap();
    let ask = format!(
        "DELETE /api/v1/sessions/current HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAuthorization: Bearer {token}\r\n\r\n"
    );
    http.write_all(ask.as_bytes()).unwrap();
    let mut a = String::new();
    http.read_to_string(&mut a).unwrap();
    assert!(a.starts_with("HTTP/1.1 200"), "{a}");
    assert_eq!(w.next()["close"], 4401);
    // Eine abgelaufene Sitzung nimmt keinen Befehl mehr an, auch vor dem nächsten Herzschlag.
    let (mut w, token) = t.hello(Role::Admin);
    t.srv.sessions().revoke(&token);
    w.send(&cmd);
    assert_eq!(w.next()["close"], 4401);
    assert_eq!(t.app.running.load(Ordering::SeqCst), 1);
}

#[test]
fn waiting_commands_are_limited_and_end_with_the_session() {
    let t = T::new(SEC, 0);
    let (mut w, token) = t.hello(Role::Admin);
    t.hold(true);
    for i in 0..100 {
        w.send(&json!({"type": "cmd", "id": format!("c-{i:03}"), "command": "servers.list"}));
    }
    // 64 bleiben offen, der Rest wird sofort abgelehnt.
    for i in 64..100 {
        let r = w.next();
        assert_eq!(
            (r["id"].clone(), r["code"].clone()),
            (json!(format!("c-{i:03}")), json!("rate_limited"))
        );
    }
    until("16 laufen", || t.app.running.load(Ordering::SeqCst) == 16);
    // Was noch wartet, läuft nach dem Ende der Sitzung nicht mehr los.
    t.srv.sessions().revoke(&token);
    t.hold(false);
    let all: Vec<Value> = (0..64).map(|_| w.next()).collect();
    assert_eq!(all.iter().filter(|r| r["ok"] == true).count(), 16);
    assert_eq!(all.iter().filter(|r| r["code"] == "unauthorized").count(), 48);
}

#[test]
fn a_browser_that_stops_reading_is_dropped() {
    // Schon die Begrüßung passt nicht mehr in die Puffer.
    let t = T::new(Duration::from_millis(20), 40_000_000);
    let token = t.token(Role::Viewer);
    let _silent = t.ws(&token);
    until("getrennt nach hello", || t.app.changed.load(Ordering::SeqCst) == 2);

    // Dasselbe bei gebündelten Logzeilen.
    let t = T::new(Duration::from_millis(20), 0);
    let (mut w, _) = t.hello(Role::Viewer);
    w.send(&json!({"type": "subscribe", "events": ["servers.log"]}));
    w.send(&json!({"type": "ping"}));
    while w.next()["type"] != "pong" {}
    let line = "x".repeat(400_000);
    (0..100).for_each(|_| t.srv.forward("servers.log", &json!({"id": "a", "line": line})));
    until("getrennt nach Logzeilen", || t.app.changed.load(Ordering::SeqCst) == 2);
}
