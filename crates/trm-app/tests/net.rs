//! Netzwerk: Router, Firewall, Domain, playit. Netz und System sind Attrappen, der Agent ist ein echter Prozess.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use trm_app::sys::testing::MockSys;
use trm_platform::firewall::Firewall;

const IP: &str = "https://api.ipify.org?format=json";

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "nicht eingetreten: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn server(e: &Env) -> (String, u16) {
    let p = free_port();
    let v = e.app.handle("servers.create", create_input("Mein Server ä", Some(p))).unwrap();
    (v["id"].as_str().unwrap().into(), p)
}

#[test]
fn router_opens_and_closes_only_our_ports() {
    let mut h = http(true);
    h.texts.insert(
        "GET http://192.168.1.1:49000/d.xml".into(),
        "<serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl</controlURL>".into(),
    );
    h.texts.insert(
        "POST http://192.168.1.1:49000/ctl".into(),
        "<NewExternalIPAddress>5.6.7.8</NewExternalIPAddress>".into(),
    );
    let log = h.log.clone();
    let sys = MockSys {
        gateway: Some("http://192.168.1.1:49000/d.xml".into()),
        ..MockSys::default()
    };
    let e = env_with(h, Arc::new(sys));
    let (id, port) = server(&e);
    let run = |c: &str| e.app.handle(c, json!(id)).unwrap();
    run("net.upnp.open");
    let s = e.app.handle("net.upnp.status", Value::Null).unwrap();
    assert_eq!(
        s,
        json!({"available": true, "externalIp": "5.6.7.8", "mapped": [{"port": port, "protocol": "TCP"}]})
    );
    let sent = |w: &str| log.lock().unwrap().iter().filter(|l| l.contains(w)).count();
    assert_eq!(sent("<u:AddPortMapping"), 1);
    assert!(sent("<NewInternalClient>192.168.1.20<") == 1);
    // Beim Beenden schließt die App ihre Weiterleitungen wieder.
    e.app.shutdown(false);
    assert_eq!(sent("<u:DeletePortMapping"), 1);
}

#[test]
fn no_router_is_a_clear_answer() {
    let e = env(http(true));
    let (id, _) = server(&e);
    assert_eq!(e.app.handle("net.upnp.status", Value::Null).unwrap()["available"], false);
    let m = e.app.handle("net.upnp.open", json!(id)).unwrap_err().error;
    assert!(m.contains("Kein UPnP-Router"), "{m}");
}

#[test]
fn ufw_asks_once_and_remembers() {
    let sys = Arc::new(MockSys {
        firewall: Firewall::Ufw,
        ..MockSys::default()
    });
    let e = env_with(http(true), sys.clone());
    let (id, port) = server(&e);
    let present = || e.app.handle("net.firewall.status", json!(id)).unwrap()["rules"][0]["present"] == true;
    // Ohne pkexec gibt es einen Hinweis, keine falsche Erfolgsmeldung.
    let m = e.app.handle("net.firewall.add", json!(id)).unwrap_err().error;
    assert!(m.contains("pkexec"), "{m}");
    sys.answer("pkexec", 126, "");
    let m = e.app.handle("net.firewall.add", json!(id)).unwrap_err().error;
    assert!(m.contains("abgebrochen") || trm_platform::WINDOWS, "{m}");
    assert!(!present());
    sys.answer("pkexec", 0, "");
    e.app.handle("net.firewall.add", json!(id)).unwrap();
    assert!(present());
    let last = sys.log.lock().unwrap().last().cloned().unwrap();
    assert!(last.ends_with(&format!("trm-craft {port}/tcp")), "{last}");
    e.app.handle("net.firewall.remove", json!(id)).unwrap();
    assert!(!present());
}

#[test]
fn without_a_firewall_nothing_is_blocked() {
    let e = env(http(true));
    let (id, _) = server(&e);
    let v = e.app.handle("net.firewall.status", json!(id)).unwrap();
    assert_eq!(
        (v["supported"].clone(), v["rules"][0]["present"].clone()),
        (json!(false), json!(true))
    );
    assert!(v["note"].as_str().unwrap().contains("keine Firewall aktiv"));
}

fn cf(v: Value) -> String {
    json!({ "success": true, "errors": [], "result": v }).to_string()
}

#[test]
fn domain_is_created_updated_and_removed() {
    let mut h = http(true);
    let api = "https://api.cloudflare.com/client/v4";
    let rec = format!("{api}/zones/z1/dns_records");
    h.texts.insert(
        format!("GET {api}/zones?name=meinname.net"),
        cf(json!([{"id": "z1", "name": "meinname.net", "account": {"id": "acc"}}])),
    );
    {
        let mut q = h.queue.lock().unwrap();
        let ip = |i: &str| (200, json!({ "ip": i }).to_string());
        q.insert(format!("GET {IP}"), vec![ip("1.1.1.1"), ip("1.1.1.1"), ip("2.2.2.2")]);
        let a = format!("GET {rec}?type=A&name=play.meinname.net");
        q.insert(a, vec![(200, cf(json!([]))), (200, cf(json!([{"id": "r1"}])))]);
        let srv = format!("GET {rec}?type=SRV&name=_minecraft._tcp.play.meinname.net");
        q.insert(srv, vec![(200, cf(json!([])))]);
    }
    for k in [format!("POST {rec}"), format!("PUT {rec}/r1"), format!("DELETE {rec}/r1")] {
        h.texts.insert(k, cf(json!({"id": "r1"})));
    }
    let log = h.log.clone();
    let e = env(h);
    let (id, port) = server(&e);
    let set = || {
        e.app.handle(
            "net.domain.set",
            json!({"id": id, "domain": "meinname.net", "sub": "Play", "srv": true}),
        )
    };
    assert!(set().unwrap_err().error.contains("kein Cloudflare-Token"));
    e.app
        .handle("secrets.set", json!({"name": "cloudflare", "value": "geheim"}))
        .unwrap();
    let d = set().unwrap();
    assert_eq!(
        (d["host"].clone(), d["lastIp"].clone()),
        (json!("play.meinname.net"), json!("1.1.1.1"))
    );
    let j = e.app.handle("net.join", json!(id)).unwrap();
    assert_eq!(j["java"]["address"], "play.meinname.net");
    // Gleiche IP: nichts zu tun. Neue IP: Eintrag wird geändert.
    let puts = || {
        log.lock()
            .unwrap()
            .iter()
            .filter(|l| l.starts_with("PUT ") && l.contains("2.2.2.2"))
            .count()
    };
    e.app.handle("net.ddns.run", Value::Null).unwrap();
    assert_eq!(puts(), 0);
    e.app.handle("net.ddns.run", Value::Null).unwrap();
    assert_eq!(puts(), 1);
    assert!(log
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("SRV") && l.contains(&format!("\"port\":{port}"))));
    // Neuer Port: Der SRV-Eintrag folgt.
    let port = free_port();
    e.app.handle("servers.update", json!({"id": id, "patch": {"port": port}})).unwrap();
    until("SRV zeigt auf den neuen Port", || {
        let to = format!("\"port\":{port}");
        log.lock().unwrap().iter().any(|l| l.contains("SRV") && l.contains(&to))
    });
    // Mit dem Server verschwindet auch seine Adresse.
    e.app.handle("servers.delete", json!(id)).unwrap();
    until("DNS-Eintrag gelöscht", || {
        log.lock().unwrap().iter().any(|l| l.starts_with("DELETE "))
    });
    until("Domain vergessen", || {
        let t = std::fs::read_to_string(e.app.dirs.data.join("domains.json")).unwrap();
        !t.contains("play.meinname.net")
    });
}

#[test]
fn playit_connects_creates_tunnels_and_restarts() {
    let mut h = http(true);
    h.texts.insert(IP.into(), json!({ "ip": "9.9.9.9" }).to_string());
    let run = |t: Value| {
        (
            200,
            json!({"status": "success", "data": {"agent_id": "ag1", "tunnels": t}}).to_string(),
        )
    };
    h.queue.lock().unwrap().insert(
        "POST https://api.playit.gg/v1/agents/rundata".into(),
        vec![
            run(json!([])),
            run(json!([{"name": "TRM-Craft Java Mein Server", "display_address": "x.joinmc.link", "port_type": "tcp"}])),
        ],
    );
    h.texts.insert(
        "POST https://api.playit.gg/tunnels/create".into(),
        json!({"status": "success", "data": {"id": "t1"}}).to_string(),
    );
    let log = h.log.clone();
    let sys = MockSys::default();
    sys.stand_ins
        .lock()
        .unwrap()
        .push(("playit".into(), env!("CARGO_BIN_EXE_fake-java").into(), vec!["--agent".into()]));
    let e = env_with(h, Arc::new(sys));
    let dir = e.app.dirs.tools.join("playit");
    let state = || e.app.handle("net.tunnel.state", Value::Null).unwrap();
    let (id, port) = server(&e);
    assert_eq!(state()["status"], "stopped");
    e.app
        .handle("net.tunnel.server", json!({"id": id, "java": true, "bedrock": false}))
        .unwrap();
    // Der Verbindungslink öffnet sich genau einmal im Browser.
    until("Link", || state()["claimUrl"] == "https://playit.gg/claim/abc123");
    let opened = || e.host.0.lock().unwrap().iter().filter(|l| l.contains("playit.gg/claim")).count();
    until("Browser", || opened() == 1);
    // Ohne Schlüssel wird nichts angelegt.
    assert!(!log.lock().unwrap().iter().any(|l| l.contains("tunnels/create")));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("playit.toml"), "secret_key = \"k1\"\n").unwrap();
    std::fs::write(dir.join("weiter"), "").unwrap();
    until("Tunnel", || state()["tunnels"][0]["status"] == "ok");
    let made: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains("tunnels/create"))
        .cloned()
        .collect();
    assert_eq!(made.len(), 1);
    assert!(made[0].contains(&format!("\"local_port\":{port}")) && made[0].contains("minecraft-java"));
    let j = e.app.handle("net.join", json!(id)).unwrap();
    assert_eq!(j["java"]["address"], "x.joinmc.link");
    // Absturz: Der Agent startet von selbst wieder.
    std::fs::write(dir.join("ende"), "").unwrap();
    until("Neustart gezählt", || state()["restarts"] == 1);
    until("läuft wieder", || state()["status"] == "running" && !dir.join("ende").exists());
    assert_eq!(opened(), 1);
    // Gestoppt bleibt gestoppt, auch wenn sich danach Einstellungen ändern.
    e.app.handle("net.tunnel.stop", Value::Null).unwrap();
    e.app.handle("settings.update", json!({"ui": {"compact": true}})).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(state()["status"], "stopped");
}

#[test]
fn playit_creates_each_tunnel_once_and_follows_the_port() {
    let mut h = http(true);
    let name = "TRM-Craft Java Mein Server";
    let run = |tunnels: Value, pending: Value| {
        let d = json!({"agent_id": "ag1", "tunnels": tunnels, "pending": pending});
        (200, json!({"status": "success", "data": d}).to_string())
    };
    let ready = |port: u16| {
        let conf = json!({"fields": [{"name": "local_ip", "value": "127.0.0.1"}, {"name": "local_port", "value": port.to_string()}]});
        json!([{"id": "t1", "name": name, "display_address": "x.joinmc.link", "port_type": "tcp", "agent_config": conf, "disabled_reason": null}])
    };
    let data = "POST https://api.playit.gg/v1/agents/rundata";
    // Erst nichts, dann noch ohne Adresse, dann wartend: Der Tunnel entsteht bei playit in Schritten.
    let steps = vec![
        run(json!([]), json!([])),
        run(json!([]), json!([])),
        run(json!([{"id": "t1", "name": name, "display_address": ""}]), json!([])),
        run(json!([]), json!([{"id": "t1", "name": name, "status_msg": "wartet"}])),
        run(ready(1), json!([])),
    ];
    h.queue.lock().unwrap().insert(data.into(), steps);
    let fine = json!({"status": "success", "data": {"id": "t1"}}).to_string();
    for p in ["create", "update"] {
        h.texts.insert(format!("POST https://api.playit.gg/tunnels/{p}"), fine.clone());
    }
    let log = h.log.clone();
    let sys = MockSys::default();
    let agent = ("playit".into(), env!("CARGO_BIN_EXE_fake-java").into(), vec!["--agent".into()]);
    sys.stand_ins.lock().unwrap().push(agent);
    let e = env_with(h, Arc::new(sys));
    let dir = e.app.dirs.tools.join("playit");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("playit.toml"), "secret_key = \"k1\"\n").unwrap();
    std::fs::write(dir.join("weiter"), "").unwrap();
    let (id, port) = server(&e);
    let sent = |what: &str, port: u16| {
        let to = format!("\"local_port\":{port}");
        log.lock().unwrap().iter().filter(|l| l.contains(what) && l.contains(&to)).count()
    };
    e.app
        .handle("net.tunnel.server", json!({"id": id, "java": true, "bedrock": false}))
        .unwrap();
    let state = || e.app.handle("net.tunnel.state", Value::Null).unwrap();
    until("Tunnel", || state()["tunnels"][0]["address"] == "x.joinmc.link");
    assert_eq!(sent("tunnels/create", port), 1);
    // playit nennt einen anderen Port als den des Servers: anpassen.
    until("Port angepasst", || sent("tunnels/update", port) > 0);
    // Neuer Port am Server: Der Tunnel folgt, ohne dass ein zweiter entsteht.
    let new = free_port();
    e.app.handle("servers.update", json!({"id": id, "patch": {"port": new}})).unwrap();
    until("Tunnel folgt", || sent("tunnels/update", new) > 0);
    let creates = log.lock().unwrap().iter().filter(|l| l.contains("tunnels/create")).count();
    assert_eq!(creates, 1);
}
