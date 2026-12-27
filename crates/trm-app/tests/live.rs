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
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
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
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        match status()?.as_str() {
            "running" => break,
            s @ ("crashed" | "stopped") => {
                let logs = call("servers.logs", json!(id))?;
                let tail: Vec<Value> = logs
                    .as_array()
                    .map(|l| l.iter().rev().take(25).rev().cloned().collect())
                    .unwrap_or_default();
                return Err(format!("beendet sich ({s}): {}", json!(tail)));
            }
            _ if Instant::now() > end => return Err("Start dauert zu lange".into()),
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
                if i.id == "pocketmine" {
                    use trm_loaders::pocketmine::{php_tag, resolve, INFO_URL, PHP_REPO, REPO, UPDATE_URL};
                    let api = |r: &str, t: &str| format!("https://api.github.com/repos/{r}/releases/{t}");
                    let tag = resolve(&trm_app::http::HttpFetch(&UreqHttp))
                        .map(|r| php_tag(&r))
                        .unwrap_or_default();
                    for u in [
                        INFO_URL.to_string(),
                        UPDATE_URL.to_string(),
                        api(REPO, "latest"),
                        api(PHP_REPO, &format!("tags/{tag}")),
                        api(PHP_REPO, ""),
                    ] {
                        use trm_app::http::Http;
                        let t = UreqHttp.get_text(&u).unwrap_or_else(|e| format!("Fehler: {e}"));
                        let names: Vec<&str> = t.split("\"name\":").skip(1).filter_map(|x| x.split('"').nth(1)).take(40).collect();
                        println!("  {u}: {} {names:?}", t.chars().take(400).collect::<String>());
                    }
                }
                bad.push(i.id);
            }
        }
    }
    l.app.shutdown(false);
    assert!(bad.is_empty(), "nicht gelaufen: {}", bad.join(", "));
}
