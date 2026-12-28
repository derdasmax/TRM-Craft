//! Gemeinsames Testgerüst: eine App mit eigenen Ordnern, Attrappen für das Netz und für Java.
#![allow(dead_code)]

use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use trm_app::host::QuietHost;
use trm_app::http::testing::MockHttp;
use trm_app::servers::Options;
use trm_app::sys::testing::MockSys;
use trm_app::updater::testing::MockUpdates;
use trm_app::vault::{MemVault, Vault};
use trm_app::{App, Services};
use trm_platform::{AppDirs, DirsInput, Os};

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const VJSON_URL: &str = "https://piston-meta.mojang.com/v1/packages/b/1.21.4.json";
pub const JAR_URL: &str = "https://piston-data.mojang.com/v1/objects/x/server.jar";
pub const JAR: &[u8] = b"FAKE-SERVER-JAR";

pub fn sha1_hex(b: &[u8]) -> String {
    hex::encode(Sha1::digest(b))
}

pub fn http(good_sum: bool) -> MockHttp {
    let mut m = MockHttp::default();
    m.texts.insert(
        MANIFEST_URL.into(),
        json!({"latest":{"release":"1.21.4","snapshot":"1.21.4"},"versions":[
            {"id":"1.21.4","type":"release","url":VJSON_URL,"releaseTime":"2024-12-03T10:00:00+00:00"},
            {"id":"1.8.9","type":"release","url":"https://piston-meta.mojang.com/v1/packages/c/1.8.9.json","releaseTime":"2015-12-09T00:00:00+00:00"}]})
        .to_string(),
    );
    let sum = if good_sum { sha1_hex(JAR) } else { "0".repeat(40) };
    m.texts.insert(
        VJSON_URL.into(),
        json!({"downloads":{"server":{"url":JAR_URL,"sha1":sum,"size":JAR.len()}},"javaVersion":{"majorVersion":21}}).to_string(),
    );
    m.files.insert(JAR_URL.into(), JAR.to_vec());
    m
}

/// Jeder Test ist eine eigene App mit echten Ports; nacheinander kommen sie sich bei der Portsuche nicht in die Quere.
pub static SERIAL: Mutex<()> = Mutex::new(());

/// Dasselbe über mehrere Testprogramme hinweg: Sie laufen oft gleichzeitig und benutzen dieselben festen Ports.
pub fn only_one() -> std::fs::File {
    let f = std::fs::File::create(std::env::temp_dir().join("trm-craft-tests.lock")).unwrap();
    f.lock().unwrap();
    f
}

pub struct Env {
    pub app: Arc<App>,
    pub host: Arc<QuietHost>,
    pub events: Arc<Mutex<Vec<(String, Value)>>>,
    pub rt: tokio::runtime::Runtime,
    pub dir: tempfile::TempDir,
    _serial: (std::fs::File, std::sync::MutexGuard<'static, ()>),
}

pub fn options(events: &Arc<Mutex<Vec<(String, Value)>>>, rt: &tokio::runtime::Runtime, h: MockHttp) -> Options {
    let ev = events.clone();
    Options {
        emit: Arc::new(move |n, p| ev.lock().unwrap().push((n.to_string(), p))),
        rt: rt.handle().clone(),
        http: Arc::new(h),
        java_override: Some(env!("CARGO_BIN_EXE_fake-java").into()),
        restart_delay: Some(Duration::from_millis(200)),
        idle_override: Some(Duration::from_secs(60)),
        second: Duration::from_millis(20),
    }
}

pub fn services(host: &Arc<QuietHost>) -> Services {
    Services {
        host: host.clone(),
        vault: Arc::new(MemVault::default()),
        sys: Arc::new(MockSys::default()),
        updates: Arc::new(MockUpdates::default()),
    }
}

pub fn env_with(h: MockHttp, sys: Arc<MockSys>) -> Env {
    build(h, sys, Arc::new(MemVault::default()))
}

pub fn env(h: MockHttp) -> Env {
    env_with(h, Arc::default())
}

pub fn build(h: MockHttp, sys: Arc<MockSys>, vault: Arc<dyn Vault>) -> Env {
    let own = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let serial = (only_one(), own);
    let dir = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let events: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let host = Arc::new(QuietHost::default());
    let i = DirsInput {
        home: Some(dir.path().join("home")),
        shared_data_dir: None,
        ..DirsInput::default()
    };
    let app = App::new(
        AppDirs::compute(Os::current(), &i).unwrap(),
        "2.0.0-dev",
        false,
        options(&events, &rt, h),
        Services {
            sys,
            vault,
            ..services(&host)
        },
    )
    .unwrap();
    Env {
        app,
        host,
        events,
        rt,
        dir,
        _serial: serial,
    }
}

pub fn create_input(name: &str, port: Option<u16>) -> Value {
    let mut i = json!({"name": name, "loader": "vanilla", "mcVersion": "1.21.4", "ramMb": 1024, "acceptEula": true, "motd": "Hallo", "maxPlayers": 8, "gamemode": "survival"});
    if let Some(p) = port {
        i["port"] = json!(p);
    }
    json!({"token": "t1", "input": i})
}

pub fn wait_status(e: &Env, id: &str, want: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        let l = e.app.handle("servers.list", Value::Null).unwrap();
        if l.as_array().unwrap().iter().any(|s| s["id"] == id && s["status"] == want) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Hält die erste Anfrage an eine Adresse auf, bis der Test sie weiterlässt (höchstens 10 Sekunden).
pub struct Gate {
    at: Mutex<std::sync::mpsc::Receiver<()>>,
    go: std::sync::mpsc::Sender<()>,
}
impl Gate {
    pub fn on(m: &mut MockHttp, part: &'static str) -> Gate {
        let (here, at) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let state = Mutex::new(Some((here, wait)));
        m.hook = Some(Arc::new(move |url| {
            let first = url.contains(part).then(|| state.lock().unwrap().take()).flatten();
            if let Some((here, wait)) = first {
                let _ = here.send(());
                let _ = wait.recv_timeout(Duration::from_secs(10));
            }
        }));
        Gate { at: Mutex::new(at), go }
    }
    pub fn reached(&self) {
        self.at.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
    }
    pub fn open(&self) {
        let _ = self.go.send(());
    }
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

impl Env {
    /// Schließt die App und öffnet sie mit denselben Ordnern wieder.
    pub fn reopen(self, change: impl FnOnce(&mut MockHttp)) -> Env {
        let Env {
            app,
            host,
            events,
            rt,
            dir,
            _serial,
        } = self;
        app.shutdown(false);
        let dirs = app.dirs.clone();
        drop(app);
        let mut h = http(true);
        change(&mut h);
        let app = App::new(dirs, "2.0.0-dev", false, options(&events, &rt, h), services(&host)).unwrap();
        Env {
            app,
            host,
            events,
            rt,
            dir,
            _serial,
        }
    }
}

pub fn fabric(m: &mut MockHttp) {
    let mut t = |u: &str, v: &str| m.texts.insert(u.into(), v.into());
    t(
        "https://meta.fabricmc.net/v2/versions/loader",
        r#"[{"version":"0.16.9","stable":true}]"#,
    );
    t(
        "https://meta.fabricmc.net/v2/versions/installer",
        r#"[{"version":"1.0.1","stable":true}]"#,
    );
    for l in ["0.16.9", "0.15.0"] {
        let u = format!("https://meta.fabricmc.net/v2/versions/loader/1.21.4/{l}/1.0.1/server/jar");
        m.files.insert(u, b"FABRIC".to_vec());
    }
}
