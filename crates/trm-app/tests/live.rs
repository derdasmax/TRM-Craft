//! Echter Test mit dem Internet (Mojang, PaperMC, Adoptium): lädt Java und einen Server, startet ihn und stoppt ihn.
//! Läuft nur mit `cargo test -p trm-app --test live -- --ignored --nocapture` (lädt rund 100 MB).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use trm_app::host::QuietHost;
use trm_app::http::UreqHttp;
use trm_app::servers::Options;
use trm_app::vault::MemVault;
use trm_app::{App, Services};
use trm_platform::{AppDirs, DirsInput, Os};

struct Live {
    app: Arc<App>,
    rt: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
}

fn app() -> Live {
    let dir = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let i = DirsInput {
        home: Some(dir.path().join("home")),
        shared_data_dir: None,
        ..DirsInput::default()
    };
    let o = Options {
        emit: Arc::new(|n, p| {
            if n == "servers.progress" {
                println!("  {} {:?}", p["label"], p["percent"]);
            }
        }),
        rt: rt.handle().clone(),
        http: Arc::new(UreqHttp),
        java_override: None,
        restart_delay: None,
        idle_override: None,
        second: Duration::from_secs(1),
    };
    let with = Services {
        host: Arc::new(QuietHost::default()),
        vault: Arc::new(MemVault::default()),
        sys: Arc::new(trm_app::sys::RealSys),
        updates: Arc::new(trm_app::updater::testing::MockUpdates::default()),
    };
    let app = App::new(AppDirs::compute(Os::current(), &i).unwrap(), "2.0.0-dev", false, o, with).unwrap();
    Live { app, rt, _dir: dir }
}

fn free_port() -> u16 {
    // Unterhalb der Ports, die das System für eigene Verbindungen vergibt, und für TCP und UDP frei.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(27100);
    loop {
        let p = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let any = ("0.0.0.0", p);
        if std::net::TcpListener::bind(any).is_ok() && std::net::UdpSocket::bind(any).is_ok() {
            return p;
        }
    }
}

fn live(loader: &str, version: &str) {
    let Live { app, rt, _dir } = app();
    let port = free_port();
    let rec = app
        .handle(
            "servers.create",
            json!({"token":"live","input":{"name":"Live","loader":loader,"mcVersion":version,"ramMb":1536,"port":port,"acceptEula":true}}),
        )
        .unwrap();
    let id = rec["id"].as_str().unwrap().to_string();
    println!("angelegt: {id} Java {}", rec["javaMajor"]);
    app.handle("servers.start", json!(id)).unwrap();
    let end = Instant::now() + Duration::from_secs(240);
    loop {
        let l = app.handle("servers.list", Value::Null).unwrap();
        match l[0]["status"].as_str().unwrap() {
            "running" => break,
            "crashed" | "stopped" => panic!("Server beendet sich: {:?}", app.handle("servers.logs", json!(id)).unwrap()),
            _ => {}
        }
        assert!(Instant::now() < end, "Start dauert zu lange");
        std::thread::sleep(Duration::from_millis(500));
    }
    println!("läuft");
    app.handle("servers.stop", json!(id)).unwrap();
    let l = app.handle("servers.list", Value::Null).unwrap();
    assert_eq!(l[0]["status"], "stopped");
    println!("gestoppt");
    // Neu starten eines echten Servers samt Abfrage über seinen echten RCON-Zugang.
    app.handle("servers.start", json!(id)).unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    while app.handle("servers.list", Value::Null).unwrap()[0]["status"] != "running" {
        assert!(Instant::now() < end, "zweiter Start dauert zu lange");
        std::thread::sleep(Duration::from_millis(250));
    }
    let props = std::fs::read_to_string(app.dirs.servers().join(&id).join("server.properties")).unwrap();
    let get = |k: &str| {
        props
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .unwrap()
            .to_string()
    };
    let answer = rt
        .block_on(trm_core::rcon::command(
            get("rcon.port").parse().unwrap(),
            &get("rcon.password"),
            "list",
            Duration::from_secs(5),
        ))
        .unwrap();
    println!("RCON: {answer}");
    assert!(trm_core::logparse::parse_list_output(&answer).is_some());
    app.handle("servers.restart", json!(id)).unwrap();
    app.shutdown(false);
    assert_eq!(app.handle("servers.list", Value::Null).unwrap()[0]["status"], "stopped");
    println!("neu gestartet und beim App-Ende gestoppt");
}

#[test]
#[ignore = "braucht Internet und lädt rund 100 MB"]
fn real_vanilla_server_starts_and_stops() {
    live("vanilla", "1.21.4");
}

#[test]
#[ignore = "braucht Internet und lädt rund 100 MB"]
fn real_paper_server_starts_and_stops() {
    live("paper", "1.21.4");
}

/// Legt einen Server dieser Art mit echten Downloads an, startet und stoppt ihn. Gibt die benutzte Version zurück.
fn install_and_run(l: &Live, loader: &str) -> Result<String, String> {
    let call = |c: &str, a: Value| l.app.handle(c, a).map_err(|e| format!("{c}: {}", e.error));
    let list = call("versions.list", json!(loader))?;
    let ids: Vec<&str> = list
        .as_array()
        .ok_or("keine Liste")?
        .iter()
        .filter_map(|v| v["id"].as_str())
        .collect();
    let version = *ids.iter().find(|v| **v == "1.21.4").or(ids.first()).ok_or("keine Version")?;
    println!("== {loader} {version} ({} Versionen)", ids.len());
    let input = json!({"name": format!("Live {loader}"), "loader": loader, "mcVersion": version, "ramMb": 1536, "port": free_port(), "acceptEula": true, "crossplay": loader == "paper" && std::env::var_os("TRM_LIVE_NO_GEYSER").is_none()});
    let rec = call("servers.create", json!({"token": "live", "input": input}))?;
    let id = rec["id"].as_str().ok_or("keine Kennung")?.to_string();
    if loader == "fabric" {
        // Eine echte Mod von Modrinth samt Abhängigkeiten.
        let r = call("mods.install", json!({"id": id, "source": "modrinth", "projectId": "lithium"}))?;
        println!("  Mod: {r}");
        let have = call("mods.installed", json!(id))?;
        if have.as_array().is_none_or(Vec::is_empty) {
            return Err("Die Mod wurde nicht installiert.".into());
        }
    }
    call("servers.start", json!(id))?;
    let status = || -> Result<String, String> {
        let l = call("servers.list", Value::Null)?;
        let s = l
            .as_array()
            .and_then(|l| l.iter().find(|s| s["id"] == json!(id)))
            .ok_or("weg")?
            .clone();
        Ok(s["status"].as_str().unwrap_or("").to_string())
    };
    let tail = || -> Result<Value, String> {
        let logs = call("servers.logs", json!(id))?;
        let l = logs.as_array().ok_or("keine Ausgabe")?;
        Ok(json!(l[l.len().saturating_sub(25)..]))
    };
    let end = Instant::now()
        + Duration::from_secs(if trm_loaders::info::get(loader).is_some_and(|i| i.proxy) {
            90
        } else {
            300
        });
    loop {
        match status()?.as_str() {
            "running" => break,
            s @ ("crashed" | "stopped") => {
                return Err(format!("beendet sich ({s}): {}", tail()?));
            }
            _ if Instant::now() > end => return Err(format!("Start dauert zu lange: {}", tail()?)),
            _ => std::thread::sleep(Duration::from_millis(300)),
        }
    }
    if trm_loaders::info::get(loader).is_some_and(|i| i.proxy) {
        let port = rec["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("Port {port} ist nicht offen: {e}"))?;
    }
    call("servers.stop", json!(id))?;
    let s = status()?;
    if s != "stopped" {
        return Err(format!("nach dem Stoppen: {s}"));
    }
    call("servers.delete", json!(id))?;
    Ok(version.to_string())
}

/// Alle Server-Arten mit echten Downloads. `TRM_LIVE=fabric,quilt` wählt einzelne aus.
#[test]
#[ignore = "braucht Internet und lädt über 1 GB"]
fn every_loader_with_real_downloads() {
    let l = app();
    let pick = std::env::var("TRM_LIVE").unwrap_or_default();
    let mut bad = vec![];
    for i in trm_loaders::info::ALL.iter() {
        if !pick.is_empty() && !pick.split(',').any(|p| p == i.id) {
            continue;
        }
        let start = Instant::now();
        match install_and_run(&l, i.id) {
            Ok(v) => println!("OK     {} {v} ({} s)", i.id, start.elapsed().as_secs()),
            Err(e) => {
                println!("FEHLER {}: {e}", i.id);
                bad.push(i.id);
            }
        }
    }
    l.app.shutdown(false);
    assert!(bad.is_empty(), "nicht gelaufen: {}", bad.join(", "));
}

/// Wartet, bis `ok` etwas liefert.
fn until<T>(what: &str, secs: u64, mut ok: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = ok() {
            return v;
        }
        assert!(Instant::now() < end, "dauert zu lange: {what}");
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Vorgenerieren mit dem echten Chunky: erst sofort, dann mit Anhalten und Weitermachen. Dazu ein Test-Server und das Modpack.
fn new_features(loader: &str) {
    let l = app();
    // Vorgenerieren und Statistik hängen am Takt der App.
    l.app.start_background(l.rt.handle()).unwrap();
    let call = |c: &str, a: Value| l.app.handle(c, a).map_err(|e| format!("{c}: {}", e.error)).unwrap();
    let input = json!({"name": "Neu", "loader": loader, "mcVersion": "1.21.4", "ramMb": 2048, "port": free_port(), "acceptEula": true});
    let id = call("servers.create", json!({"token": "live", "input": input}))["id"]
        .as_str()
        .unwrap()
        .to_string();
    call("servers.start", json!(id));
    let status = |id: &str| {
        let list = call("servers.list", Value::Null);
        let s = list
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == json!(id))
            .map(|s| s["status"].clone());
        s.and_then(|s| s.as_str().map(str::to_string)).unwrap_or_default()
    };
    until("Start", 240, || (status(&id) == "running").then_some(()));

    // Der Server läuft, Chunky fehlt noch: Ein Klick muss trotzdem reichen.
    let p = call(
        "pregen.start",
        json!({"id": id, "dimension": "overworld", "radius": 320, "mode": "now", "wake": true}),
    );
    println!("  geplant: {}", p["plan"]);
    let get = || call("pregen.get", json!(id));
    until("Chunky meldet Fortschritt", 240, || {
        let p = get();
        println!("  {} {}% {}", p["plan"]["state"], p["plan"]["percent"], p["plan"]["note"]);
        std::thread::sleep(Duration::from_secs(2));
        (p["plan"]["state"] == "running" && p["plan"]["percent"].as_f64()? > 2.0).then_some(())
    });
    call("pregen.pause", json!(id));
    std::thread::sleep(Duration::from_secs(3));
    let at = get()["plan"]["percent"].as_f64().unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let p = get();
    assert_eq!(p["plan"]["state"], "paused");
    assert!(
        (p["plan"]["percent"].as_f64().unwrap() - at).abs() < 0.01,
        "angehalten heißt angehalten"
    );
    call("pregen.resume", json!(id));
    let p = until("fertig", 300, || Some(get()).filter(|p| p["plan"]["state"] == "done"));
    println!("  fertig: {}", p["plan"]);
    assert_eq!(p["plan"]["percent"], 100.0);

    // Test-Server aus dem laufenden Server.
    let t = call("test.create", json!({"id": id}));
    let test = t["id"].as_str().unwrap().to_string();
    assert_ne!(t["port"], json!(27100));
    call("servers.start", json!(test));
    until("Test-Server startet", 240, || (status(&test) == "running").then_some(()));
    assert_eq!(status(&id), "running", "beide laufen nebeneinander");
    let c = call("test.changes", json!(test));
    println!("  Unterschiede nach dem Start: {}", c["changes"]);
    assert!(
        c["changes"].as_array().unwrap().iter().all(|c| c["chosen"] != true),
        "ohne Änderung ist nichts vorgeschlagen"
    );
    call("servers.stop", json!(test));
    call("test.delete", json!(test));

    // Einstellungen als Formular an echten Dateien.
    let files = call("configs.list", json!(id));
    let files = files["files"].as_array().unwrap();
    println!("  {} Einstellungsdateien", files.len());
    for f in files {
        let c = call("configs.read", json!({"id": id, "path": f["path"]}));
        println!("    {} {} Werte", f["path"], c["entries"].as_array().map_or(0, Vec::len));
    }
    assert!(files.len() > 1);

    if loader == "fabric" {
        for m in ["lithium", "modmenu"] {
            call("mods.install", json!({"id": id, "source": "modrinth", "projectId": m}));
        }
        let p = call("friends.build", json!(id));
        println!("  Modpack: {}", p["pack"]);
        let out = std::path::PathBuf::from(std::env::var("TRM_LIVE_OUT").unwrap_or_else(|_| std::env::temp_dir().display().to_string()));
        call("friends.export", json!({"id": id, "dest": out.join("freunde.mrpack")}));
    }
    let s = call("statistics.get", json!({"serverId": id, "days": 7}));
    println!("  Statistik: {}", s["totals"]);
    assert!(s["totals"]["runMs"].as_f64().unwrap() > 0.0);
    call("servers.stop", json!(id));
    l.app.shutdown(false);
}

#[test]
#[ignore = "braucht Internet und lädt rund 150 MB"]
fn new_features_with_real_paper() {
    new_features("paper");
}

#[test]
#[ignore = "braucht Internet und lädt rund 150 MB"]
fn new_features_with_real_fabric() {
    new_features("fabric");
}
