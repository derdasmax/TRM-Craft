//! Befehlsverteiler der App: Die Oberfläche ruft `invoke(befehl, argumente)` auf, hier landet jeder Aufruf.
//! Das Crate kennt kein Tauri; so lässt sich alles ohne Fenster testen, und die Fernzugriff-API nutzt später denselben Verteiler.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod backups;
mod confdoc;
mod configs;
mod crashguard;
mod create;
mod diagnose;
mod discord;
pub mod files;
mod friends;
pub mod host;
pub mod http;
pub mod insight;
pub mod install;
pub mod installer;
pub mod javamgr;
pub mod legacy;
pub mod live;
mod modpack;
mod mods;
mod modsources;
pub mod net;
pub mod notify;
mod offsite;
mod offsite_store;
mod ops;
mod orphans;
pub mod paths;
mod phone;
mod phpmgr;
mod place;
pub mod players;
mod pregen;
pub mod problems;
pub mod properties;
mod proxy;
pub mod remote;
pub mod schedule;
pub mod security;
pub mod selfupdate;
pub mod servers;
pub mod settings;
pub mod setup;
pub mod sftp;
mod statistik;
mod storage;
pub mod sys;
pub mod system;
mod testserver;
pub mod trash;
pub mod updater;
mod usage;
pub mod vault;
pub mod worlds;
pub mod ziputil;

use serde_json::Value;
use settings::SettingsStore;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use trm_platform::{AppDirs, DataLock, LockError, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Läuft unter dieser Nummer noch ein TRM-Craft? Nach einem Neustart kann die Nummer längst einem anderen Programm gehören.
fn same_app(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessStatus, ProcessesToUpdate, System};
    if pid == std::process::id() {
        return true;
    }
    let (other, me) = (Pid::from_u32(pid), Pid::from_u32(std::process::id()));
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::Some(&[other, me]), true);
    let name = |p: Pid| s.process(p).map(|p| p.name().to_string_lossy().to_lowercase());
    s.process(other).is_some_and(|p| p.status() != ProcessStatus::Zombie)
        && name(other).is_some_and(|n| n.starts_with("trm") || Some(&n) == name(me).as_ref())
}

/// Sperrt den Datenordner. So schreiben nie zwei TRM-Craft-Fenster (oder Windows und Linux im Dual-Boot) gleichzeitig hinein.
pub(crate) fn lock_data(data: &Path, own: Os) -> Result<DataLock, ApiError> {
    let path = data.join("trm-craft.lock");
    let host = sysinfo::System::host_name().unwrap_or_else(|| "pc".into());
    // Nach einem Absturz bleibt die Sperre liegen. Gibt es den Prozess auf diesem PC nicht mehr, gilt sie nicht.
    if let Some(l) = DataLock::peek(&path).filter(|l| l.os == own && l.host == host) {
        if !same_app(l.pid) {
            remove_stale(&path)?;
        }
    }
    DataLock::acquire(&path, own, &host, std::process::id(), now_ms()).map_err(|e| match e {
        LockError::HeldByOther { os, host: h } if os != own || h != host => ApiError::new(
            ErrorCode::Conflict,
            format!(
                "Der gemeinsame Datenordner wird gerade unter {} auf „{h}“ benutzt. Beende TRM-Craft dort zuerst. Wurde das andere System hart ausgeschaltet, warte 90 Sekunden und versuche es noch einmal.",
                if os == Os::Windows { "Windows" } else { "Linux" }
            ),
        ),
        LockError::HeldByOther { .. } => ApiError::new(
            ErrorCode::Conflict,
            "TRM-Craft läuft bereits und benutzt diesen Datenordner. Schließe das andere Fenster zuerst.",
        ),
        other => ApiError::new(ErrorCode::Internal, other.to_string()),
    })
}

fn remove_stale(path: &Path) -> Result<(), ApiError> {
    std::fs::remove_file(path).map_err(|e| ApiError::new(ErrorCode::Internal, format!("Alte Sperrdatei: {e}")))
}

/// Was die App von außen braucht. In Tests durch Attrappen ersetzbar.
pub struct Services {
    pub host: Arc<dyn host::Host>,
    pub vault: Arc<dyn vault::Vault>,
    pub sys: Arc<dyn sys::Sys>,
    pub updates: Arc<dyn updater::Updates>,
}

pub struct App {
    pub(crate) me: Weak<App>,
    pub dirs: AppDirs,
    pub version: String,
    pub packaged: bool,
    pub(crate) host: Arc<dyn host::Host>,
    pub(crate) vault: Arc<dyn vault::Vault>,
    pub(crate) sys: Arc<dyn sys::Sys>,
    pub(crate) net: net::Net,
    pub(crate) remote: remote::Remote,
    pub(crate) sftp: sftp::Sftp,
    pub(crate) discord: discord::Discord,
    pub(crate) phone: phone::Phone,
    pub(crate) offsite: offsite::Offsite,
    pub(crate) share: trm_remote::share::Share,
    pub(crate) share_error: Mutex<Option<String>>,
    pub(crate) updater: updater::Updater,
    pub(crate) guard: crashguard::Guard,
    pub(crate) settings: Mutex<SettingsStore>,
    pub servers: Arc<servers::Servers>,
    lock: Mutex<Option<DataLock>>,
    pub(crate) mods_lock: Mutex<()>,
    pub(crate) scan_lock: Mutex<()>,
    pub(crate) bench_lock: Mutex<()>,
    pub(crate) rules: Mutex<security::Rules>,
    pub(crate) problems: Mutex<problems::Store>,
    pub(crate) doctors: Mutex<HashMap<String, problems::Doctor>>,
    pub(crate) snaps: Mutex<HashMap<String, notify::Snap>>,
    pub(crate) event_counts: Mutex<BTreeMap<String, u64>>,
    /// Neue Logzeilen auf dem Weg zum Error-Assistenten.
    lines: Mutex<mpsc::Sender<(String, String)>>,
}

impl App {
    pub fn new(dirs: AppDirs, version: &str, packaged: bool, mut opts: servers::Options, with: Services) -> Result<Arc<App>, ApiError> {
        dirs.create_all()
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("Ordner konnten nicht angelegt werden: {e}")))?;
        let guard = lock_data(&dirs.data, dirs.os)?;
        let settings = SettingsStore::open(dirs.data.join("settings.json"));
        let problems = problems::Store::open(&dirs.data.join("errors-db.json")).map_err(servers::internal)?;
        let rules = security::Rules::load(&dirs.data.join("security-rules.json"));
        // Jedes Ereignis geht an die Oberfläche und danach an die Dienste der App.
        let link: Arc<OnceLock<Weak<App>>> = Arc::default();
        let (outside, l) = (opts.emit.clone(), link.clone());
        opts.emit = Arc::new(move |name, payload| {
            let app = l.get().and_then(Weak::upgrade);
            outside(name, payload.clone());
            if let Some(a) = app {
                a.on_event(name, &payload);
            }
        });
        let net = net::Net::new(&dirs, &opts, &with);
        let remote = remote::Remote::new(&dirs, &opts, &with, link.clone());
        let sftp = sftp::Sftp::new(&dirs, link.clone());
        let servers = Arc::new(servers::Servers::new(dirs.clone(), opts)?);
        let (tx, rx) = mpsc::channel();
        let crash = crashguard::Guard::new(&dirs.data, version);
        let app = Arc::new_cyclic(|me| App {
            me: me.clone(),
            dirs,
            version: version.to_string(),
            packaged,
            host: with.host,
            vault: with.vault,
            sys: with.sys,
            net,
            remote,
            sftp,
            discord: discord::Discord::default(),
            phone: phone::Phone::default(),
            offsite: offsite::Offsite::default(),
            share: trm_remote::share::Share::default(),
            share_error: Mutex::default(),
            updater: updater::Updater::new(version, with.updates.clone()),
            guard: crash,
            settings: Mutex::new(settings),
            servers,
            lock: Mutex::new(Some(guard)),
            mods_lock: Mutex::default(),
            scan_lock: Mutex::default(),
            bench_lock: Mutex::default(),
            rules: Mutex::new(rules),
            problems: Mutex::new(problems),
            doctors: Mutex::default(),
            snaps: Mutex::default(),
            event_counts: Mutex::default(),
            lines: Mutex::new(tx),
        });
        let _ = link.set(app.me.clone());
        let me = app.me.clone();
        let _ = app.servers.guard.set(Box::new(move |id| {
            if let Some(a) = me.upgrade() {
                a.guard_start(id);
            }
        }));
        let (me, sec) = (app.me.clone(), app.servers.o.second);
        std::thread::spawn(move || watch_lines(&rx, &me, sec));
        Ok(app)
    }

    /// Reagiert auf Ereignisse der Server. Läuft auf dem Faden des Absenders und darf deshalb nie lange dauern.
    fn on_event(&self, name: &str, p: &Value) {
        *servers::lock(&self.event_counts).entry(name.to_string()).or_default() += 1;
        let id = || p.as_str().or(p["id"].as_str()).unwrap_or("").to_string();
        match name {
            "servers.log" => {
                let line = p["line"].as_str().unwrap_or("").to_string();
                self.discord_line(&id(), &line);
                self.servers.pregen_line(&id(), &line);
                let _ = servers::lock(&self.lines).send((id(), line));
            }
            "servers.status" => {
                let list = self.notify_status(p);
                self.remote_server_events(p, &list);
                self.net_status(p);
                self.discord_changed(&id(), &list);
                self.servers.pregen_status(&id(), p["status"] == "running");
                let name = p["name"].as_str().unwrap_or("");
                for e in &list {
                    match e {
                        notify::Event::Crashed => {
                            let why = p["lastCrash"]["message"].as_str().unwrap_or("Der Server ist abgestürzt.");
                            self.phone(phone::Kind::Crash, &format!("„{name}“ ist abgestürzt"), why);
                        }
                        notify::Event::Join(who) => self.phone(phone::Kind::Join, name, &format!("{who} ist beigetreten.")),
                        _ => {}
                    }
                }
            }
            "servers.lowTps" => {
                let v = self.servers.view(&id()).unwrap_or(Value::Null);
                if v["notify"]["desktop"] == true && self.setting("notifications")["desktop"] == true {
                    let (n, t) = (v["name"].as_str().unwrap_or(""), p["tps"].as_f64().unwrap_or(0.0));
                    self.host.notify("TRM-Craft", &format!("{n}: Die TPS sind niedrig ({t:.1})."));
                }
            }
            "servers.pregen" if p["plan"]["state"] == "done" => {
                let name = self.servers.record(&id()).map(|r| r.name).unwrap_or_default();
                if self.setting("notifications")["desktop"] == true {
                    self.host.notify("TRM-Craft", &format!("{name}: Die Welt ist vorab erzeugt."));
                }
            }
            "servers.backupFailed" => {
                let name = self.servers.record(&id()).map(|r| r.name).unwrap_or_default();
                self.phone(
                    phone::Kind::Backup,
                    &format!("Backup von „{name}“ fehlgeschlagen"),
                    p["error"].as_str().unwrap_or(""),
                );
            }
            "servers.crashed" => {
                self.servers.statistics_crash(&id());
                let (me, id) = (self.me.clone(), id());
                self.servers.o.rt.spawn_blocking(move || {
                    if let Some(a) = me.upgrade() {
                        a.feed_crash(&id, Duration::from_secs(600));
                    }
                });
            }
            "servers.removed" => {
                let id = id();
                self.forget_problems(&id);
                servers::lock(&self.snaps).remove(&id);
                servers::lock(&self.doctors).remove(&id);
                let _ = self.vault.delete(&format!("discord:{id}"));
                let me = self.me.clone();
                self.servers.o.rt.spawn_blocking(move || {
                    if let Some(a) = me.upgrade() {
                        a.net_forget(&id);
                        a.sftp_forget(&id);
                    }
                });
            }
            "net.tunnel" => self.tunnel_changed(),
            _ => {}
        }
        self.remote_event(name, p);
    }

    /// Hintergrundarbeit: Spieler abgleichen, Autostart, Lebenszeichen der Datensperre, Aufräumen.
    pub fn start_background(self: &Arc<Self>, rt: &tokio::runtime::Handle) -> Result<(), ApiError> {
        self.servers.start_monitoring();
        self.net_start();
        self.remote_sync();
        self.sftp_sync();
        self.discord_sync();
        self.offsite_recover();
        self.share_sync();
        let me = self.me.clone();
        self.servers.o.rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(a) = me.upgrade() else { return };
                let _ = tokio::task::spawn_blocking(move || {
                    a.offsite_tick(chrono::Local::now());
                    a.pack_tick();
                })
                .await;
            }
        });
        self.updater_watch();
        let me = self.me.clone();
        rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                let Some(app) = me.upgrade() else { return };
                if !app.beat() {
                    return;
                }
            }
        });
        let me = self.me.clone();
        rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            loop {
                let Some(app) = me.upgrade() else { return };
                let _ = tokio::task::spawn_blocking(move || app.housekeeping()).await;
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        });
        self.servers.resume()
    }

    /// Lebenszeichen der Datensperre. `false`, wenn sie schon freigegeben ist.
    fn beat(&self) -> bool {
        let r = servers::lock(&self.lock).as_mut().map(|l| l.heartbeat(now_ms()));
        if let Some(Err(e)) = &r {
            self.warn(&format!("Sperrdatei nicht erneuert: {e}"));
        }
        r.is_some()
    }

    /// Stoppt alle Server sauber und gibt den Datenordner frei. Mehrfacher Aufruf ist harmlos.
    pub fn shutdown(&self, resume: bool) {
        self.discord_stop();
        self.offsite_stop();
        self.share.stop();
        self.net_stop();
        self.servers.shutdown(resume);
        self.servers.statistics_save();
        self.remote_stop();
        self.sftp.server.stop();
        if let Some(l) = servers::lock(&self.lock).take() {
            let _ = l.release();
        }
    }

    /// Führt einen Befehl aus. Unbekannte Befehle liefern einen ehrlichen Fehler, nie erfundene Daten.
    pub fn handle(&self, command: &str, args: Value) -> Result<Value, ApiError> {
        let r = self.dispatch(command, &args);
        // Ohne Argumente: Sie könnten Geheimnisse enthalten.
        if let Err(e) = r.as_ref().map_err(|e| &e.error) {
            if command != "app.log" {
                self.warn(&format!("Befehl {command} fehlgeschlagen: {e}"));
            }
        }
        r
    }

    fn dispatch(&self, c: &str, a: &Value) -> Result<Value, ApiError> {
        let found = match c {
            "modpacks.install" => Some(self.modpack_install(a)),
            "diagnose.run" => Some(Ok(self.diagnose().into())),
            "health.all" => Some(Ok(self.health_all())),
            "bench.run" => Some(self.bench_run(a["network"] == true)),
            "bench.history" => Some(Ok(self.bench_history().into())),
            "notify.discordTest" => Some(self.discord_test(a.as_str().unwrap_or(""))),
            _ => self
                .mods_cmd(c, a)
                .or_else(|| self.security_cmd(c, a))
                .or_else(|| self.storage_cmd(c, a))
                .or_else(|| self.problems_cmd(c, a))
                .or_else(|| self.net_cmd(c, a))
                .or_else(|| self.remote_cmd(c, a))
                .or_else(|| self.sftp_cmd(c, a))
                .or_else(|| self.updater_cmd(c, a))
                .or_else(|| self.setup_cmd(c, a))
                .or_else(|| self.discord_cmd(c, a))
                .or_else(|| self.phone_cmd(c, a))
                .or_else(|| self.pregen_cmd(c, a))
                .or_else(|| self.test_cmd(c, a))
                .or_else(|| self.offsite_cmd(c, a))
                .or_else(|| self.friends_cmd(c, a))
                .or_else(|| self.servers.conf_cmd(c, a))
                .or_else(|| {
                    let r = vault::command(self.vault.as_ref(), c, a);
                    if r.is_some() && c != "secrets.has" {
                        self.discord_sync();
                    }
                    r
                })
                .or_else(|| self.system_cmd(c, a))
                .or_else(|| self.servers.handle(c, a.clone())),
        };
        found.unwrap_or_else(|| {
            if let Some(r) = self.host.desktop(c, a) {
                r.map_err(servers::internal)
            } else if trm_remote::guard::known_command(c) {
                Err(ApiError::new(ErrorCode::Internal, format!("„{c}“ geht nur im Programmfenster.")))
            } else {
                Err(ApiError::new(ErrorCode::UnknownCommand, format!("Unbekannter Befehl: {c}")))
            }
        })
    }
}

/// Sammelt Logzeilen eine Sekunde lang und prüft sie gebündelt, damit viele Zeilen den Rechner nicht bremsen.
fn watch_lines(rx: &mpsc::Receiver<(String, String)>, me: &Weak<App>, wait: Duration) {
    const CONTEXT: usize = 20;
    let mut before: HashMap<String, Vec<String>> = HashMap::new();
    while let Ok(first) = rx.recv() {
        std::thread::sleep(wait);
        let mut new: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, line) in std::iter::once(first).chain(rx.try_iter()) {
            new.entry(id).or_default().push(line);
        }
        let Some(app) = me.upgrade() else { return };
        for (id, mut lines) in new {
            lines.drain(..lines.len().saturating_sub(2000));
            let ctx = before.entry(id.clone()).or_default();
            let from = ctx.len();
            ctx.append(&mut lines);
            app.feed(&id, ctx, from);
            ctx.drain(..ctx.len().saturating_sub(CONTEXT));
        }
    }
}

pub fn current_os() -> Os {
    Os::current()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use serde_json::json;
    use trm_platform::DirsInput;

    pub fn app_with(d: &std::path::Path, rt: &tokio::runtime::Runtime, http: MockHttp) -> Arc<App> {
        let i = DirsInput {
            home: Some(d.join("home")),
            shared_data_dir: None,
            ..DirsInput::default()
        };
        let o = servers::Options {
            emit: Arc::new(|_, _| {}),
            rt: rt.handle().clone(),
            http: Arc::new(http),
            java_override: None,
            restart_delay: None,
            idle_override: None,
            second: Duration::from_secs(1),
        };
        App::new(
            AppDirs::compute(Os::Linux, &i).unwrap(),
            "2.0.0-dev",
            false,
            o,
            Services {
                host: Arc::new(host::QuietHost::default()),
                vault: Arc::new(vault::MemVault::default()),
                sys: Arc::new(sys::testing::MockSys::default()),
                updates: Arc::new(updater::testing::MockUpdates::default()),
            },
        )
        .unwrap()
    }

    fn app(d: &std::path::Path, rt: &tokio::runtime::Runtime) -> Arc<App> {
        app_with(d, rt, MockHttp::default())
    }

    #[test]
    fn app_info_and_unknown_commands() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = app(d.path(), &rt);
        let i = a.handle("app.info", Value::Null).unwrap();
        assert_eq!(i["name"], "TRM-Craft");
        assert_eq!(i["platform"], "linux");
        assert_eq!(a.handle("gibt.es.nicht", Value::Null).unwrap_err().code, ErrorCode::UnknownCommand);
        let e = a.handle("popup.close", Value::Null).unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal);
        assert!(e.error.contains("Programmfenster"));
    }

    #[test]
    fn servers_list_is_empty_without_file_and_reads_the_electron_format() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let dd = d.path().join("data");
        std::fs::create_dir_all(&dd).unwrap();
        let a = app(d.path(), &rt);
        assert_eq!(a.handle("servers.list", Value::Null).unwrap(), json!([]));
        drop(a);
        let a0 = app(d.path(), &rt);
        std::fs::write(a0.dirs.data.join("servers.json"), "{\"servers\":[{\"id\":\"a1\",\"name\":\"Test\",\"loader\":\"paper\",\"mcVersion\":\"1.21.4\",\"dir\":\"x\",\"port\":25565,\"ramMb\":2048,\"javaMajor\":21,\"launch\":{\"type\":\"jar\",\"jar\":\"server.jar\"},\"createdAt\":\"2026-01-01T00:00:00Z\"}]}").unwrap();
        let a = app(d.path(), &rt);
        let l = a.handle("servers.list", Value::Null).unwrap();
        assert_eq!(l.as_array().map(Vec::len), Some(1));
        assert_eq!(l[0]["name"], "Test");
        assert_eq!(l[0]["status"], "stopped");
    }

    #[test]
    fn memory_is_plausible() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let m = app(d.path(), &rt).handle("system.memory", Value::Null).unwrap();
        assert!(m["totalMb"].as_u64().unwrap() > 100);
    }

    /// Nach einem harten Ausschalten bleibt die Sperre liegen, und die Nummer gehört vielleicht längst einem anderen Programm.
    #[test]
    fn a_reused_process_number_does_not_lock_the_data() {
        let d = tempfile::tempdir().unwrap();
        let own = Os::current();
        let host = sysinfo::System::host_name().unwrap_or_else(|| "pc".into());
        let other = if cfg!(windows) { 4 } else { 1 };
        std::mem::forget(DataLock::acquire(&d.path().join("trm-craft.lock"), own, &host, other, now_ms()).unwrap());
        assert!(lock_data(d.path(), own).is_ok());

        assert!(same_app(std::process::id()));
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        let mut c = c.arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
        // Beendet, aber noch nicht abgeholt.
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!same_app(c.id()));
        c.wait().unwrap();
    }
}
