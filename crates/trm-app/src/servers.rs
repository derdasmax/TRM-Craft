//! Server anlegen, starten, stoppen, löschen. Die Befehle heißen und verhalten sich wie in der Electron-Version.

use crate::http::{verify_file, Algo, Http, HttpFetch};
use crate::{javamgr, properties, trash};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use trm_core::crash::{self, CrashReport};
use trm_core::logparse::parse_list_output;
use trm_core::process::{Event, LaunchSpec, Priority, ProcessError, ServerProcess, Status};
use trm_core::records::{Launch, RecordError, ServerFile, ServerRecord};
use trm_core::{ping, rcon};
use trm_loaders::{mojang, paper, LoaderError};
use trm_platform::{AppDirs, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

const LOG_LIMIT: usize = 2000;
/// Software, die diese Version schon anlegen kann. Der Rest kommt schrittweise (siehe docs/PROGRESS-RUST.md).
const CREATABLE: [&str; 3] = ["vanilla", "paper", "folia"];
const PROXIES: [&str; 3] = ["velocity", "waterfall", "bungeecord"];
const RESTART_WINDOW: Duration = Duration::from_secs(600);
const MAX_RESTARTS: u32 = 5;
/// So lange nach einem Join/Leave im Log wird nicht abgeglichen, sonst überschreibt eine ältere Antwort die frische Änderung.
const PLAYER_SETTLE: Duration = Duration::from_millis(2500);
/// Den lokalen RCON-Zugang verwaltet TRM-Craft; er erscheint weder in der Oberfläche noch in der Fernsteuerung.
fn is_rcon_key(k: &str) -> bool {
    k == "enable-rcon" || k == "broadcast-rcon-to-ops" || k.starts_with("rcon.")
}

pub struct Options {
    pub emit: Emit,
    pub rt: Handle,
    pub http: Arc<dyn Http>,
    /// Nur für Tests: statt der verwalteten Java-Laufzeit dieses Programm starten.
    pub java_override: Option<PathBuf>,
    /// Nur für Tests: feste Wartezeit vor dem automatischen Neustart (sonst 5 s, 10 s, 20 s …).
    pub restart_delay: Option<Duration>,
}

#[derive(Default)]
struct RtState {
    restarts: u32,
    window_start: Option<Instant>,
    /// Zählt bei jedem Start, Stopp und Löschen hoch. Ein geplanter Neustart gilt nur, wenn sich seitdem nichts geändert hat.
    generation: u64,
    last_crash: Option<CrashReport>,
    rcon: Option<(u16, String)>,
    rcon_fails: u32,
    /// Bedrock hat kein RCON: Bis dahin gehört die nächste `list`-Antwort in der Konsole der App.
    list_wait: Option<(Instant, bool)>,
}

struct Runtime {
    proc: ServerProcess,
    logs: Mutex<VecDeque<String>>,
    st: Mutex<RtState>,
}

impl Runtime {
    fn push_log(&self, line: &str) {
        let mut q = lock(&self.logs);
        q.push_back(line.to_string());
        while q.len() > LOG_LIMIT {
            q.pop_front();
        }
    }

    /// Verwirft einen geplanten automatischen Neustart.
    fn cancel_restart(&self) {
        lock(&self.st).generation += 1;
    }
}

pub struct Servers {
    dirs: AppDirs,
    o: Options,
    file: Mutex<ServerFile>,
    runtimes: Mutex<HashMap<String, Arc<Runtime>>>,
    /// Zwei Server dürfen dieselbe Java-Version nicht gleichzeitig installieren.
    java_lock: Mutex<()>,
    shutting_down: AtomicBool,
    /// RCON-Port suchen und belegen in einem Schritt: Gleichzeitig startende Server bekommen nie denselben.
    rcon_lock: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
fn err(code: ErrorCode, m: impl Into<String>) -> ApiError {
    ApiError::new(code, m)
}
fn bad(m: impl Into<String>) -> ApiError {
    err(ErrorCode::InvalidArgs, m)
}
fn internal(m: impl std::fmt::Display) -> ApiError {
    err(ErrorCode::Internal, m.to_string())
}
fn loader_err(e: LoaderError) -> ApiError {
    err(ErrorCode::Network, e.to_string())
}
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s: String = s.trim_end_matches('-').chars().take(28).collect();
    if s.is_empty() {
        "server".into()
    } else {
        s.trim_end_matches('-').to_string()
    }
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if getrandom::fill(&mut b).is_err() {
        b = now_ms().to_le_bytes().to_vec();
    }
    hex::encode(b)
}

fn safe_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

fn tcp_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok()
}

fn status_name(s: Status) -> &'static str {
    match s {
        Status::Stopped => "stopped",
        Status::Starting => "starting",
        Status::Running => "running",
        Status::Stopping => "stopping",
        Status::Crashed => "crashed",
    }
}

fn extra_u32(r: &ServerRecord, k: &str) -> Option<u32> {
    r.extra.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())
}

/// Aikars Flags (https://docs.papermc.io/paper/aikars-flags), gleiche Werte wie die Electron-Version.
pub fn aikar_flags(ram_mb: u32) -> Vec<String> {
    let big = ram_mb >= 12 * 1024;
    let mut v: Vec<String> = [
        "-XX:+UseG1GC",
        "-XX:+ParallelRefProcEnabled",
        "-XX:MaxGCPauseMillis=200",
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:+DisableExplicitGC",
        "-XX:+AlwaysPreTouch",
    ]
    .map(String::from)
    .to_vec();
    v.push(format!("-XX:G1NewSizePercent={}", if big { 40 } else { 30 }));
    v.push(format!("-XX:G1MaxNewSizePercent={}", if big { 50 } else { 40 }));
    v.push(format!("-XX:G1HeapRegionSize={}", if big { "16M" } else { "8M" }));
    v.push(format!("-XX:G1ReservePercent={}", if big { 15 } else { 20 }));
    v.push("-XX:G1HeapWastePercent=5".into());
    v.push("-XX:G1MixedGCCountTarget=4".into());
    v.push(format!("-XX:InitiatingHeapOccupancyPercent={}", if big { 20 } else { 15 }));
    v.extend(
        [
            "-XX:G1MixedGCLiveThresholdPercent=90",
            "-XX:G1RSetUpdatingPauseTimePercent=5",
            "-XX:SurvivorRatio=32",
            "-XX:+PerfDisableSharedMem",
            "-XX:MaxTenuringThreshold=1",
            "-Dusing.aikars.flags=https://mcflags.emc.gs",
            "-Daikars.new.flags=true",
        ]
        .map(String::from),
    );
    v
}

pub fn jvm_args(r: &ServerRecord, os: Os) -> Result<Vec<String>, ApiError> {
    let mut a = vec![format!("-Xms{}M", r.ram_mb), format!("-Xmx{}M", r.ram_mb)];
    if let Some(c) = r.extra.get("limits").and_then(|l| l.get("cores")).and_then(Value::as_u64) {
        a.push(format!("-XX:ActiveProcessorCount={c}"));
    }
    if r.extra.get("jvmPreset").and_then(Value::as_str).unwrap_or("aikar") == "aikar" {
        a.extend(aikar_flags(r.ram_mb));
    }
    match &r.launch {
        // Proxys kennen `nogui` nicht.
        Launch::Jar { jar } if PROXIES.contains(&r.loader.as_str()) => a.extend(["-jar".to_string(), jar.clone()]),
        Launch::Jar { jar } => a.extend(["-jar".to_string(), jar.clone(), "nogui".to_string()]),
        Launch::Args { args_file } => {
            let p = if os == Os::Windows { "win" } else { "unix" };
            a.extend([format!("@{}", args_file.replace("{platform}", p)), "nogui".to_string()]);
        }
        Launch::Exe { .. } => return Err(internal("Ein natives Programm hat keine JVM-Argumente.")),
    }
    Ok(a)
}

impl Servers {
    pub fn new(dirs: AppDirs, o: Options) -> Result<Servers, ApiError> {
        let path = dirs.data.join("servers.json");
        let keep_copy = || {
            fs::copy(&path, dirs.data.join(format!("servers.json.kaputt-{}", now_ms())))
                .map_err(|e| internal(format!("servers.json ist beschädigt und ließ sich nicht sichern: {e}")))
        };
        let file = match ServerFile::read(&path) {
            Ok(f) => f,
            // Nicht lesbar (z. B. gesperrt oder keine Rechte): Mit leerer Liste weiterzumachen würde beim nächsten Speichern alle Server löschen.
            Err(RecordError::Io(e)) => return Err(internal(format!("servers.json konnte nicht gelesen werden: {e}"))),
            Err(_) => {
                keep_copy()?;
                let text = fs::read_to_string(&path).map_err(internal)?;
                ServerFile::parse_lenient(&text).map(|(f, _)| f).unwrap_or_default()
            }
        };
        Ok(Servers {
            dirs,
            o,
            file: Mutex::new(file),
            runtimes: Mutex::new(HashMap::new()),
            java_lock: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            rcon_lock: Mutex::new(()),
        })
    }

    fn save(&self, f: &ServerFile) -> Result<(), ApiError> {
        f.write(&self.dirs.data.join("servers.json"))
            .map_err(|e| internal(format!("servers.json konnte nicht gespeichert werden: {e}")))
    }

    fn emit(&self, event: &str, payload: Value) {
        (self.o.emit)(event, payload);
    }

    fn record(&self, id: &str) -> Result<ServerRecord, ApiError> {
        lock(&self.file)
            .servers
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| err(ErrorCode::NotFound, "Diesen Server gibt es nicht."))
    }

    fn server_dir(&self, id: &str) -> PathBuf {
        self.dirs.servers().join(id)
    }

    fn runtime(self: &Arc<Self>, id: &str) -> Arc<Runtime> {
        let mut m = lock(&self.runtimes);
        if let Some(r) = m.get(id) {
            return r.clone();
        }
        let rt = Arc::new(Runtime {
            proc: ServerProcess::new(),
            logs: Mutex::new(VecDeque::new()),
            st: Mutex::new(RtState::default()),
        });
        m.insert(id.to_string(), rt.clone());
        // Ereignisse des Prozesses an die Oberfläche weiterreichen.
        let (me, id, r) = (self.clone(), id.to_string(), rt.clone());
        let mut rx = rt.proc.subscribe();
        self.o.rt.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(Event::Line(l)) => {
                        if !me.is_own_query(&r, &l) {
                            me.log(&id, &r, &l);
                        }
                    }
                    Ok(Event::Exit(e)) => {
                        if e.crashed {
                            me.on_crash(&id, &r, e.code);
                        }
                        me.push_status(&id);
                    }
                    // Auch nach verpassten Ereignissen muss die Oberfläche den aktuellen Stand bekommen.
                    Ok(_) | Err(RecvError::Lagged(_)) => me.push_status(&id),
                    Err(RecvError::Closed) => break,
                }
            }
        });
        rt
    }

    fn log(&self, id: &str, rt: &Runtime, line: &str) {
        rt.push_log(line);
        self.emit("servers.log", json!({ "id": id, "line": line }));
    }

    fn push_status(&self, id: &str) {
        if let Some(v) = self.view(id) {
            self.emit("servers.status", v);
        }
    }

    /// Die Abfragen von TRM-Craft (RCON-Verbindungen, `list` bei Bedrock) sollen die Konsole nicht zumüllen.
    fn is_own_query(&self, rt: &Runtime, line: &str) -> bool {
        let low = line.to_ascii_lowercase();
        if ["rcon client", "rcon listener", "rcon connection from", "thread rcon"]
            .iter()
            .any(|p| low.contains(p))
        {
            return true;
        }
        let mut st = lock(&rt.st);
        let Some((until, header)) = st.list_wait else { return false };
        if Instant::now() >= until {
            st.list_wait = None;
            return false;
        }
        let names = if header {
            // Bedrock schreibt die Namen in die Zeile nach der Überschrift.
            let text = line.rsplit_once(']').map_or(line, |(_, t)| t);
            text.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
        } else {
            match parse_list_output(line) {
                None => return false,
                Some(l) if l.names.is_empty() && l.online > 0 => {
                    st.list_wait = Some((until, true));
                    return true;
                }
                Some(l) => l.names,
            }
        };
        st.list_wait = None;
        drop(st);
        if rt.proc.status() == Status::Running {
            rt.proc.set_players(&names);
        }
        true
    }

    /// Absturz erklären und, wenn gewünscht und sinnvoll, nach einer Wartezeit neu starten.
    fn on_crash(self: &Arc<Self>, id: &str, rt: &Arc<Runtime>, code: Option<i32>) {
        let c = code.map_or_else(|| "?".to_string(), |c| c.to_string());
        self.log(id, rt, &format!("[TRM-Craft] Der Server wurde beendet (Code {c})."));
        let lines: Vec<String> = lock(&rt.logs).iter().cloned().collect();
        let report = crash::analyze(&lines, code);
        let pointless = report.as_ref().is_some_and(|r| crash::restart_is_pointless(&r.kind));
        lock(&rt.st).last_crash = report;
        let wanted = self.record(id).is_ok_and(|r| r.auto_restart);
        if !wanted || pointless || self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let plan = {
            let mut st = lock(&rt.st);
            if st.window_start.is_none_or(|t| t.elapsed() > RESTART_WINDOW) {
                st.restarts = 0;
                st.window_start = Some(Instant::now());
            }
            if st.restarts >= MAX_RESTARTS {
                None
            } else {
                let delay = self
                    .o
                    .restart_delay
                    .unwrap_or_else(|| Duration::from_secs((5 * 2u64.pow(st.restarts)).min(60)));
                st.restarts += 1;
                Some((delay, st.restarts, st.generation))
            }
        };
        let Some((delay, n, generation)) = plan else {
            self.log(id, rt, "[TRM-Craft] Zu viele Abstürze, automatischer Neustart wird deaktiviert.");
            return;
        };
        self.log(
            id,
            rt,
            &format!(
                "[TRM-Craft] Server abgestürzt, Neustart in {} s (Versuch {n}/{MAX_RESTARTS}).",
                delay.as_secs()
            ),
        );
        let (me, id, rt) = (self.clone(), id.to_string(), rt.clone());
        self.o.rt.spawn(async move {
            tokio::time::sleep(delay).await;
            if lock(&rt.st).generation == generation && !me.shutting_down.load(Ordering::SeqCst) {
                me.start_in_background(id, "Automatischer Neustart fehlgeschlagen").await;
            }
        });
    }

    async fn start_in_background(self: &Arc<Self>, id: String, failure: &str) {
        let (me, i) = (self.clone(), id.clone());
        let result = tokio::task::spawn_blocking(move || me.start(&i)).await;
        if let Ok(Err(e)) = result {
            let rt = self.runtime(&id);
            self.log(&id, &rt, &format!("[TRM-Craft] {failure}: {}", e.error));
        }
    }

    pub fn view(&self, id: &str) -> Option<Value> {
        let rec = self.record(id).ok()?;
        let mut v = serde_json::to_value(&rec).ok()?;
        let rt = lock(&self.runtimes).get(id).cloned();
        let (status, players, started) = match &rt {
            Some(r) => (
                r.proc.status(),
                r.proc.players(),
                r.proc.uptime().map(|u| now_ms().saturating_sub(u.as_millis() as u64)),
            ),
            None => (Status::Stopped, vec![], None),
        };
        let (restarts, crash) = rt.map_or((0, None), |r| {
            let st = lock(&r.st);
            (st.restarts, st.last_crash.clone())
        });
        let o = v.as_object_mut()?;
        o.insert("status".into(), status_name(status).into());
        o.insert("players".into(), json!(players));
        o.insert("startedAt".into(), json!(started));
        o.insert("restarts".into(), json!(restarts));
        o.insert("sleeping".into(), json!(false));
        if let Some(c) = crash {
            o.insert("lastCrash".into(), json!(c));
        }
        Some(v)
    }

    pub fn list(&self) -> Vec<Value> {
        let ids: Vec<String> = lock(&self.file).servers.iter().map(|r| r.id.clone()).collect();
        ids.iter().filter_map(|i| self.view(i)).collect()
    }

    /// Verarbeitet die Server-Befehle. `None`, wenn der Befehl nicht hierher gehört.
    pub fn handle(self: &Arc<Self>, command: &str, args: Value) -> Option<Result<Value, ApiError>> {
        let id_arg = |a: &Value| a.as_str().map(str::to_string).ok_or_else(|| bad("Erwartet eine Server-ID."));
        Some(match command {
            "servers.list" => Ok(Value::Array(self.list())),
            "versions.list" => self.versions(&args),
            "java.list" => Ok(json!(javamgr::list(&self.dirs.java(), self.dirs.os)
                .into_iter()
                .map(|(m, p)| json!({"major": m, "path": p.to_string_lossy()}))
                .collect::<Vec<_>>())),
            "servers.create" => self.create(&args),
            "servers.start" => id_arg(&args).and_then(|i| self.start(&i)).map(|()| Value::Null),
            "servers.stop" => id_arg(&args).and_then(|i| self.stop(&i)).map(|()| Value::Null),
            "servers.kill" => id_arg(&args).and_then(|i| self.kill(&i)).map(|()| Value::Null),
            "servers.restart" => id_arg(&args)
                .and_then(|i| self.stop(&i).and_then(|()| self.start(&i)))
                .map(|()| Value::Null),
            "servers.delete" => id_arg(&args).and_then(|i| self.delete(&i)).map(|()| Value::Null),
            "servers.command" => self.command(&args).map(|()| Value::Null),
            "servers.logs" => id_arg(&args).and_then(|i| self.record(&i)).map(|r| {
                let rt = lock(&self.runtimes).get(&r.id).cloned();
                json!(rt.map(|r| lock(&r.logs).iter().cloned().collect::<Vec<_>>()).unwrap_or_default())
            }),
            "servers.properties.get" => id_arg(&args).and_then(|i| self.props_get(&i)),
            "servers.properties.set" => self.props_set(&args).map(|()| Value::Null),
            "servers.update" => self.update(&args),
            _ => return None,
        })
    }

    fn versions(&self, args: &Value) -> Result<Value, ApiError> {
        let loader = args.as_str().ok_or_else(|| bad("Erwartet den Namen der Server-Software."))?;
        let f = HttpFetch(self.o.http.as_ref());
        let list = match loader {
            "vanilla" => {
                let m = mojang::parse_manifest(&self.o.http.get_text(mojang::MANIFEST_URL).map_err(|e| err(ErrorCode::Network, e))?)
                    .map_err(loader_err)?;
                mojang::list_from_manifest(&m, false)
            }
            "paper" | "folia" => paper::list_versions(loader, &f).map_err(loader_err)?,
            other => {
                return Err(err(
                    ErrorCode::Internal,
                    format!("Versionsliste für „{other}“ ist in der Rust-Version noch nicht umgesetzt."),
                ))
            }
        };
        serde_json::to_value(list).map_err(internal)
    }

    fn used_ports(&self) -> Vec<u16> {
        lock(&self.file).servers.iter().map(|r| r.port).collect()
    }

    fn progress(&self, token: &str, label: &str, percent: Option<f64>) {
        self.emit("servers.progress", json!({ "token": token, "label": label, "percent": percent }));
    }

    fn create(self: &Arc<Self>, args: &Value) -> Result<Value, ApiError> {
        let token = args.get("token").and_then(Value::as_str).unwrap_or("").to_string();
        let i = args.get("input").ok_or_else(|| bad("Es fehlen die Angaben zum Server."))?;
        let name = i.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let n = name.chars().count();
        if n == 0 || n > 40 {
            return Err(bad("Der Name muss 1 bis 40 Zeichen haben."));
        }
        if i.get("acceptEula") != Some(&Value::Bool(true)) {
            return Err(bad("Die Minecraft-EULA muss aktiv akzeptiert werden."));
        }
        let loader = i.get("loader").and_then(Value::as_str).unwrap_or("");
        if !CREATABLE.contains(&loader) {
            return Err(err(
                ErrorCode::Internal,
                format!("„{loader}“ kann die Rust-Version noch nicht anlegen. Möglich sind: Vanilla, Paper, Folia."),
            ));
        }
        let version = i.get("mcVersion").and_then(Value::as_str).unwrap_or("");
        if !safe_version(version) {
            return Err(bad("Ungültige Minecraft-Version."));
        }
        let ram = i
            .get("ramMb")
            .and_then(Value::as_u64)
            .filter(|r| (512..=131_072).contains(r))
            .ok_or_else(|| bad("RAM muss zwischen 512 MB und 128 GB liegen."))? as u32;
        let wanted_port = match i.get("port") {
            None | Some(Value::Null) => None,
            Some(p) => Some(
                p.as_u64()
                    .filter(|p| (1024..=65535).contains(p))
                    .ok_or_else(|| bad("Der Port muss zwischen 1024 und 65535 liegen."))? as u16,
            ),
        };
        if i.get("worldZip").is_some_and(|w| !w.is_null()) {
            return Err(err(
                ErrorCode::Internal,
                "Welt-Import beim Erstellen ist in der Rust-Version noch nicht umgesetzt.",
            ));
        }
        if i.get("crossplay") == Some(&Value::Bool(true)) {
            return Err(err(
                ErrorCode::Internal,
                "Crossplay (Geyser) ist in der Rust-Version noch nicht umgesetzt.",
            ));
        }
        let used = self.used_ports();
        let port = match wanted_port {
            Some(p) => {
                if let Some(o) = lock(&self.file).servers.iter().find(|r| r.port == p) {
                    return Err(err(
                        ErrorCode::Conflict,
                        format!("Port {p} ist bereits dem Server „{}“ zugewiesen.", o.name),
                    ));
                }
                if !tcp_free(p) {
                    return Err(err(ErrorCode::Conflict, format!("Port {p} ist auf diesem PC bereits belegt.")));
                }
                p
            }
            None => (25565..25665u16)
                .find(|p| !used.contains(p) && tcp_free(*p))
                .ok_or_else(|| err(ErrorCode::Conflict, "Es wurde kein freier Port gefunden."))?,
        };

        let id = format!("{}-{}", slug(name), random_hex(2));
        let dir = self.server_dir(&id);
        fs::create_dir_all(&dir).map_err(internal)?;
        let built = self.build(&token, &id, &dir, loader, version, ram, port, i, name);
        match built {
            Ok(rec) => {
                let v = serde_json::to_value(&rec).map_err(internal)?;
                {
                    let mut f = lock(&self.file);
                    f.servers.push(rec);
                    if let Err(e) = self.save(&f) {
                        f.servers.pop();
                        drop(f);
                        let _ = fs::remove_dir_all(&dir);
                        return Err(e);
                    }
                }
                self.progress(&token, "Fertig", Some(100.0));
                if let Some(view) = self.view(&id) {
                    self.emit("servers.status", view);
                }
                Ok(v)
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        &self,
        token: &str,
        id: &str,
        dir: &Path,
        loader: &str,
        version: &str,
        ram: u32,
        port: u16,
        i: &Value,
        name: &str,
    ) -> Result<ServerRecord, ApiError> {
        let http = self.o.http.as_ref();
        self.progress(token, "Version wird gesucht …", None);
        // Java-Version und Prüfsumme der Mojang-Datei kommen immer von Mojang (auch für Paper).
        let fetch = HttpFetch(http);
        let vanilla = mojang::resolve_vanilla(version, &fetch).map_err(loader_err)?;
        let jar = dir.join("server.jar");
        let (build, algo, sum, url) = if loader == "vanilla" {
            (None, Algo::Sha1, vanilla.sha1.clone(), vanilla.url.clone())
        } else {
            let b = paper::resolve_build(loader, version, &fetch).map_err(loader_err)?;
            (Some(b.build), Algo::Sha256, b.sha256, b.url)
        };
        if self.o.java_override.is_none() {
            let mut p = |l: &str, pc: Option<f64>| self.progress(token, l, pc);
            let _one = lock(&self.java_lock);
            javamgr::ensure(&self.dirs.java(), &self.dirs.cache, self.dirs.os, vanilla.java_major, http, &mut p)
                .map_err(|e| err(ErrorCode::Network, format!("Java konnte nicht bereitgestellt werden: {e}")))?;
        }
        self.progress(token, "Server-Software wird geladen …", Some(0.0));
        let mut last = -1i64;
        http.download(&url, &jar, &mut |d, t| {
            if let Some(t) = t.filter(|t| *t > 0) {
                let pc = (d as f64 / t as f64 * 100.0).floor() as i64;
                if pc != last {
                    last = pc;
                    self.progress(token, "Server-Software wird geladen …", Some(pc as f64));
                }
            }
        })
        .map_err(|e| err(ErrorCode::Network, e))?;
        verify_file(&jar, algo, &sum).map_err(|e| err(ErrorCode::ChecksumMismatch, e))?;

        let accepted = chrono_now();
        fs::write(
            dir.join("eula.txt"),
            format!("# Vom Nutzer in TRM-Craft akzeptiert am {accepted}\n# https://aka.ms/MinecraftEULA\neula=true\n"),
        )
        .map_err(internal)?;
        let mut props = vec![("server-port".to_string(), port.to_string())];
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        let txt = |k: &str| i.get(k).and_then(Value::as_str).map(one_line);
        let too_long = |k: &str, max: usize| i.get(k).and_then(Value::as_str).is_some_and(|s| s.chars().count() > max);
        if too_long("motd", 200) || too_long("seed", 100) {
            return Err(bad("Die Beschreibung (200 Zeichen) oder der Seed (100 Zeichen) ist zu lang."));
        }
        if let Some(m) = txt("motd") {
            props.push(("motd".into(), m));
        }
        if let Some(s) = txt("seed") {
            props.push(("level-seed".into(), s));
        }
        let choices: [(&str, &[&str]); 2] = [
            ("gamemode", &["survival", "creative", "adventure"]),
            ("difficulty", &["peaceful", "easy", "normal", "hard"]),
        ];
        for (k, allowed) in choices {
            if let Some(v) = i.get(k).and_then(Value::as_str) {
                if !allowed.contains(&v) {
                    return Err(bad(format!("Ungültiger Wert für {k}.")));
                }
                props.push((k.into(), v.into()));
            }
        }
        if let Some(m) = i.get("maxPlayers").and_then(Value::as_u64).filter(|m| (1..=1000).contains(m)) {
            props.push(("max-players".into(), m.to_string()));
        }
        fs::write(dir.join("server.properties"), properties::update("", &props).map_err(bad)?).map_err(internal)?;

        let mut extra = Map::new();
        extra.insert("jvmPreset".into(), "aikar".into());
        extra.insert("javaMajor".into(), vanilla.java_major.into());
        extra.insert("crossplay".into(), false.into());
        extra.insert("backup".into(), json!({ "keep": 10 }));
        extra.insert("notify".into(), json!({ "desktop": true, "discord": false, "joins": false }));
        extra.insert("limits".into(), json!({ "priority": "normal" }));
        extra.insert("eulaAcceptedAt".into(), accepted.clone().into());
        extra.insert("createdAt".into(), accepted.into());
        if let Some(b) = build {
            extra.insert("build".into(), b.into());
        }
        let rec = ServerRecord {
            id: id.to_string(),
            name: name.to_string(),
            edition: "java".into(),
            loader: loader.to_string(),
            mc_version: version.to_string(),
            port,
            ram_mb: ram,
            launch: Launch::Jar { jar: "server.jar".into() },
            smart_start: Default::default(),
            auto_restart: true,
            autostart: false,
            extra,
        };
        rec.validate().map_err(|e| bad(e.to_string()))?;
        Ok(rec)
    }

    fn java_for(&self, r: &ServerRecord) -> Result<PathBuf, ApiError> {
        if let Some(j) = &self.o.java_override {
            return Ok(j.clone());
        }
        let major = extra_u32(r, "javaMajor").unwrap_or_else(|| trm_java::fallback_major(&r.mc_version));
        let mut p = |l: &str, pc: Option<f64>| self.progress(&format!("start-{}", r.id), l, pc);
        let _one = lock(&self.java_lock);
        javamgr::ensure(
            &self.dirs.java(),
            &self.dirs.cache,
            self.dirs.os,
            major,
            self.o.http.as_ref(),
            &mut p,
        )
        .map_err(|e| err(ErrorCode::Network, format!("Java konnte nicht bereitgestellt werden: {e}")))
    }

    fn start(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        let rec = self.record(id)?;
        let rt = self.runtime(id);
        // Läuft er schon, ist der Wunsch erfüllt (wie in der Electron-Version, z. B. bei einem Doppelklick).
        if matches!(rt.proc.status(), Status::Starting | Status::Running | Status::Stopping) {
            return Ok(());
        }
        rt.cancel_restart();
        let proxy = PROXIES.contains(&rec.loader.as_str());
        if !proxy && !rec.extra.get("eulaAcceptedAt").is_some_and(Value::is_string) {
            return Err(err(ErrorCode::Conflict, "Die Minecraft-EULA wurde nicht akzeptiert."));
        }
        if !tcp_free(rec.port) {
            return Err(err(
                ErrorCode::Conflict,
                format!(
                    "Port {} ist auf diesem PC bereits belegt. Beende das andere Programm oder ändere den Port des Servers.",
                    rec.port
                ),
            ));
        }
        let dir = self.server_dir(id);
        let spec = match &rec.launch {
            Launch::Exe { exe } => LaunchSpec {
                command: dir.join(exe),
                args: vec![],
                cwd: dir.clone(),
                env: vec![],
                priority: priority(&rec),
            },
            _ => LaunchSpec {
                command: self.java_for(&rec)?,
                args: jvm_args(&rec, self.dirs.os)?,
                cwd: dir.clone(),
                env: vec![],
                priority: priority(&rec),
            },
        };
        if let Launch::Jar { jar } = &rec.launch {
            if self.o.java_override.is_none() && !dir.join(jar).is_file() {
                return Err(err(
                    ErrorCode::NotFound,
                    format!("Die Server-Datei „{jar}“ fehlt im Ordner des Servers."),
                ));
            }
        }
        // Während Java geladen wurde, kann sich etwas geändert haben (App wird beendet, Server gelöscht).
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err(err(ErrorCode::Conflict, "TRM-Craft wird gerade beendet."));
        }
        self.record(id)?;
        {
            let _one = lock(&self.rcon_lock);
            let access = if !proxy && rec.edition == "java" {
                self.enable_rcon(&rec, &dir)
            } else {
                None
            };
            lock(&rt.st).rcon = access;
        }
        {
            let mut st = lock(&rt.st);
            st.last_crash = None;
            st.rcon_fails = 0;
            st.list_wait = None;
        }
        lock(&rt.logs).clear();
        match self.o.rt.block_on(rt.proc.start(spec)) {
            Ok(()) | Err(ProcessError::AlreadyRunning) => Ok(()),
            Err(e) => Err(internal(e)),
        }
    }

    /// Schaltet RCON nur für diese App ein (bei jedem Start neues Zufallspasswort). Darüber fragt sie die echten Spieler ab.
    /// Klappt das nicht, läuft der Server trotzdem; der Abgleich nutzt dann Log und Ping.
    fn enable_rcon(&self, rec: &ServerRecord, dir: &Path) -> Option<(u16, String)> {
        let mut used = self.used_ports();
        used.extend(
            lock(&self.runtimes)
                .values()
                .filter_map(|r| lock(&r.st).rcon.as_ref().map(|(p, _)| *p)),
        );
        used.retain(|p| *p != 0);
        let port = (25575..25775u16).find(|p| *p != rec.port && !used.contains(p) && tcp_free(*p))?;
        let mut secret = [0u8; 24];
        // Ohne sicheren Zufall lieber kein RCON als ein erratbares Passwort.
        getrandom::fill(&mut secret).ok()?;
        let password = hex::encode(secret);
        let file = dir.join("server.properties");
        let text = match fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => return None,
        };
        let kv = [
            ("enable-rcon", "true".to_string()),
            ("rcon.port", port.to_string()),
            ("rcon.password", password.clone()),
            ("broadcast-rcon-to-ops", "false".to_string()),
        ]
        .map(|(k, v)| (k.to_string(), v));
        fs::write(&file, properties::update(&text, &kv).ok()?).ok()?;
        Some((port, password))
    }

    /// Gleicht die Spielerlisten mit dem echten Stand ab (Java: RCON `list`, sonst Ping; Bedrock: `list` in der Konsole).
    pub async fn reconcile(self: &Arc<Self>) {
        let all: Vec<(String, Arc<Runtime>)> = lock(&self.runtimes).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let jobs: Vec<_> = all
            .into_iter()
            .filter(|(_, rt)| settled(rt))
            .filter_map(|(id, rt)| self.record(&id).ok().map(|r| (r, rt)))
            .map(|(rec, rt)| tokio::spawn(async move { reconcile_one(&rec, &rt).await }))
            .collect();
        for j in jobs {
            let _ = j.await;
        }
    }

    /// Regelmäßiger Abgleich; endet beim Beenden der App.
    pub fn start_monitoring(self: &Arc<Self>) {
        let me = self.clone();
        self.o.rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                if me.shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                me.reconcile().await;
            }
        });
    }

    /// Startet nach dem Öffnen der App alles mit „Autostart“ und was für die Fortsetzung vorgemerkt war.
    pub fn resume(self: &Arc<Self>) -> Result<(), ApiError> {
        let ids: Vec<String> = {
            let mut f = lock(&self.file);
            let ids = f
                .servers
                .iter()
                .filter(|r| r.autostart || f.resume.contains(&r.id))
                .map(|r| r.id.clone())
                .collect();
            if !f.resume.is_empty() {
                f.resume.clear();
                self.save(&f)?;
            }
            ids
        };
        let me = self.clone();
        self.o.rt.spawn(async move {
            for id in ids {
                me.start_in_background(id, "Autostart fehlgeschlagen").await;
            }
        });
        Ok(())
    }

    pub fn active_count(&self) -> usize {
        lock(&self.runtimes)
            .values()
            .filter(|r| !matches!(r.proc.status(), Status::Stopped | Status::Crashed))
            .count()
    }

    fn stop(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        self.record(id)?;
        let rt = self.runtime(id);
        rt.cancel_restart();
        self.o.rt.block_on(rt.proc.stop(Duration::from_secs(60)));
        Ok(())
    }

    fn kill(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        self.record(id)?;
        let rt = self.runtime(id);
        rt.cancel_restart();
        self.o.rt.block_on(rt.proc.kill());
        Ok(())
    }

    fn command(self: &Arc<Self>, args: &Value) -> Result<(), ApiError> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Erwartet eine Server-ID."))?;
        let c = args
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Erwartet einen Befehl."))?;
        self.record(id)?;
        let rt = self.runtime(id);
        self.o.rt.block_on(rt.proc.send(c)).map_err(|e| match e {
            ProcessError::NotRunning => err(ErrorCode::Conflict, "Der Server läuft nicht."),
            ProcessError::InvalidCommand => bad("Ungültiger Befehl."),
            other => internal(other),
        })
    }

    /// Löschen verschiebt den Ordner in den Papierkorb der App, er wird nie sofort gelöscht. Nur gestoppte Server.
    fn delete(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        let rec = self.record(id)?;
        let rt = self.runtime(id);
        if !matches!(rt.proc.status(), Status::Stopped | Status::Crashed) {
            return Err(err(ErrorCode::Conflict, "Stoppe den Server, bevor du ihn löschst."));
        }
        rt.cancel_restart();
        let dir = self.server_dir(id);
        let moved = if dir.exists() {
            Some(
                trash::put(&self.dirs.trash(), &dir, &format!("Server „{}“", rec.name), &rec)
                    .map_err(|e| internal(format!("Der Ordner konnte nicht in den Papierkorb verschoben werden: {e}")))?,
            )
        } else {
            None
        };
        {
            let mut f = lock(&self.file);
            let before = f.clone();
            f.servers.retain(|r| r.id != id);
            f.resume.retain(|r| r != id);
            if let Err(e) = self.save(&f) {
                *f = before;
                if let Some(stored) = moved {
                    let _ = fs::rename(stored, &dir);
                }
                return Err(e);
            }
        }
        lock(&self.runtimes).remove(id);
        self.emit("servers.removed", json!(id));
        Ok(())
    }

    fn props_path(&self, id: &str) -> Result<PathBuf, ApiError> {
        self.record(id)?;
        Ok(self.server_dir(id).join("server.properties"))
    }

    fn props_get(&self, id: &str) -> Result<Value, ApiError> {
        let t = fs::read_to_string(self.props_path(id)?).unwrap_or_default();
        let mut all = properties::parse(&t);
        all.retain(|k, _| !is_rcon_key(k));
        serde_json::to_value(all).map_err(internal)
    }

    fn props_set(&self, args: &Value) -> Result<(), ApiError> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Erwartet eine Server-ID."))?;
        let vals = args
            .get("values")
            .and_then(Value::as_object)
            .ok_or_else(|| bad("Erwartet Werte."))?;
        let kv: Vec<(String, String)> = vals
            .iter()
            .filter(|(k, _)| !is_rcon_key(k))
            .map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string)))
            .collect();
        let path = self.props_path(id)?;
        // Erst alles prüfen, dann schreiben.
        let port = match kv.iter().find(|(k, _)| k == "server-port") {
            None => None,
            Some((_, p)) => {
                let p: u16 = p
                    .trim()
                    .parse()
                    .ok()
                    .filter(|p| *p >= 1024)
                    .ok_or_else(|| bad("Der Port muss zwischen 1024 und 65535 liegen."))?;
                self.port_unassigned(id, p)?;
                Some(p)
            }
        };
        let next = properties::update(&fs::read_to_string(&path).unwrap_or_default(), &kv).map_err(bad)?;
        fs::write(&path, next).map_err(internal)?;
        if let Some(p) = port {
            let mut f = lock(&self.file);
            if let Some(r) = f.servers.iter_mut().find(|r| r.id == id) {
                r.port = p;
            }
            self.save(&f)?;
            drop(f);
            self.push_status(id);
        }
        Ok(())
    }

    /// Fehler, wenn der Port schon einem anderen Server gehört.
    fn port_unassigned(&self, id: &str, port: u16) -> Result<(), ApiError> {
        match lock(&self.file).servers.iter().find(|r| r.id != id && r.port == port) {
            None => Ok(()),
            Some(o) => Err(err(
                ErrorCode::Conflict,
                format!("Port {port} ist bereits dem Server „{}“ zugewiesen.", o.name),
            )),
        }
    }

    fn update(&self, args: &Value) -> Result<Value, ApiError> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Erwartet eine Server-ID."))?;
        let patch = args
            .get("patch")
            .and_then(Value::as_object)
            .ok_or_else(|| bad("Erwartet Änderungen."))?;
        const ALLOWED: [&str; 10] = [
            "name",
            "ramMb",
            "jvmPreset",
            "autoRestart",
            "autostart",
            "smartStart",
            "port",
            "backup",
            "notify",
            "limits",
        ];
        if let Some(k) = patch.keys().find(|k| !ALLOWED.contains(&k.as_str())) {
            return Err(bad(format!("„{k}“ lässt sich nicht ändern.")));
        }
        let mut f = lock(&self.file);
        let idx = f
            .servers
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| err(ErrorCode::NotFound, "Diesen Server gibt es nicht."))?;
        if let Some(p) = patch.get("port").and_then(Value::as_u64) {
            if let Some(o) = f.servers.iter().find(|r| r.id != id && u64::from(r.port) == p) {
                return Err(err(
                    ErrorCode::Conflict,
                    format!("Port {p} ist bereits dem Server „{}“ zugewiesen.", o.name),
                ));
            }
        }
        let old_port = f.servers[idx].port;
        let mut v = serde_json::to_value(&f.servers[idx]).map_err(internal)?;
        let Some(o) = v.as_object_mut() else {
            return Err(internal("Datensatz ist kein Objekt."));
        };
        for (k, nv) in patch {
            // Ganze Werte ersetzen (wie die Electron-Version): Fehlt z. B. `limits.cores`, ist das Limit damit aufgehoben.
            o.insert(k.clone(), clean_option(k, nv)?);
        }
        let rec: ServerRecord = serde_json::from_value(v).map_err(|e| bad(format!("Ungültige Angaben: {e}")))?;
        rec.validate().map_err(|e| bad(e.to_string()))?;
        let new_port = rec.port;
        if new_port != old_port && PROXIES.contains(&rec.loader.as_str()) {
            return Err(bad("Der Port eines Proxys wird in dessen Konfigurationsdatei geändert."));
        }
        let before = std::mem::replace(&mut f.servers[idx], rec.clone());
        if let Err(e) = self.save(&f) {
            f.servers[idx] = before;
            return Err(e);
        }
        drop(f);
        if new_port != old_port {
            let path = self.server_dir(id).join("server.properties");
            if path.is_file() {
                let t = fs::read_to_string(&path).map_err(internal)?;
                let n = properties::update(&t, &[("server-port".into(), new_port.to_string())]).map_err(internal)?;
                fs::write(&path, n).map_err(internal)?;
            }
        }
        if let Some(view) = self.view(id) {
            self.emit("servers.status", view);
        }
        serde_json::to_value(rec).map_err(internal)
    }

    /// Beim App-Ende: alle laufenden Server gleichzeitig sauber stoppen (Welten werden gespeichert).
    /// Mit `resume` starten sie beim nächsten Öffnen wieder, z. B. nach einem Update.
    pub fn shutdown(self: &Arc<Self>, resume: bool) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let rts: Vec<(String, Arc<Runtime>)> = lock(&self.runtimes).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        if resume {
            let mut f = lock(&self.file);
            f.resume = rts
                .iter()
                .filter(|(_, r)| matches!(r.proc.status(), Status::Starting | Status::Running))
                .map(|(id, _)| id.clone())
                .collect();
            if let Err(e) = self.save(&f) {
                eprintln!("TRM-Craft: Fortsetzung konnte nicht vorgemerkt werden: {}", e.error);
            }
        }
        self.o.rt.block_on(async {
            let stops: Vec<_> = rts
                .into_iter()
                .map(|(_, r)| {
                    r.cancel_restart();
                    tokio::spawn(async move { r.proc.stop(Duration::from_secs(60)).await })
                })
                .collect();
            for s in stops {
                let _ = s.await;
            }
        });
    }
}

fn priority(r: &ServerRecord) -> Priority {
    match r.extra.get("limits").and_then(|l| l.get("priority")).and_then(Value::as_str) {
        Some("low") => Priority::Low,
        Some("high") => Priority::High,
        _ => Priority::Normal,
    }
}

fn settled(rt: &Runtime) -> bool {
    rt.proc.status() == Status::Running && rt.proc.since_last_player_event().is_none_or(|t| t >= PLAYER_SETTLE)
}

async fn reconcile_one(rec: &ServerRecord, rt: &Runtime) {
    let limit = Duration::from_secs(4);
    let access = lock(&rt.st).rcon.clone();
    if let Some((port, password)) = access {
        if let Ok(answer) = rcon::command(port, &password, "list", limit).await {
            lock(&rt.st).rcon_fails = 0;
            if let Some(l) = parse_list_output(&answer).filter(|_| settled(rt)) {
                rt.proc.set_players(&l.names);
            }
            return;
        }
        let fails = {
            let mut st = lock(&rt.st);
            st.rcon_fails += 1;
            st.rcon_fails
        };
        // Der Server startet gerade oder ist beschäftigt. Erst nach drei Fehlschlägen hilft der Ping bei „niemand online“.
        if fails < 3 {
            return;
        }
    } else if rec.edition == "bedrock" {
        lock(&rt.st).list_wait = Some((Instant::now() + limit, false));
        let _ = rt.proc.send("list").await;
        return;
    }
    if let Ok(p) = ping::server_list_ping("127.0.0.1", rec.port, limit).await {
        if p.online == 0 && settled(rt) {
            rt.proc.set_players(&[]);
        }
    }
}

/// Prüft und ergänzt die änderbaren Felder nach denselben Regeln wie das Zod-Schema der Electron-Version.
fn clean_option(key: &str, v: &Value) -> Result<Value, ApiError> {
    let wrong = |what: &str| bad(format!("Ungültiger Wert für {what}."));
    let int = |o: &Map<String, Value>, k: &str, min: u64, max: u64| match o.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(n) => n
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or_else(|| wrong(&format!("{key}.{k}"))),
    };
    let flag = |o: &Map<String, Value>, k: &str, default: bool| match o.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(b) => b.as_bool().ok_or_else(|| wrong(&format!("{key}.{k}"))),
    };
    let obj = || v.as_object().ok_or_else(|| wrong(key));
    Ok(match key {
        "name" => json!(v.as_str().ok_or_else(|| wrong(key))?.trim()),
        "jvmPreset" if !matches!(v.as_str(), Some("none" | "aikar")) => return Err(wrong(key)),
        "limits" => {
            let o = obj()?;
            let priority = match o.get("priority") {
                None | Some(Value::Null) => "normal",
                Some(p) => p
                    .as_str()
                    .filter(|p| ["low", "normal", "high"].contains(p))
                    .ok_or_else(|| wrong("limits.priority"))?,
            };
            match int(o, "cores", 1, 64)? {
                Some(c) => json!({ "cores": c, "priority": priority }),
                None => json!({ "priority": priority }),
            }
        }
        "smartStart" => {
            let o = obj()?;
            json!({ "enabled": flag(o, "enabled", false)?, "idleMinutes": int(o, "idleMinutes", 2, 240)?.unwrap_or(15) })
        }
        "notify" => {
            let o = obj()?;
            json!({ "desktop": flag(o, "desktop", true)?, "discord": flag(o, "discord", false)?, "joins": flag(o, "joins", false)? })
        }
        "backup" => {
            let o = obj()?;
            let keep = int(o, "keep", 1, 200)?.unwrap_or(10);
            match o.get("dir") {
                None | Some(Value::Null) => json!({ "keep": keep }),
                Some(Value::String(d)) => json!({ "dir": d, "keep": keep }),
                Some(_) => return Err(wrong("backup.dir")),
            }
        }
        _ => v.clone(),
    })
}

fn chrono_now() -> String {
    // ISO-8601 in UTC ohne zusätzliche Abhängigkeit.
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Mein Server!"), "mein-server");
        assert_eq!(slug("Käse & Brötchen"), "kase-brotchen");
        assert_eq!(slug("!!!"), "server");
        assert!(slug(&"a".repeat(100)).len() <= 28);
    }

    #[test]
    fn iso_time_is_correct() {
        let t = chrono_now();
        assert_eq!(t.len(), 20);
        assert!(t.starts_with("20") && t.ends_with('Z'), "{t}");
    }

    #[test]
    fn aikar_flags_match_the_electron_version() {
        let small = aikar_flags(4096);
        assert!(small.contains(&"-XX:G1NewSizePercent=30".to_string()) && small.contains(&"-XX:G1HeapRegionSize=8M".to_string()));
        let big = aikar_flags(16384);
        assert!(big.contains(&"-XX:G1NewSizePercent=40".to_string()) && big.contains(&"-XX:InitiatingHeapOccupancyPercent=20".to_string()));
        assert_eq!(small.len(), 20);
    }
}
