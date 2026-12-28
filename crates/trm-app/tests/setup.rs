//! Systemauswahl, gemeinsamer Datenordner, Übernahme und Autostart.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use trm_app::host::QuietHost;
use trm_app::sys::testing::MockSys;
use trm_app::{setup, App, Services};
use trm_platform::{AppDirs, DirsInput, Os};
use trm_remote::protocol::ErrorCode;

const REC: &str = r#"{"servers":[{"id":"ID","name":"NAME","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"launch":{"type":"jar","jar":"server.jar"}}]}"#;

fn old_data(dir: &Path, id: &str, name: &str) {
    fs::create_dir_all(dir.join("servers").join(id).join("world")).unwrap();
    fs::write(dir.join("servers").join(id).join("world/level.dat"), id).unwrap();
    fs::write(dir.join("servers.json"), REC.replace("ID", id).replace("NAME", name)).unwrap();
}

struct Pc {
    dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    sys: Arc<MockSys>,
}

impl Pc {
    fn new() -> Pc {
        Pc {
            dir: tempfile::tempdir().unwrap(),
            rt: tokio::runtime::Runtime::new().unwrap(),
            sys: Arc::default(),
        }
    }
    fn input(&self) -> DirsInput {
        let home = self.dir.path().join("home");
        DirsInput {
            xdg_config_home: Some(home.join("cfg")),
            xdg_data_home: Some(home.join("dat")),
            xdg_cache_home: Some(home.join("cac")),
            appdata: Some(home.join("roaming")),
            localappdata: Some(home.join("local")),
            home: Some(home),
            shared_data_dir: None,
        }
    }
    fn own(&self, os: Os) -> AppDirs {
        AppDirs::compute(os, &self.input()).unwrap()
    }
    fn start(&self, os: Os) -> Arc<App> {
        let dirs = setup::prepare(os, &self.input(), "2.0.0").unwrap();
        let with = Services {
            sys: self.sys.clone(),
            ..services(&Arc::new(QuietHost::default()))
        };
        App::new(dirs, "2.0.0", false, options(&Arc::default(), &self.rt, http(true)), with).unwrap()
    }
}

fn names(a: &App) -> Vec<String> {
    let l = a.handle("servers.list", Value::Null).unwrap();
    let mut v: Vec<String> = l.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().into()).collect();
    v.sort();
    v
}

#[test]
fn first_start_asks_and_remembers_only_the_right_answer() {
    let pc = Pc::new();
    let a = pc.start(Os::Linux);
    assert_eq!(a.handle("setup.state", Value::Null).unwrap()["choice"], Value::Null);
    let r = a.handle("setup.choose", json!({"os": "windows"})).unwrap();
    assert!(r["mismatch"].as_str().unwrap().contains("Windows"));
    assert_eq!(a.handle("setup.state", Value::Null).unwrap()["choice"], Value::Null);
    let r = a.handle("setup.choose", json!({"os": "linux", "dual": true})).unwrap();
    assert_eq!(r["mismatch"], Value::Null);
    let s = a.handle("setup.state", Value::Null).unwrap();
    assert_eq!((&s["choice"], &s["dual"]), (&json!("linux"), &json!(true)));
    assert!(a.handle("setup.choose", json!({"os": "mac"})).is_err());
    a.shutdown(false);
}

#[test]
fn both_systems_share_one_folder() {
    let pc = Pc::new();
    let drive = pc.dir.path().join("laufwerk");
    fs::create_dir_all(&drive).unwrap();
    // Windows richtet den Ordner ein und bringt seinen Server mit.
    old_data(&pc.own(Os::Windows).data, "w1", "Aus Windows");
    let a = pc.start(Os::Windows);
    let r = a.handle("setup.share", json!({"path": drive, "copy": true})).unwrap();
    assert_eq!(r["servers_imported"], json!(["Aus Windows"]));
    a.shutdown(false);
    let a = pc.start(Os::Windows);
    assert_eq!(a.dirs.data, drive.join("TRM-Craft"));
    assert!(!a.dirs.tools.starts_with(&drive), "Java liegt im gemeinsamen Ordner");
    assert_eq!(names(&a), ["Aus Windows"]);
    let own = pc.own(Os::Windows);
    assert!(!own.data.join("servers.json").exists(), "alter Stand nicht beiseitegelegt");
    a.handle("settings.update", json!({"accent": "violet"})).unwrap();

    // Linux kommt dazu, solange Windows noch läuft: gesperrt, mit klarer Meldung.
    old_data(&pc.own(Os::Linux).data, "l1", "Aus Linux");
    let l = pc.start(Os::Linux);
    let e = l.handle("setup.share", json!({"path": drive, "copy": true})).unwrap_err();
    assert!(e.code == ErrorCode::Conflict && e.error.contains("unter Windows"), "{}", e.error);
    a.shutdown(false);
    let r = l.handle("setup.share", json!({"path": drive, "copy": true})).unwrap();
    assert_eq!(r["servers_imported"], json!(["Aus Linux"]));
    l.shutdown(false);
    let l = pc.start(Os::Linux);
    assert_eq!(names(&l), ["Aus Linux", "Aus Windows"]);
    assert_eq!(
        l.handle("settings.get", Value::Null).unwrap()["accent"],
        "violet",
        "Einstellungen gelten für beide"
    );
    let s = l.handle("setup.state", Value::Null).unwrap();
    assert_eq!(s["shared"]["active"], true);
    assert!(s["shared"]["visits"]["windows"].is_object() && s["shared"]["visits"]["linux"].is_object());
    // Alles Beiseitegelegte ist schon da, also gibt es nichts zu übernehmen.
    assert_eq!(l.handle("setup.legacy", Value::Null).unwrap(), json!([]));
    l.shutdown(false);

    // Partition nicht da: Start mit eigenen, leeren Daten statt mit veralteten Welten.
    fs::rename(&drive, pc.dir.path().join("weg")).unwrap();
    let l = pc.start(Os::Linux);
    assert!(names(&l).is_empty());
    let s = l.handle("setup.state", Value::Null).unwrap();
    assert_eq!((&s["shared"]["active"], &s["shared"]["mounted"]), (&json!(false), &json!(false)));
    l.shutdown(false);
    fs::rename(pc.dir.path().join("weg"), &drive).unwrap();

    // Zurück zu eigenen Daten: Der aktuelle Stand kommt mit, der gemeinsame Ordner bleibt.
    let l = pc.start(Os::Linux);
    fs::write(l.dirs.servers().join("l1/world/level.dat"), "neu").unwrap();
    l.handle("setup.unshare", json!({"copy": true})).unwrap();
    l.shutdown(false);
    let l = pc.start(Os::Linux);
    assert_eq!(l.dirs.data, pc.own(Os::Linux).data);
    assert_eq!(names(&l), ["Aus Linux", "Aus Windows"]);
    assert_eq!(fs::read_to_string(l.dirs.servers().join("l1/world/level.dat")).unwrap(), "neu");
    assert!(drive.join("TRM-Craft/servers/w1").is_dir());
    l.shutdown(false);
}

#[test]
fn electron_data_is_kept_and_reported() {
    let pc = Pc::new();
    let own = pc.own(Os::Windows);
    old_data(&own.data, "e1", "Alt");
    fs::write(own.data.join("settings.json"), r#"{"accent":"rose"}"#).unwrap();
    fs::write(own.data.join("secrets.json"), r#"{"curseforge":"AAAA","cloudflare":"QkJCQg=="}"#).unwrap();
    // Das schon geladene Java zieht mit um, sein alter Ordner verschwindet.
    let old_java = own.tools.parent().unwrap().join("runtimes");
    fs::create_dir_all(old_java.join("java-21/bin")).unwrap();
    fs::write(old_java.join("java-21/bin/java.exe"), "java").unwrap();
    let a = pc.start(Os::Windows);
    assert!(own.java().join("java-21/bin/java.exe").is_file() && !old_java.exists());
    a.adopt_secrets(&|b| (b == b"BBBB").then(|| b"token-x".to_vec()));
    assert_eq!(a.handle("secrets.has", json!("cloudflare")).unwrap(), true);
    let s = a.handle("setup.state", Value::Null).unwrap();
    assert_eq!(s["choice"], "windows", "wer umsteigt, wird nicht noch einmal gefragt");
    let m = &s["migration"];
    assert_eq!(
        (&m["servers"], &m["keys"], &m["lostKeys"]),
        (&json!(1), &json!(1), &json!(["curseforge"]))
    );
    assert!(Path::new(m["backup"].as_str().unwrap()).join("servers.json").is_file());
    assert_eq!(names(&a), ["Alt"]);
    a.handle("setup.migrationSeen", Value::Null).unwrap();
    assert_eq!(a.handle("setup.state", Value::Null).unwrap()["migration"], Value::Null);
    a.shutdown(false);
}

#[test]
fn linux_finds_and_imports_the_windows_installation() {
    let pc = Pc::new();
    let c = pc.dir.path().join("c");
    old_data(&c.join("Users/Max/AppData/Roaming/TRM-Craft"), "w9", "Vom Windows-Laufwerk");
    let l = json!({"blockdevices": [{"name": "sda3", "fstype": "ntfs", "uuid": "AB12", "size": 90_000_000_000u64, "mountpoints": [c]}]});
    pc.sys.answer("lsblk", 0, &l.to_string());
    let a = pc.start(Os::Linux);
    let found = a.handle("setup.legacy", Value::Null).unwrap();
    assert_eq!(found[0]["servers"], json!(["Vom Windows-Laufwerk"]));
    let r = a.handle("setup.import", json!({"path": found[0]["path"]})).unwrap();
    assert_eq!(r["servers_imported"], json!(["Vom Windows-Laufwerk"]));
    assert_eq!(names(&a), ["Vom Windows-Laufwerk"]);
    assert!(
        a.handle("setup.import", json!({"path": found[0]["path"]})).is_err(),
        "doppelt übernommen"
    );
    assert!(a.handle("setup.import", json!({"path": "relativ"})).is_err());
    a.shutdown(false);
}

#[test]
fn partitions_and_mounting() {
    let pc = Pc::new();
    let l = json!({"blockdevices": [{"name": "sda", "children": [
        {"name": "sda1", "fstype": "ext4", "uuid": "1", "size": 90_000_000_000u64, "mountpoints": ["/"]},
        {"name": "sda5", "fstype": "ntfs", "label": "Spiele", "uuid": "01D8AB", "size": 90_000_000_000u64, "mountpoints": [null]}]}]});
    pc.sys.answer("lsblk", 0, &l.to_string());
    let a = pc.start(Os::Linux);
    let p = a.handle("setup.partitions", Value::Null).unwrap();
    assert_eq!(p.as_array().unwrap().len(), 1);
    assert_eq!((&p[0]["label"], &p[0]["ready"]), (&json!("Spiele"), &json!(false)));
    assert!(a.handle("setup.mount", json!({"uuid": "gibt-es-nicht"})).is_err());
    pc.sys.answer("pkexec", 126, "");
    assert!(a
        .handle("setup.mount", json!({"uuid": "01D8AB"}))
        .unwrap_err()
        .error
        .contains("abgebrochen"));
    pc.sys.answer("pkexec", 0, "");
    assert_eq!(
        a.handle("setup.mount", json!({"uuid": "01D8AB"})).unwrap()["path"],
        "/mnt/trm-shared"
    );
    a.shutdown(false);
}

#[test]
fn windows_fast_startup() {
    let pc = Pc::new();
    pc.sys.answer("reg query HKLM", 0, "    HiberbootEnabled    REG_DWORD    0x1\r\n");
    let a = pc.start(Os::Windows);
    let s = a.handle("setup.state", Value::Null).unwrap();
    assert!(s["fastStartup"] == "on" && s["fastStartupAdvice"].as_str().unwrap().contains("Schnellstart"));
    assert!(
        a.handle("setup.fastStartupOff", Value::Null).is_err(),
        "Erfolg gemeldet, obwohl er noch an ist"
    );
    pc.sys.answer("reg query HKLM", 0, "    HiberbootEnabled    REG_DWORD    0x0\r\n");
    a.handle("setup.fastStartupOff", Value::Null).unwrap();
    a.shutdown(false);
}

#[test]
fn autostart_modes() {
    let pc = Pc::new();
    let a = pc.start(Os::Linux);
    let mode = |m: &str| a.handle("setup.autostart", json!({ "mode": m }));
    let state = || a.handle("setup.state", Value::Null).unwrap()["autostart"].clone();
    mode("login").unwrap();
    assert_eq!(state(), "login");
    let cfg = pc.input().xdg_config_home.unwrap();
    let t = fs::read_to_string(cfg.join("autostart/trm-craft.desktop")).unwrap();
    assert!(t.contains("--hidden"), "{t}");
    assert!(mode("service").is_err(), "systemctl fehlt, trotzdem Erfolg");
    pc.sys.answer("systemctl", 0, "");
    mode("service").unwrap();
    assert_eq!(state(), "service");
    assert!(!cfg.join("autostart/trm-craft.desktop").exists());
    let log = pc.sys.log.lock().unwrap().join("\n");
    assert!(log.contains("systemctl --user enable trm-craft.service") && log.contains("loginctl enable-linger"));
    mode("off").unwrap();
    assert_eq!(state(), "off");
    assert!(mode("immer").is_err());
    a.shutdown(false);

    let pc = Pc::new();
    let a = pc.start(Os::Windows);
    assert!(a.handle("setup.autostart", json!({"mode": "service"})).is_err());
    pc.sys.answer("reg add HKCU", 0, "");
    a.handle("setup.autostart", json!({"mode": "login"})).unwrap();
    assert!(pc
        .sys
        .log
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("CurrentVersion\\Run") && l.contains("--hidden")));
    a.shutdown(false);
}

#[test]
fn autostart_follows_the_program_and_the_old_msi_goes_away() {
    let pc = Pc::new();
    let a = pc.start(Os::Linux);
    assert!(!a.repair_autostart().unwrap());
    a.handle("setup.autostart", json!({ "mode": "login" })).unwrap();
    assert!(!a.repair_autostart().unwrap(), "zeigt schon auf dieses Programm");
    let f = pc.input().xdg_config_home.unwrap().join("autostart/trm-craft.desktop");
    fs::write(
        &f,
        "[Desktop Entry]\nName=TRM-Craft\nExec=/usr/bin/trm-craft --hidden\nIcon=trm-craft\n",
    )
    .unwrap();
    assert!(a.repair_autostart().unwrap());
    let t = fs::read_to_string(&f).unwrap();
    assert!(!t.contains("/usr/bin/trm-craft") && t.contains("Icon=trm-craft-app"), "{t}");
    a.shutdown(false);

    let pc = Pc::new();
    let a = pc.start(Os::Windows);
    let state = || a.handle("setup.state", Value::Null).unwrap()["oldInstall"].clone();
    assert_eq!(state(), Value::Null);
    assert!(a.handle("setup.removeOldInstall", Value::Null).is_err());
    let code = "{0A1B2C3D-0000-1111-2222-333344445555}";
    let hit = format!("\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{code}\r\n    DisplayName    REG_SZ    TRM-Craft\r\n");
    pc.sys.answer("reg query HKLM\\SOFTWARE", 0, &hit);
    assert_eq!(state(), "msi");
    // Abgelehnt: Das wird nicht als Erfolg gemeldet.
    assert!(a.handle("setup.removeOldInstall", Value::Null).is_err());
    let log = pc.sys.log.lock().unwrap().join("\n");
    assert!(log.contains("msiexec.exe") && log.contains(code) && log.contains("RunAs"), "{log}");
    a.shutdown(false);
}
