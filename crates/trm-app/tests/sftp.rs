//! SFTP über die App: Einstellungen, Benutzer, Uploads mit Sicherheitscheck, Aufräumen nach dem Löschen eines Servers.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use russh::client;
use russh::keys::PublicKeyOrCertificate;
use russh_sftp::client::SftpSession;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use trm_app::sys::testing::MockSys;
use trm_app::vault::{MemVault, Vault};
use trm_platform::Os;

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

fn call(e: &Env, c: &str, a: Value) -> Value {
    e.app.handle(c, a).unwrap_or_else(|x| panic!("{c}: {}", x.error))
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

async fn connect(st: &Value, pw: &str) -> Option<(client::Handle<Client>, SftpSession)> {
    let port = u16::try_from(st["port"].as_u64().unwrap()).unwrap();
    let who = Client(st["fingerprint"].as_str().unwrap().into());
    let mut c = client::connect(Arc::default(), ("127.0.0.1", port), who).await.ok()?;
    if !c.authenticate_password("max", pw).await.ok()?.success() {
        return None;
    }
    let ch = c.channel_open_session().await.ok()?;
    ch.request_subsystem(true, "sftp").await.ok()?;
    let s = SftpSession::new(ch.into_stream()).await.ok()?;
    Some((c, s))
}

#[test]
fn upload_over_sftp_reaches_the_app() {
    let sys = Arc::new(MockSys::default());
    let state = r#"{"BackendState":"Running","Self":{"TailscaleIPs":["100.1.2.3"],"DNSName":"pc.tail1.ts.net."}}"#;
    sys.answer("tailscale status", 0, state);
    let mut m = http(true);
    fabric(&mut m);
    let e = env_with(m, sys.clone());
    let mut i = create_input("Mein Server", None);
    i["input"]["loader"] = "fabric".into();
    let id = call(&e, "servers.create", i)["id"].as_str().unwrap().to_string();

    let st = call(&e, "sftp.status", Value::Null);
    assert_eq!((st["enabled"].clone(), st["running"].clone()), (json!(false), json!(false)));
    assert!(st.get("fingerprint").is_none(), "ohne SFTP entsteht kein Schlüssel");
    for bad in [json!(80), json!("abc"), json!(70_000)] {
        assert!(e.app.handle("sftp.setPort", bad).is_err());
    }
    call(&e, "sftp.setPort", json!(free_port()));
    let st = call(&e, "sftp.setEnabled", json!(true));
    assert_eq!(st["running"], true, "{st}");
    let kinds: Vec<&str> = st["addresses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["host"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["192.168.1.20", "pc.tail1.ts.net"]);

    let pw = call(&e, "sftp.generatePassword", Value::Null).as_str().unwrap().to_string();
    let grants = json!([{ "serverId": id, "write": true }]);
    let u = call(&e, "sftp.users.create", json!({ "name": "max", "password": pw, "grants": grants }));
    assert_eq!((u["hasPassword"].clone(), u.get("passwordHash")), (json!(true), None));
    assert!(e
        .app
        .handle("sftp.users.create", json!({ "name": "max", "password": pw, "grants": [] }))
        .is_err());

    let (conn, s) = e.rt.block_on(connect(&st, &pw)).unwrap();
    let put = |s: &SftpSession, p: &str| {
        e.rt.block_on(async {
            let mut f = s.create(p).await.ok()?;
            f.write_all(b"keine echte Jar").await.ok()?;
            f.shutdown().await.ok()
        })
    };
    put(&s, "/Mein-Server/mods/test.jar").unwrap();
    until("sftp.change", || {
        let ev = e.events.lock().unwrap();
        ev.iter()
            .any(|(n, p)| n == "sftp.change" && p["rel"] == "mods/test.jar" && p["isMod"] == true && p["needsRestart"] == false)
    });
    until("Sicherheitscheck", || {
        let l = call(&e, "security.list", json!({ "serverId": id }));
        l.as_array().unwrap().iter().any(|v| v["file"] == "test.jar")
    });
    // Erst unter einem Zwischennamen hochladen, dann umbenennen: genauso prüfen.
    put(&s, "/Mein-Server/mods/zwei.jar.part").unwrap();
    e.rt.block_on(s.rename("/Mein-Server/mods/zwei.jar.part", "/Mein-Server/mods/zwei.jar"))
        .unwrap();
    until("Sicherheitscheck nach dem Umbenennen", || {
        let l = call(&e, "security.list", json!({ "serverId": id }));
        l.as_array().unwrap().iter().any(|v| v["file"] == "zwei.jar")
    });
    until("Verbindung sichtbar", || {
        call(&e, "sftp.status", Value::Null)["connections"][0]["user"] == "max"
    });
    assert_eq!(call(&e, "sftp.audit", Value::Null)[0]["kind"], "rename");

    // Rechte ändern trennt die Verbindung.
    let less = json!({ "name": "max", "grants": [{ "serverId": id, "write": false }] });
    call(&e, "sftp.users.update", less);
    until("getrennt", || conn.is_closed());
    let (conn, s) = e.rt.block_on(connect(&st, &pw)).unwrap();
    assert!(put(&s, "/Mein-Server/x.txt").is_none(), "nur lesen");

    // Gelöschter Server: keine Freigabe und keine Verbindung mehr.
    call(&e, "servers.delete", json!(id));
    until("Freigabe weg", || {
        call(&e, "sftp.status", Value::Null)["users"][0]["grants"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    until("getrennt", || conn.is_closed());

    // TRM-Connect: nur, wenn ein Programm für den Link eingerichtet ist.
    let to = json!({ "host": "pc.tail1.ts.net", "port": 2022, "user": "max" });
    assert_eq!(call(&e, "sftp.openInConnect", to.clone()), false);
    if e.app.dirs.os == Os::Windows {
        sys.answer("reg query HKCR\\trm-connect", 0, "x");
    } else {
        sys.answer("xdg-mime query default x-scheme-handler/trm-connect", 0, "trm-connect.desktop\n");
    }
    assert_eq!(call(&e, "sftp.openInConnect", to), true);
    assert!(e
        .app
        .handle("sftp.openInConnect", json!({ "host": "a b", "port": 1, "user": "x" }))
        .is_err());

    // Der Fingerprint bleibt nach Aus- und Einschalten gleich, ein belegter Port wird erklärt.
    assert_eq!(call(&e, "sftp.setEnabled", json!(false))["running"], false);
    let busy = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    call(&e, "sftp.setPort", json!(busy.local_addr().unwrap().port()));
    let now = call(&e, "sftp.setEnabled", json!(true));
    assert!(now["error"].as_str().unwrap().contains("anderen Programm"), "{now}");
    assert_eq!(now["fingerprint"], st["fingerprint"]);
    call(&e, "sftp.users.remove", json!("max"));
    assert_eq!(call(&e, "sftp.status", Value::Null)["users"], json!([]));
    e.app.shutdown(false);
}

/// Ein Schlüsselbund, der sich sperren lässt.
#[derive(Default)]
struct Lockable(MemVault, AtomicBool);

impl Vault for Lockable {
    fn get(&self, name: &str) -> Option<String> {
        self.look(name).ok().flatten()
    }
    fn look(&self, name: &str) -> Result<Option<String>, String> {
        if self.1.load(Ordering::SeqCst) {
            return Err("Der Schlüsselbund ist gesperrt.".into());
        }
        Ok(self.0.get(name))
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.set(name, value)
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        self.0.delete(name)
    }
}

#[test]
fn a_locked_keyring_does_not_replace_the_host_key() {
    let v = Arc::new(Lockable::default());
    let old = trm_sftp::keys::generate_host_key().unwrap();
    v.set("sftp-hostkey", &old).unwrap();
    v.1.store(true, Ordering::SeqCst);
    let e = build(http(true), Arc::default(), v.clone());
    call(&e, "sftp.setPort", json!(free_port()));
    let st = call(&e, "sftp.setEnabled", json!(true));
    assert_eq!(st["running"], false);
    assert!(st["error"].as_str().unwrap().contains("gesperrt"), "{st}");
    v.1.store(false, Ordering::SeqCst);
    let st = call(&e, "sftp.setEnabled", json!(true));
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["fingerprint"], trm_sftp::keys::fingerprint(&old).unwrap());
    e.app.shutdown(false);
}
