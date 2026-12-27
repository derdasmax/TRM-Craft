//! Server-Lebenslauf mit Attrappen für das Netz und für Java: anlegen, starten, Spieler, stoppen, löschen.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use trm_app::http::testing::MockHttp;
use trm_app::App;

use trm_remote::protocol::ErrorCode;

#[test]
fn full_life_cycle() {
    let e = env(http(true));
    // Versionsliste kommt von Mojang.
    let v = e.app.handle("versions.list", json!("vanilla")).unwrap();
    assert_eq!(v[0]["id"], "1.21.4");

    // Fehlerfälle beim Anlegen.
    let mut no_eula = create_input("A", None);
    no_eula["input"]["acceptEula"] = json!(false);
    assert_eq!(e.app.handle("servers.create", no_eula).unwrap_err().code, ErrorCode::InvalidArgs);
    let mut wrong = create_input("A", None);
    wrong["input"]["loader"] = json!("gibtsnicht");
    assert_eq!(e.app.handle("servers.create", wrong).unwrap_err().code, ErrorCode::InvalidArgs);
    assert_eq!(
        e.app.handle("servers.create", create_input("", None)).unwrap_err().code,
        ErrorCode::InvalidArgs
    );
    assert!(e.app.handle("servers.list", Value::Null).unwrap().as_array().unwrap().is_empty());

    // Anlegen.
    let port = free_port();
    let rec = e.app.handle("servers.create", create_input("Mein Server", Some(port))).unwrap();
    let id = rec["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("mein-server-"), "{id}");
    assert_eq!(rec["port"], port);
    assert_eq!(rec["javaMajor"], 21);
    let dir = e.app.dirs.servers().join(&id);
    assert_eq!(std::fs::read(dir.join("server.jar")).unwrap(), JAR);
    assert!(std::fs::read_to_string(dir.join("eula.txt")).unwrap().contains("eula=true"));
    let props = e.app.handle("servers.properties.get", json!(id)).unwrap();
    assert_eq!(
        (props["server-port"].clone(), props["motd"].clone(), props["max-players"].clone()),
        (json!(port.to_string()), json!("Hallo"), json!("8"))
    );
    assert!(e
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|(n, p)| n == "servers.progress" && p["percent"] == 100.0 && p["token"] == "t1"));
    // servers.json bleibt im Format der Electron-Version lesbar.
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(e.app.dirs.data.join("servers.json")).unwrap()).unwrap();
    assert_eq!(saved["servers"][0]["mcVersion"], "1.21.4");

    // Port-Konflikt beim zweiten Server.
    assert_eq!(
        e.app.handle("servers.create", create_input("Zwei", Some(port))).unwrap_err().code,
        ErrorCode::Conflict
    );

    // Starten, Spieler, Logs.
    e.app.handle("servers.start", json!(id)).unwrap();
    assert!(wait_status(&e, &id, "running"), "wird nie „running“");
    // Doppelklick auf „Start“ ist kein Fehler.
    e.app.handle("servers.start", json!(id)).unwrap();
    e.app.handle("servers.command", json!({"id": id, "command": "join Steve"})).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let l = e.app.handle("servers.list", Value::Null).unwrap();
        if l[0]["players"] == json!(["Steve"]) {
            break;
        }
        assert!(Instant::now() < end, "Spieler wurde nicht erkannt: {l}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let logs = e.app.handle("servers.logs", json!(id)).unwrap();
    assert!(logs.as_array().unwrap().iter().any(|l| l.as_str().unwrap().contains("Done")));
    assert!(e
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|(n, p)| n == "servers.log" && p["id"] == id.as_str()));
    assert!(e
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|(n, p)| n == "servers.status" && p["status"] == "running"));
    assert_eq!(
        e.app
            .handle("servers.command", json!({"id": id, "command": "say a\nop x"}))
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgs
    );

    // Stoppen kehrt erst zurück, wenn der Server wirklich aus ist (auch wenn das Speichern dauert); Neustart klappt deshalb.
    e.app
        .handle("servers.command", json!({"id": id, "command": "slowstop 800"}))
        .unwrap();
    e.app.handle("servers.stop", json!(id)).unwrap();
    assert_eq!(view(&e, &id)["status"], "stopped");
    assert_eq!(
        e.app
            .handle("servers.command", json!({"id": id, "command": "list"}))
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    e.app.handle("servers.start", json!(id)).unwrap();
    assert!(wait_status(&e, &id, "running"));
    e.app
        .handle("servers.command", json!({"id": id, "command": "slowstop 800"}))
        .unwrap();
    e.app.handle("servers.restart", json!(id)).unwrap();
    assert!(wait_status(&e, &id, "running"));

    // Einstellungen ändern.
    let up = |p: Value| e.app.handle("servers.update", json!({"id": id, "patch": p}));
    let u = up(json!({"name": " Neu ", "ramMb": 2048, "limits": {"cores": 2}})).unwrap();
    assert_eq!((u["name"].clone(), u["ramMb"].clone()), (json!("Neu"), json!(2048)));
    assert_eq!(u["limits"], json!({"cores": 2, "priority": "normal"}));
    // Ein Limit lässt sich wieder aufheben.
    assert_eq!(
        up(json!({"limits": {"priority": "low"}})).unwrap()["limits"],
        json!({"priority": "low"})
    );
    for p in [
        json!({"loader": "fabric"}),
        json!({"ramMb": 5}),
        json!({"jvmPreset": "x"}),
        json!({"limits": {"cores": 0}}),
        json!({"limits": {"priority": "ultra"}}),
        json!({"smartStart": {"enabled": true, "idleMinutes": 1}}),
        json!({"backup": {"keep": 0}}),
        json!({"notify": {"desktop": "ja"}}),
    ] {
        assert_eq!(up(p.clone()).unwrap_err().code, ErrorCode::InvalidArgs, "{p}");
    }

    // server.properties: Das RCON-Passwort steht in der Datei, ist über die Befehle aber weder les- noch änderbar.
    let set = |v: Value| e.app.handle("servers.properties.set", json!({"id": id, "values": v}));
    set(json!({"motd": "Neu", "rcon.password": "x", "enable-rcon": "false"})).unwrap();
    let raw = std::fs::read_to_string(dir.join("server.properties")).unwrap();
    assert!(raw.contains("enable-rcon=true") && raw.contains("motd=Neu") && !raw.contains("rcon.password=x\n"));
    let g = e.app.handle("servers.properties.get", json!(id)).unwrap();
    assert!(g.as_object().unwrap().keys().all(|k| !k.contains("rcon")), "{g}");
    assert_eq!(set(json!({"motd": "a\nop=1"})).unwrap_err().code, ErrorCode::InvalidArgs);
    assert_eq!(
        set(json!({"server-port": "80", "motd": "Halb"})).unwrap_err().code,
        ErrorCode::InvalidArgs
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("server.properties")).unwrap(),
        raw,
        "ungültige Änderung wurde halb geschrieben"
    );

    // Löschen: nur gestoppt; der Ordner landet samt Datensatz im Papierkorb.
    assert_eq!(e.app.handle("servers.delete", json!(id)).unwrap_err().code, ErrorCode::Conflict);
    assert!(dir.exists());
    e.app.handle("servers.stop", json!(id)).unwrap();
    e.app.handle("servers.delete", json!(id)).unwrap();
    assert!(e.app.handle("servers.list", Value::Null).unwrap().as_array().unwrap().is_empty());
    assert!(!dir.exists());
    let m: Value = serde_json::from_str(&std::fs::read_to_string(e.app.dirs.trash().join("manifest.json")).unwrap()).unwrap();
    let t = &m["entries"][0];
    assert!(std::path::Path::new(t["stored"].as_str().unwrap()).join("server.jar").is_file());
    assert_eq!((t["server"]["id"].clone(), t["original"].clone()), (json!(id), json!(dir)));
    assert!(e
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|(n, p)| n == "servers.removed" && p == id.as_str()));
    assert_eq!(e.app.handle("servers.start", json!(id)).unwrap_err().code, ErrorCode::NotFound);
}

fn view(e: &Env, id: &str) -> Value {
    let l = e.app.handle("servers.list", Value::Null).unwrap();
    l.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap().clone()
}

fn new_running(e: &Env, name: &str) -> String {
    let rec = e.app.handle("servers.create", create_input(name, Some(free_port()))).unwrap();
    let id = rec["id"].as_str().unwrap().to_string();
    e.app.handle("servers.start", json!(id)).unwrap();
    assert!(wait_status(e, &id, "running"));
    id
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < end, "Zeit abgelaufen: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn crash_is_explained_and_restarted_but_not_when_pointless_or_stopped() {
    let e = env(http(true));
    let id = new_running(&e, "Absturz");
    let cmd = |c: &str| e.app.handle("servers.command", json!({"id": id, "command": c})).unwrap();
    cmd("raw java.lang.OutOfMemoryError: Java heap space");
    cmd("crash 1");
    wait("Absturz gemeldet", || {
        e.events
            .lock()
            .unwrap()
            .iter()
            .any(|(n, p)| n == "servers.status" && p["lastCrash"]["kind"] == "out-of-memory" && p["restarts"] == 1)
    });
    assert!(wait_status(&e, &id, "running"), "kein automatischer Neustart");

    // Ein belegter Port löst sich durch Neustarten nicht.
    cmd("raw **** FAILED TO BIND TO PORT!");
    cmd("crash 1");
    assert!(wait_status(&e, &id, "crashed"));
    std::thread::sleep(Duration::from_millis(900));
    let v = view(&e, &id);
    assert_eq!(
        (v["status"].clone(), v["lastCrash"]["kind"].clone()),
        (json!("crashed"), json!("port-in-use"))
    );
}

#[test]
fn players_are_reconciled_over_rcon() {
    let e = env(http(true));
    let id = new_running(&e, "Spieler");
    e.app.handle("servers.command", json!({"id": id, "command": "ghost Alex"})).unwrap();
    wait("Abgleich über RCON", || {
        e.rt.block_on(e.app.servers.reconcile());
        view(&e, &id)["players"] == json!(["Alex"])
    });
}

#[test]
fn servers_started_together_get_different_rcon_ports() {
    let e = env(http(true));
    let ids: Vec<String> = (0..3)
        .map(|i| {
            let r = e
                .app
                .handle("servers.create", create_input(&format!("P{i}"), Some(free_port())))
                .unwrap();
            r["id"].as_str().unwrap().to_string()
        })
        .collect();
    std::thread::scope(|s| {
        for id in &ids {
            let app = &e.app;
            s.spawn(move || app.handle("servers.start", json!(id)).unwrap());
        }
    });
    let mut ports: Vec<String> = Vec::new();
    for id in &ids {
        assert!(wait_status(&e, id, "running"));
        let t = std::fs::read_to_string(e.app.dirs.servers().join(id).join("server.properties")).unwrap();
        ports.push(t.lines().find(|l| l.starts_with("rcon.port=")).unwrap().to_string());
    }
    ports.sort();
    ports.dedup();
    assert_eq!(ports.len(), 3);
    e.app.shutdown(false);
}

#[test]
fn shutdown_stops_everything_and_resume_brings_it_back() {
    let e = env(http(true));
    let id = new_running(&e, "Weiter");
    e.app
        .handle("servers.command", json!({"id": id, "command": "slowstop 500"}))
        .unwrap();
    // Zweites Fenster auf demselben Datenordner: Die Sperrdatei gehört einem anderen, laufenden Prozess.
    let lock = e.app.dirs.data.join("trm-craft.lock");
    assert!(lock.is_file());
    e.app.shutdown(true);
    assert_eq!(view(&e, &id)["status"], "stopped");
    assert_eq!(e.app.servers.active_count(), 0);
    assert!(!lock.exists());

    let again = App::new(
        e.app.dirs.clone(),
        "2.0.0-dev",
        false,
        options(&e.events, &e.rt, http(true)),
        services(&e.host),
    )
    .unwrap();
    again.servers.resume().unwrap();
    wait("Fortsetzung nach Neustart der App", || {
        again.handle("servers.list", Value::Null).unwrap()[0]["status"] == "running"
    });
    again.shutdown(false);
}

#[test]
fn one_broken_record_does_not_hide_the_others() {
    let e = env(http(true));
    e.app.handle("servers.create", create_input("Gut", Some(free_port()))).unwrap();
    e.app.shutdown(false);
    let f = e.app.dirs.data.join("servers.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    v["servers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "kaputt", "name": "X", "loader": "gibtsnicht"}));
    std::fs::write(&f, v.to_string()).unwrap();
    let again = App::new(
        e.app.dirs.clone(),
        "2.0.0-dev",
        false,
        options(&e.events, &e.rt, http(true)),
        services(&e.host),
    )
    .unwrap();
    assert_eq!(again.handle("servers.list", Value::Null).unwrap().as_array().unwrap().len(), 1);
    again.handle("servers.create", create_input("Neu", Some(free_port()))).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    assert_eq!(
        (v["servers"].as_array().unwrap().len(), v["unreadable"][0]["id"].clone()),
        (2, json!("kaputt"))
    );
}

#[test]
fn wrong_checksum_creates_nothing() {
    let e = env(http(false));
    let err = e.app.handle("servers.create", create_input("Bad", None)).unwrap_err();
    assert_eq!(err.code, ErrorCode::ChecksumMismatch, "{}", err.error);
    assert!(e.app.handle("servers.list", Value::Null).unwrap().as_array().unwrap().is_empty());
    let d = e.app.dirs.servers();
    assert!(!d.exists() || std::fs::read_dir(d).unwrap().next().is_none(), "Ordner blieb liegen");
}

#[test]
fn unknown_version_and_offline_are_clear_errors() {
    let e = env(MockHttp::default());
    let err = e.app.handle("servers.create", create_input("X", None)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Network);
    assert!(e.app.handle("servers.list", Value::Null).unwrap().as_array().unwrap().is_empty());
    let mut bad = create_input("X", None);
    bad["input"]["mcVersion"] = json!("../../etc");
    assert_eq!(e.app.handle("servers.create", bad).unwrap_err().code, ErrorCode::InvalidArgs);
}
