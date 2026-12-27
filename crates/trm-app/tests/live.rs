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

fn live(loader: &str, version: &str) {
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
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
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
