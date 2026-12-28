//! Remote-API über echte Verbindungen: Kopplung, Sitzungen, Befehle, WebSocket, Uploads (`docs/remote-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use trm_app::sys::testing::MockSys;

const SITE: &str = "https://trmcoding.store";

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Prüft eine echte Nachricht gegen `docs/remote-api.schema.json`, auf die sich die Webseite verlässt.
fn valid(name: &str, v: &Value) {
    static ALL: std::sync::LazyLock<std::collections::BTreeMap<String, jsonschema::Validator>> = std::sync::LazyLock::new(|| {
        let d: Value = serde_json::from_str(include_str!("../../../docs/remote-api.schema.json")).unwrap();
        let one = |(k, s): (&String, &Value)| (k.clone(), jsonschema::draft7::new(s).unwrap());
        d["definitions"].as_object().unwrap().iter().map(one).collect()
    });
    let bad: Vec<String> = ALL[name].iter_errors(v).map(|e| format!("{}: {e}", e.instance_path())).collect();
    assert!(bad.is_empty(), "{name} passt nicht zum Vertrag: {bad:#?}\n{v}");
}

/// Welche Beschreibung im Vertrag zu dieser Antwort gehört.
fn answer_kind(method: &str, path: &str, status: u16) -> Option<&'static str> {
    Some(match (method, path.split('?').next()?, status) {
        (_, _, 400..) => "ErrorResponse",
        ("GET", "/info", _) => "Info",
        ("GET", "/me", _) => "Me",
        ("POST", "/pair", _) => "PairResponse",
        ("POST", "/sessions", _) => "SessionResponse",
        ("POST", "/cmd", _) => "CmdResponse",
        ("POST", "/uploads", _) => "UploadBeginResponse",
        ("POST", p, _) if p.ends_with("/finish") => "UploadFinishResponse",
        ("PUT", _, _) => "UploadChunkResponse",
        ("GET", p, _) if p.starts_with("/uploads/") => "UploadStatus",
        _ => return None,
    })
}

struct Api {
    port: u16,
    host: String,
    origin: Option<String>,
    token: String,
}

impl Api {
    fn raw(&self, method: &str, path: &str, kind: &str, body: &[u8]) -> (u16, String, String) {
        let mut c = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.host,
            body.len()
        );
        if let Some(o) = &self.origin {
            head += &format!("Origin: {o}\r\n");
        }
        if !self.token.is_empty() {
            head += &format!("Authorization: Bearer {}\r\n", self.token);
        }
        head += &format!("Content-Type: {kind}\r\n\r\n");
        c.write_all(head.as_bytes()).unwrap();
        let _ = c.write_all(body);
        let mut out = vec![];
        let _ = c.read_to_end(&mut out);
        let t = String::from_utf8_lossy(&out).into_owned();
        let (h, b) = t.split_once("\r\n\r\n").unwrap();
        (h.split(' ').nth(1).unwrap().parse().unwrap(), h.to_lowercase(), b.to_string())
    }
    fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let b = if body.is_null() { String::new() } else { body.to_string() };
        let (s, _, t) = self.raw(method, &format!("/api/v1{path}"), "application/json", b.as_bytes());
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        if let Some(k) = answer_kind(method, path, s) {
            valid(k, &v);
        }
        (s, v)
    }
    fn cmd(&self, c: &str, a: Value) -> (u16, Value) {
        self.call("POST", "/cmd", json!({"command": c, "args": a}))
    }
    fn with(&self, token: &Value) -> Api {
        Api {
            port: self.port,
            host: self.host.clone(),
            origin: self.origin.clone(),
            token: token.as_str().unwrap_or("").into(),
        }
    }
}

fn status(e: &Env) -> Value {
    e.app.handle("remote.status", Value::Null).unwrap()
}

fn set(e: &Env, v: Value) {
    e.app.handle("settings.update", json!({ "remote": v })).unwrap();
}

/// Schaltet den Fernzugriff ein und koppelt eine Webseite.
fn on(e: &Env, max: &str) -> Api {
    let port = free_port();
    set(
        e,
        json!({"enabled": true, "port": port, "allowedOrigins": [SITE], "maxRole": max, "deviceName": "PC"}),
    );
    until("API lauscht", || status(e)["listening"] == true);
    let a = Api {
        port,
        host: "127.0.0.1".into(),
        origin: Some(SITE.into()),
        token: String::new(),
    };
    let s = e.app.handle("remote.pairStart", json!({"upload": true})).unwrap();
    let (c, r) = a.call("POST", "/pair", json!({"code": s["pairing"]["code"], "siteName": "TRM"}));
    assert_eq!((c, r["maxRole"].as_str()), (200, Some(max)), "{r}");
    // Der Code gilt nur einmal.
    let (c, r2) = a.call("POST", "/pair", json!({"code": s["pairing"]["code"]}));
    assert_eq!((c, r2["code"].as_str()), (401, Some("unauthorized")));
    a.with(&r["deviceToken"])
}

fn session(dev: &Api, role: &str) -> Api {
    let (c, r) = dev.call("POST", "/sessions", json!({"user": "Max", "role": role}));
    assert_eq!(c, 200, "{r}");
    dev.with(&r["sessionToken"])
}

#[test]
fn gate_info_and_pairing() {
    let e = env(http(true));
    let dev = on(&e, "admin");
    let open = dev.with(&Value::Null);
    let (c, i) = open.call("GET", "/info", Value::Null);
    assert_eq!(c, 200);
    assert_eq!(
        (i["protocolVersion"].clone(), i["tunnel"].clone(), i["deviceName"].clone()),
        (json!(2), json!(true), json!("PC"))
    );
    let code = |a: &Api| a.call("GET", "/info", Value::Null);
    let mut x = open.with(&Value::Null);
    x.origin = Some("https://boese.de".into());
    assert_eq!((code(&x).0, code(&x).1["code"].clone()), (403, json!("origin_not_allowed")));
    x.origin = None;
    x.host = "boese.de".into();
    assert_eq!((code(&x).0, code(&x).1["code"].clone()), (421, json!("host_not_allowed")));
    let (c, h, _) = open.raw("OPTIONS", "/api/v1/cmd", "x", b"");
    assert!(
        c == 204 && h.contains("access-control-allow-origin: https://trmcoding.store"),
        "{h}"
    );
    let (c, h, _) = open.raw("GET", "/api/v1/info", "x", b"");
    assert!(c == 200 && h.contains("cache-control: no-store") && h.contains("vary: origin"));
    assert_eq!(open.call("GET", "/gibtsnicht", Value::Null).0, 404);
    assert_eq!(open.call("DELETE", "/info", Value::Null).0, 404);
    // Zu viele falsche Codes.
    let wrong = || open.call("POST", "/pair", json!({"code": "AAAA-BBBB"})).0;
    assert!((0..10).any(|_| wrong() == 429));
    assert_eq!(open.call("POST", "/pair", json!({"code": "!"})).0, 400);
    // Ausgeschaltet: niemand kommt mehr durch, der Port ist zu.
    set(&e, json!({"enabled": false}));
    until("API beendet", || std::net::TcpStream::connect(("127.0.0.1", dev.port)).is_err());
}

#[test]
fn roles_commands_and_revoking() {
    let e = env(http(true));
    let dev = on(&e, "moderator");
    assert_eq!(dev.call("GET", "/me", Value::Null).1["kind"], "device");
    let s = session(&dev, "owner");
    let me = s.call("GET", "/me", Value::Null).1;
    assert_eq!((me["role"].clone(), me["user"].clone()), (json!("moderator"), json!("Max")));
    let (c, r) = s.cmd("servers.list", Value::Null);
    assert_eq!((c, r), (200, json!({"ok": true, "result": []})));
    let code = |c: &str, a: Value| {
        let (s, r) = s.cmd(c, a);
        (s, r["code"].as_str().unwrap_or("").to_string())
    };
    assert_eq!(code("servers.kill", json!("x")), (403, "forbidden".into()));
    assert_eq!(code("remote.status", Value::Null), (403, "local_only".into()));
    assert_eq!(code("nope.nope", Value::Null), (404, "unknown_command".into()));
    assert_eq!(code("servers.start", json!("fehlt")).0, 404);
    // Ein Geräte-Token darf keine Befehle ausführen.
    assert_eq!(dev.cmd("servers.list", Value::Null).0, 401);
    assert_eq!(s.call("DELETE", "/sessions/current", Value::Null).0, 200);
    assert_eq!(s.cmd("servers.list", Value::Null).0, 401);
    let s = session(&dev, "viewer");
    let list = e.app.handle("remote.devices", Value::Null).unwrap();
    assert_eq!(list[0]["sessions"], 1);
    e.app.handle("remote.revoke", list[0]["id"].clone()).unwrap();
    assert_eq!(s.cmd("servers.list", Value::Null).0, 401);
    assert_eq!(dev.call("GET", "/me", Value::Null).0, 401);
}

#[test]
fn websocket_talks_and_forwards_events() {
    let e = env(http(true));
    let dev = on(&e, "admin");
    let s = session(&dev, "admin");
    let v = e.app.handle("servers.create", create_input("Web", Some(free_port()))).unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    let open = |origin: &str| {
        let mut r = format!("ws://127.0.0.1:{}/api/v1/ws", dev.port).into_client_request().unwrap();
        r.headers_mut().insert("origin", origin.parse().unwrap());
        e.rt.block_on(tokio_tungstenite::connect_async(r))
    };
    assert!(open("https://boese.de").is_err());
    let mut w = open(SITE).unwrap().0;
    let send = |w: &mut tokio_tungstenite::WebSocketStream<_>, v: Value| {
        e.rt.block_on(w.send(Message::text(v.to_string()))).unwrap();
    };
    let next = |w: &mut tokio_tungstenite::WebSocketStream<_>, want: &dyn Fn(&Value) -> bool| -> Value {
        e.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), async {
                loop {
                    match w.next().await.unwrap().unwrap() {
                        Message::Text(t) => {
                            let v: Value = serde_json::from_str(&t).unwrap();
                            valid("WsOutbound", &v);
                            if want(&v) {
                                return v;
                            }
                        }
                        Message::Close(c) => return json!({"close": u16::from(c.unwrap().code)}),
                        _ => {}
                    }
                }
            })
            .await
            .unwrap()
        })
    };
    send(&mut w, json!({"type": "auth", "token": s.token}));
    let h = next(&mut w, &|_| true);
    assert_eq!(
        (h["type"].clone(), h["role"].clone(), h["servers"][0]["id"].clone()),
        (json!("hello"), json!("admin"), json!(id))
    );
    send(&mut w, json!({"type": "ping"}));
    next(&mut w, &|v| v["type"] == "pong");
    send(&mut w, json!({"type": "cmd", "id": "c-01", "command": "window.close"}));
    assert_eq!(next(&mut w, &|v| v["id"] == "c-01")["code"], "local_only");
    send(&mut w, json!({"type": "subscribe", "events": ["servers.log"], "serverIds": [id]}));
    send(&mut w, json!({"type": "cmd", "id": "c-02", "command": "servers.start", "args": id}));
    // Ereignisse, gebündelte Logzeilen und die regelmäßige Übersicht.
    let (mut started, mut lines, mut snap) = (false, false, false);
    let end = Instant::now() + Duration::from_secs(15);
    while !(started && lines && snap) && Instant::now() < end {
        let v = next(&mut w, &|_| true);
        started |= v["event"] == "servers.event" && v["payload"]["kind"] == "started" && v["payload"]["name"] == "Web";
        lines |= v["event"] == "servers.log" && v["payload"]["lines"][0].is_string();
        snap |= v["type"] == "snapshot";
    }
    assert!(started && lines && snap, "{started} {lines} {snap}");
    // Widerrufen trennt sofort.
    let dev_id = e.app.handle("remote.devices", Value::Null).unwrap()[0]["id"].clone();
    e.app.handle("remote.revoke", dev_id).unwrap();
    assert_eq!(next(&mut w, &|v| v["close"].is_number())["close"], 4401);
    // Ohne Anmeldung wird die Verbindung geschlossen.
    let mut w = open(SITE).unwrap().0;
    assert_eq!(next(&mut w, &|_| true)["code"], "unauthorized");
    let mut w = open(SITE).unwrap().0;
    send(&mut w, json!({"type": "auth", "token": "trs_falsch"}));
    assert_eq!(next(&mut w, &|_| true)["code"], "unauthorized");
    assert_eq!(next(&mut w, &|_| true)["close"], 4401);
}

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (n, t) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn upload(a: &Api, server: &str, name: &str, data: &[u8]) -> (u16, Value) {
    let sum = hex::encode(Sha256::digest(data));
    let (c, r) = a.call(
        "POST",
        "/uploads",
        json!({"serverId": server, "fileName": name, "size": data.len(), "sha256": sum}),
    );
    if c != 200 {
        return (c, r);
    }
    let id = r["uploadId"].as_str().unwrap().to_string();
    let put = |off: usize, part: &[u8]| {
        let (c, _, t) = a.raw(
            "PUT",
            &format!("/api/v1/uploads/{id}?offset={off}"),
            "application/octet-stream",
            part,
        );
        (c, serde_json::from_str::<Value>(&t).unwrap())
    };
    let half = data.len() / 2;
    assert_eq!(put(0, &data[..half]).0, 200);
    // Falscher Versatz: Die Antwort nennt den richtigen Stand.
    let (c, r) = put(0, &data[..3]);
    assert_eq!((c, r["received"].clone(), r["code"].clone()), (409, json!(half), json!("conflict")));
    assert_eq!(a.call("POST", &format!("/uploads/{id}/finish"), Value::Null).0, 409);
    // Verbindung verloren: Die Webseite beginnt neu und setzt fort.
    let (_, r) = a.call(
        "POST",
        "/uploads",
        json!({"uploadId": id, "serverId": server, "fileName": name, "size": data.len(), "sha256": sum}),
    );
    assert_eq!(r["received"], half);
    assert_eq!(put(half, &data[half..]).1["received"], data.len());
    a.call("POST", &format!("/uploads/{id}/finish"), Value::Null)
}

#[test]
fn uploads_land_in_the_right_place_and_can_be_undone() {
    let e = env(http(true));
    let a = session(&on(&e, "admin"), "admin");
    let v = e.app.handle("servers.create", create_input("Web", Some(free_port()))).unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    let dir = e.app.dirs.servers().join(&id);
    let code = |r: (u16, Value)| (r.0, r.1["code"].as_str().unwrap_or("").to_string());
    let jar = zip(&[("fabric.mod.json", "{}")]);
    assert_eq!(code(upload(&a, &id, "m.jar", &jar)), (415, "unsupported_type".into()));
    assert_eq!(code(upload(&a, "gibtsnicht", "m.jar", &jar)), (404, "not_found".into()));
    assert_eq!(code(upload(&a, &id, "m.exe", &jar)), (415, "unsupported_type".into()));
    assert_eq!(
        code(upload(&a, &id, "x.zip", &zip(&[("a.txt", "x")]))),
        (415, "unsupported_type".into())
    );
    // Welt: Der Name kann den Server-Ordner nicht verlassen.
    let (c, r) = upload(
        &a,
        &id,
        "..\\..\\Meine Welt.zip",
        &zip(&[("w/level.dat", "x"), ("w/region/r", "y")]),
    );
    assert_eq!((c, r["kind"].clone()), (200, json!("world")), "{r}");
    assert!(dir.join("Meine Welt/level.dat").exists());
    let (c, r) = upload(&a, &id, "pack.zip", &zip(&[("pack.mcmeta", "{}")]));
    assert_eq!((c, r["kind"].clone()), (200, json!("datapack")), "{r}");
    assert!(dir.join("world/datapacks/pack.zip").exists());
    let list = || e.app.handle("remote.uploads", Value::Null).unwrap();
    let world = list().as_array().unwrap().iter().find(|u| u["kind"] == "world").cloned().unwrap();
    assert_eq!(
        (world["uploader"].clone(), world["undoable"].clone()),
        (json!("Max (TRM)"), json!(true))
    );
    e.app.handle("remote.undo", world["id"].clone()).unwrap();
    assert!(!dir.join("Meine Welt").exists());
    assert!(e.app.handle("remote.undo", world["id"].clone()).is_err());
    // Falsche Prüfsumme: nichts wird abgelegt.
    let bad = "0".repeat(64);
    let (_, r) = a.call(
        "POST",
        "/uploads",
        json!({"uploadId": "falsch-1", "serverId": id, "fileName": "b.zip", "size": 4, "sha256": bad}),
    );
    assert_eq!(r["received"], 0);
    a.raw("PUT", "/api/v1/uploads/falsch-1?offset=0", "application/octet-stream", b"abcd");
    let r = a.call("POST", "/uploads/falsch-1/finish", Value::Null);
    assert_eq!(code(r), (422, "checksum_mismatch".into()));
    assert_eq!(a.call("GET", "/uploads/falsch-1", Value::Null).1["status"], "failed");
    // Zu große Dateien werden vor der Übertragung abgelehnt.
    let big = json!({"serverId": id, "fileName": "b.zip", "size": 1u64 << 40, "sha256": bad});
    assert_eq!(code(a.call("POST", "/uploads", big)), (413, "too_large".into()));
}

#[test]
fn mods_go_through_the_mod_manager() {
    let mut h = http(true);
    fabric(&mut h);
    let e = env(h);
    let a = session(&on(&e, "admin"), "admin");
    let mut i = create_input("Fab", Some(free_port()));
    i["input"]["loader"] = json!("fabric");
    let v = e.app.handle("servers.create", i).unwrap();
    let id = v["id"].as_str().unwrap().to_string();
    let (c, r) = upload(&a, &id, "gut.jar", &zip(&[("fabric.mod.json", "{}")]));
    assert_eq!((c, r["kind"].clone()), (200, json!("mod")), "{r}");
    let list = || e.app.handle("mods.installed", json!(id)).unwrap();
    assert_eq!(list()[0]["file"], "gut.jar");
    let (c, r) = upload(&a, &id, "falsch.jar", &zip(&[("plugin.yml", "x")]));
    assert_eq!((c, r["code"].clone()), (422, json!("wrong_loader")));
    let pack = |mc: &str| {
        let idx = json!({"formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "P", "files": [], "dependencies": {"minecraft": mc, "fabric-loader": "0.16.9"}});
        zip(&[("modrinth.index.json", &idx.to_string()), ("overrides/config/a.txt", mc)])
    };
    assert_eq!(upload(&a, &id, "p.mrpack", &pack("1.20.1")).1["code"], "wrong_loader");
    // Bei laufendem Server würden Mods unter ihm ausgetauscht.
    e.app.handle("servers.start", json!(id)).unwrap();
    assert!(wait_status(&e, &id, "running"));
    let (c, r) = upload(&a, &id, "p.mrpack", &pack("1.21.4"));
    assert!(c >= 400 && r.to_string().contains("Stoppe den Server"), "{c} {r}");
    e.app.handle("servers.stop", json!(id)).unwrap();
    assert!(wait_status(&e, &id, "stopped"));
    let (c, r) = upload(&a, &id, "p.mrpack", &pack("1.21.4"));
    assert_eq!((c, r["kind"].clone()), (200, json!("modpack")), "{r}");
    let cfg = e.app.dirs.servers().join(&id).join("config/a.txt");
    assert!(cfg.exists());
    let ups = e.app.handle("remote.uploads", Value::Null).unwrap();
    // Rückgängig: Modpack über die Sicherung, Mod über die Mod-Verwaltung.
    e.app.handle("remote.undo", ups[0]["id"].clone()).unwrap();
    assert!(!cfg.exists());
    let first = ups.as_array().unwrap().iter().find(|u| u["kind"] == "mod").unwrap();
    e.app.handle("remote.undo", first["id"].clone()).unwrap();
    assert_eq!(list(), json!([]));
}

#[test]
fn claim_and_tunnel() {
    let mut h = http(true);
    let api = "https://api.cloudflare.com/client/v4";
    let cf = |v: Value| json!({"success": true, "errors": [], "result": v}).to_string();
    let t = "https://trmcoding.store/api/trm/claim";
    h.queue
        .lock()
        .unwrap()
        .insert(format!("POST {t}"), vec![(404, String::new()), (200, "{}".into())]);
    for (k, v) in [
        (
            format!("GET {api}/zones?name=meinname.net"),
            json!([{"id": "z1", "name": "meinname.net", "account": {"id": "acc"}}]),
        ),
        (
            format!("GET {api}/accounts/acc/cfd_tunnel?name=TRM-Craft&is_deleted=false"),
            json!([{"id": "tun1", "name": "TRM-Craft"}]),
        ),
        (format!("PUT {api}/accounts/acc/cfd_tunnel/tun1/configurations"), json!({})),
        (
            format!("GET {api}/accounts/acc/cfd_tunnel/tun1/token"),
            json!("dG9rZW4tZnVlci1kZW4tdHVubmVs"),
        ),
        (
            format!("GET {api}/zones/z1/dns_records?type=CNAME&name=craft.meinname.net"),
            json!([]),
        ),
        (format!("POST {api}/zones/z1/dns_records"), json!({"id": "r1"})),
    ] {
        h.texts.insert(k, cf(v));
    }
    h.texts.insert(
        "https://craft.meinname.net/api/v1/info".into(),
        json!({"name": "TRM-Craft"}).to_string(),
    );
    let log = h.log.clone();
    let sys = MockSys::default();
    sys.stand_ins
        .lock()
        .unwrap()
        .push(("cloudflared".into(), env!("CARGO_BIN_EXE_fake-java").into(), vec!["--agent".into()]));
    let e = env_with(h, Arc::new(sys));
    on(&e, "admin");
    let claim = |u: &str| {
        e.app
            .handle("remote.claim", json!({"siteUrl": u, "code": "ABCD-1234", "upload": false}))
    };
    assert!(claim("http://trmcoding.store").unwrap_err().error.contains("https://"));
    assert!(claim("https://andere.de").unwrap_err().error.contains("Erlaubte Webseiten"));
    assert!(claim(SITE).unwrap_err().error.contains("Tunnel"));
    let setup = || {
        e.app
            .handle("remote.tunnel.setup", json!({"domain": "meinname.net", "sub": "craft"}))
    };
    assert!(setup().unwrap_err().error.contains("Cloudflare-API-Token"));
    e.app
        .handle("secrets.set", json!({"name": "cloudflare", "value": "geheim"}))
        .unwrap();
    let r = setup().unwrap_or_else(|x| panic!("{} {:#?}", x.error, log.lock().unwrap()));
    assert_eq!(r["publicUrl"], "https://craft.meinname.net");
    let dir = e.app.dirs.tools.join("cloudflared");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("weiter"), "").unwrap();
    until("Tunnel verbunden", || status(&e)["tunnel"]["phase"] == "connected");
    until("von außen erreichbar", || status(&e)["tunnel"]["reachable"] == true);
    // Der Token taucht nirgends in der Ausgabe auf.
    assert!(!status(&e).to_string().contains("dG9rZW4"));
    let count = || e.app.handle("remote.devices", Value::Null).unwrap().as_array().unwrap().len();
    assert_eq!(count(), 1);
    assert!(claim(SITE).unwrap_err().error.contains("falsch oder abgelaufen"));
    assert_eq!(count(), 1);
    claim(SITE).unwrap();
    assert_eq!(count(), 2);
    // Absturz: cloudflared startet von selbst wieder.
    std::fs::write(dir.join("ende"), "").unwrap();
    until("Absturz bemerkt", || !dir.join("ende").exists());
    until("wieder verbunden", || {
        let t = &status(&e)["tunnel"];
        t["phase"] == "connected" && t["reachable"] == true
    });
    // Anderer Port: Der Tunnel bei Cloudflare zieht mit um.
    let port = free_port();
    set(&e, json!({ "port": port }));
    until("Tunnel zeigt auf den neuen Port", || {
        let to = format!("\"service\":\"http://127.0.0.1:{port}\"");
        log.lock()
            .unwrap()
            .iter()
            .any(|l| l.starts_with("PUT ") && l.contains("/configurations") && l.contains(&to))
    });
    until("API lauscht dort", || status(&e)["listening"] == true && status(&e)["port"] == port);
    // Gestoppt bleibt gestoppt, auch mitten in der Wartezeit vor einem Neustart.
    std::fs::write(dir.join("ende"), "").unwrap();
    until("Absturz bemerkt", || !dir.join("ende").exists());
    e.app.handle("remote.tunnel.stop", Value::Null).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(status(&e)["tunnel"]["phase"], "stopped");
    e.app.handle("remote.tunnel.remove", Value::Null).unwrap();
    assert_eq!(status(&e)["tunnel"]["phase"], "none");
    assert!(status(&e)["publicUrl"].is_null());
}

#[test]
fn direct_mode_speaks_tls_with_the_own_certificate() {
    let e = env(http(true));
    let host = "craft.meinname.net";
    let made = rcgen::generate_simple_self_signed([host.to_string()]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = |n: &str, t: String| {
        let p = dir.path().join(n);
        std::fs::write(&p, t).unwrap();
        p.to_string_lossy().into_owned()
    };
    let port = free_port();
    let base = json!({"enabled": true, "mode": "direct", "port": port, "publicHost": host, "allowedOrigins": [SITE]});
    set(&e, base.clone());
    until("Hinweis auf fehlendes Zertifikat", || {
        status(&e)["lastError"].as_str().is_some_and(|t| t.contains("Zertifikat"))
    });
    set(
        &e,
        json!({"tlsCertPath": file("cert.pem", made.cert.pem()), "tlsKeyPath": file("key.pem", made.signing_key.serialize_pem())}),
    );
    until("API lauscht", || status(&e)["listening"] == true);
    let get = |trust: bool| -> std::io::Result<String> {
        let mut roots = rustls::RootCertStore::empty();
        if trust {
            roots.add(made.cert.der().clone()).unwrap();
        }
        let c = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let conn = rustls::ClientConnection::new(Arc::new(c), host.to_string().try_into().unwrap()).unwrap();
        let mut s = rustls::StreamOwned::new(conn, std::net::TcpStream::connect(("127.0.0.1", port))?);
        write!(
            s,
            "GET /api/v1/info HTTP/1.1\r\nHost: {host}\r\nOrigin: {SITE}\r\nConnection: close\r\n\r\n"
        )?;
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        Ok(out)
    };
    let a = get(true).unwrap();
    assert!(a.starts_with("HTTP/1.1 200"), "{a}");
    let v: Value = serde_json::from_str(a.split_once("\r\n\r\n").unwrap().1).unwrap();
    valid("Info", &v);
    assert_eq!(v["tunnel"], false);
    assert!(get(false).is_err(), "ein fremdes Zertifikat darf nicht angenommen werden");
}

/// `scripts/demo-site.mjs` spielt den ganzen Ablauf einer Webseite mit Node nach, also mit einer anderen Technik als diese Tests.
#[test]
fn demo_site_walks_through_everything() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("node_modules/ws").exists() {
        println!("übersprungen: erst `pnpm install` ausführen");
        return;
    }
    let mut h = http(true);
    fabric(&mut h);
    let e = env(h);
    on(&e, "admin");
    let mut demo = create_input("Demo", Some(free_port()));
    demo["input"]["loader"] = json!("fabric");
    let v = e.app.handle("servers.create", demo).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mod_file = dir.path().join("Demo.jar");
    std::fs::write(&mod_file, zip(&[("fabric.mod.json", "{}")])).unwrap();
    let s = e.app.handle("remote.pairStart", json!({"upload": true})).unwrap();
    let port = status(&e)["port"].to_string();
    let out = std::process::Command::new("node")
        .arg(root.join("scripts/demo-site.mjs"))
        .args(["--api", &format!("http://127.0.0.1:{port}"), "--origin", SITE])
        .args([
            "--code",
            s["pairing"]["code"].as_str().unwrap(),
            "--server",
            v["id"].as_str().unwrap(),
            "--file",
        ])
        .arg(&mod_file)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let r: Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{text}{}", String::from_utf8_lossy(&out.stderr)));
    let s = &r["steps"];
    let num = |v: &Value| v.as_u64().unwrap_or(0);
    assert_eq!(
        [&s["pair"], &s["session"], &s["list"], &s["uploadBegin"], &s["uploadFinish"]].map(|v| num(&v["status"])),
        [200; 5],
        "{r:#}"
    );
    assert_eq!(
        [&s["pairReuse"], &s["evilOrigin"], &s["logout"], &s["afterLogout"]].map(num),
        [401, 403, 200, 401],
        "{r:#}"
    );
    assert_eq!(
        (s["localOnly"]["code"].as_str(), s["unknown"]["code"].as_str()),
        (Some("local_only"), Some("unknown_command"))
    );
    assert_eq!(
        (num(&s["ws"]["hello"]["servers"]), s["ws"]["cmd"]["ok"].clone()),
        (1, json!(true)),
        "{r:#}"
    );
}
