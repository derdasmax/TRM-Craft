//! Updates und Rückfall-Schutz über die ganze App.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use trm_app::host::QuietHost;
use trm_app::updater::testing::MockUpdates;
use trm_app::{App, Services};
use trm_platform::{AppDirs, DirsInput, Os};

struct T {
    app: Arc<App>,
    up: Arc<MockUpdates>,
    host: Arc<QuietHost>,
    events: Arc<std::sync::Mutex<Vec<(String, Value)>>>,
    _rt: tokio::runtime::Runtime,
}

fn start(dir: &std::path::Path, version: &str, offers: &[(&str, &str)]) -> T {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (events, host, up) = (Arc::default(), Arc::new(QuietHost::default()), Arc::new(MockUpdates::default()));
    for (a, b) in offers {
        up.offers.lock().unwrap().push((a.to_string(), b.to_string()));
    }
    let i = DirsInput {
        home: Some(dir.join("home")),
        ..DirsInput::default()
    };
    let mut m = http(true);
    let mut list = json!([
        {"tag_name": "v2.2.0-beta.1", "prerelease": true, "body": "Beta", "published_at": "2026-12-01", "assets": [{"name": "latest.json"}]},
        {"tag_name": "v2.1.0", "prerelease": false, "body": "Neu"}, {"tag_name": "website", "prerelease": false},
        {"tag_name": "v9.0.0", "draft": true}, {"tag_name": "v3.0.0", "assets": [{"name": "latest.yml"}]}
    ]);
    if offers.iter().any(|o| o.0 == STABLE) {
        let l = list.as_array_mut().unwrap();
        l.push(json!({"tag_name": "v2.0.0", "assets": [{"name": "latest.json"}]}));
    }
    m.texts.insert(
        "GET https://api.github.com/repos/derdasmax/TRM-Craft/releases?per_page=30".into(),
        list.to_string(),
    );
    let with = Services {
        updates: up.clone(),
        ..services(&host)
    };
    let dirs = AppDirs::compute(Os::current(), &i).unwrap();
    let app = App::new(dirs, version, true, options(&events, &rt, m), with).unwrap();
    T {
        app,
        up,
        host,
        events,
        _rt: rt,
    }
}

impl T {
    fn call(&self, c: &str, a: Value) -> Value {
        self.app.handle(c, a).unwrap_or_else(|x| panic!("{c}: {}", x.error))
    }
    fn state(&self) -> Value {
        self.call("updater.getState", Value::Null)
    }
    fn log(&self) -> String {
        self.up.log.lock().unwrap().join("\n")
    }
    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "nicht eingetreten: {what}\n{}\n{}", self.state(), self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

const STABLE: &str = "releases/latest/download/latest.json";
const RELAUNCH: &str = "Neustart";

fn relaunched(t: &T) -> bool {
    t.host.0.lock().unwrap().iter().any(|l| l.contains(RELAUNCH))
}

#[test]
fn finds_loads_and_installs_with_countdown_for_running_servers() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.0.0", &[(STABLE, "2.1.0")]);
    let id = t.call("servers.create", create_input("Welt", Some(free_port())))["id"]
        .as_str()
        .unwrap()
        .to_string();
    t.call("settings.update", json!({ "updates": { "autoInstall": false } }));
    t.call("updater.check", Value::Null);
    assert_eq!(
        (t.state()["phase"].clone(), t.state()["version"].clone()),
        (json!("available"), json!("2.1.0"))
    );
    t.call("updater.download", Value::Null);
    assert_eq!(t.state()["phase"], "ready");
    t.call("servers.start", json!(id));
    let running = || t.call("servers.list", Value::Null)[0]["status"] == "running";
    t.until("läuft", running);

    // Schlägt die Installation fehl, wird das ehrlich angezeigt.
    t.up.fail_install.store(true, Ordering::SeqCst);
    t.call("updater.installNow", Value::Null);
    t.until("Fehler", || t.state()["phase"] == "error");
    let ev = t.events.lock().unwrap().clone();
    let left: Vec<u64> = ev
        .iter()
        .filter(|(n, _)| n == "updater.state")
        .filter_map(|(_, p)| p["secondsLeft"].as_u64())
        .collect();
    assert_eq!((left.first(), left.last(), left.len()), (Some(&60), Some(&1), 60));
    assert!(running(), "taugt das Update nichts, läuft der Server weiter");
    t.up.fail_install.store(false, Ordering::SeqCst);
    t.call("updater.check", Value::Null);
    t.call("updater.download", Value::Null);
    t.call("updater.installNow", Value::Null);
    t.until("Countdown", || t.state()["phase"] == "countdown");
    t.call("updater.skipCountdown", Value::Null);
    t.until("Neustart", || relaunched(&t));
    t.app.shutdown(false);
}

#[test]
fn channels_releases_and_rollback() {
    let d = tempfile::tempdir().unwrap();
    let t = start(
        d.path(),
        "2.0.0",
        &[("v2.2.0-beta.1/latest.json", "2.2.0-beta.1"), ("v1.9.0/latest.json", "1.9.0")],
    );
    let l = t.call("updater.releases", Value::Null);
    let names: Vec<&str> = l.as_array().unwrap().iter().map(|r| r["version"].as_str().unwrap()).collect();
    assert_eq!(names, ["2.2.0-beta.1", "2.1.0", "3.0.0"]);
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["phase"], "error", "ohne Angaben im Release: {}", t.state());
    t.call("settings.update", json!({ "updates": { "channel": "beta" } }));
    t.call("updater.check", Value::Null);
    assert_eq!(
        (t.state()["phase"].clone(), t.state()["version"].clone()),
        (json!("ready"), json!("2.2.0-beta.1"))
    );

    for bad in ["", "latest", "../x", "1.2"] {
        assert!(t.app.handle("updater.rollback", json!(bad)).is_err());
    }
    assert!(t.app.handle("updater.rollback", json!("1.0.0")).is_err(), "gibt es nicht");
    t.call("updater.rollback", json!("1.9.0"));
    t.until("Neustart", || relaunched(&t));
    assert!(t.log().ends_with("download\ninstall\nfinish true"), "{}", t.log());
}

#[test]
fn quits_with_a_silent_install_and_beta_can_go_back() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.1.0-beta.3", &[(STABLE, "2.0.0")]);
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["version"], "2.0.0");
    assert!(t.log().contains("latest.json true"));
    t.app.shutdown(false);
    t.app.install_on_quit();
    assert!(t.log().ends_with("install\nfinish false"));
}

#[test]
fn first_beta_waits_quietly_for_the_first_stable_release() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.0.0-beta.2", &[]);
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["phase"], "uptodate", "{}", t.state());
}

#[test]
fn broken_version_is_replaced_and_not_offered_again() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.0.0", &[]);
    assert!(!t.app.startup_guard());
    t.app.mark_healthy();
    t.app.shutdown(false);
    drop(t);
    for i in 1..=4 {
        let t = start(d.path(), "2.1.0", &[("v2.0.0/latest.json", "2.0.0")]);
        assert_eq!(t.app.startup_guard(), i == 4, "Start {i}");
        t.app.shutdown(false);
        if i == 4 {
            assert!(t.log().ends_with("restore 2.0.0\nfind https://github.com/derdasmax/TRM-Craft/releases/download/v2.0.0/latest.json true\ndownload\ninstall\nfinish true"), "{}", t.log());
        }
    }
    let t = start(d.path(), "2.0.0", &[(STABLE, "2.1.0")]);
    assert!(!t.app.startup_guard());
    assert_eq!(t.state()["rolledBackFrom"], "2.1.0");
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["phase"], "uptodate", "die defekte Version wird nicht wieder angeboten");
    t.app.shutdown(false);
}

#[test]
fn the_kept_version_comes_back_without_internet() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.2.0", &[]);
    assert!(!t.app.startup_guard());
    t.app.mark_healthy();
    t.app.shutdown(false);
    drop(t);
    for i in 1..=4 {
        let t = start(d.path(), "2.2.1", &[]);
        t.up.kept.store(true, Ordering::SeqCst);
        assert_eq!(t.app.startup_guard(), i == 4, "Start {i}");
        assert_eq!(t.log(), if i == 4 { "restore 2.2.0\nfinish true" } else { "" });
        t.app.shutdown(false);
    }
}

#[test]
fn diagnose_checks_everything() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.0.0", &[]);
    let taken = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let id = t.call("servers.create", create_input("Welt", Some(free_port())))["id"]
        .as_str()
        .unwrap()
        .to_string();
    t.call("servers.update", json!({ "id": id, "patch": { "port": port } }));
    let l = t.call("diagnose.run", Value::Null);
    let get = |id: &str| {
        l.as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{id}: {l}"))
            .clone()
    };
    assert_eq!(
        (get("data")["status"].clone(), get("sftp")["status"].clone()),
        (json!("ok"), json!("ok"))
    );
    assert_eq!(get("internet")["status"], "ok");
    assert_eq!(get(&format!("port-{id}"))["fix"]["kind"], "open-properties");
    get("java-21");
    get("playit");
}

#[test]
fn quitting_during_the_countdown_does_not_reopen_the_app() {
    let d = tempfile::tempdir().unwrap();
    let t = start(d.path(), "2.0.0", &[(STABLE, "2.1.0")]);
    let id = t.call("servers.create", create_input("Welt", Some(free_port())))["id"].clone();
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["phase"], "ready");
    t.call("servers.start", id);
    t.until("läuft", || t.call("servers.list", Value::Null)[0]["status"] == "running");
    t.call("updater.installNow", Value::Null);
    t.until("Countdown", || t.state()["phase"] == "countdown");
    t.app.shutdown(false);
    t.app.install_on_quit();
    t.until("Countdown beendet", || t.state()["phase"] != "countdown");
    std::thread::sleep(Duration::from_millis(300));
    // Installiert wird einmal und still, ohne die App wieder zu öffnen.
    let done: Vec<String> = t.log().lines().filter(|l| l.starts_with("finish")).map(str::to_string).collect();
    assert_eq!(done, ["finish false"]);
    assert!(!relaunched(&t));
}

#[test]
fn a_version_left_by_hand_does_not_come_back_on_its_own() {
    let d = tempfile::tempdir().unwrap();
    let offers = [("v2.0.0/latest.json", "2.0.0"), (STABLE, "2.1.0")];
    let did = |t: &T, what: &str| t.log().lines().any(|l| l == what);
    let t = start(d.path(), "2.1.0", &offers);
    assert!(!t.app.startup_guard());
    t.call("updater.rollback", json!("2.0.0"));
    t.until("Neustart", || relaunched(&t));
    drop(t);

    // Wieder auf 2.0.0: Die Suche beim Start und in der Zeit danach lässt 2.1.0 liegen.
    let t = start(d.path(), "2.0.0", &offers);
    assert!(!t.app.startup_guard());
    t.call("settings.update", json!({ "updates": { "installMode": "idle" } }));
    t.app.start_background(t._rt.handle()).unwrap();
    t.until("automatische Suche", || t.log().contains("find"));
    t.until("Suche fertig", || t.state()["phase"] == "uptodate");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!did(&t, "download"), "{}", t.log());
    // Von Hand gesucht wird sie angeboten, aber erst auf Wunsch geladen und nie von selbst installiert.
    t.call("updater.check", Value::Null);
    assert_eq!(
        (t.state()["phase"].clone(), t.state()["version"].clone()),
        (json!("available"), json!("2.1.0"))
    );
    t.call("updater.download", Value::Null);
    assert_eq!(t.state()["phase"], "ready");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!did(&t, "install"), "{}", t.log());
    t.call("updater.installNow", Value::Null);
    t.until("Neustart", || relaunched(&t));
    drop(t);

    // Selbst wieder installiert: Ab jetzt gilt sie als gewollt.
    let t = start(d.path(), "2.1.0", &offers);
    assert!(!t.app.startup_guard());
    t.app.shutdown(false);
    drop(t);
    let t = start(d.path(), "2.0.0", &offers);
    t.call("updater.check", Value::Null);
    assert_eq!(t.state()["phase"], "ready");
    t.app.shutdown(false);
}
