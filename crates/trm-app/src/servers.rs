//! Server anlegen, starten, stoppen, löschen. Die Befehle heißen und verhalten sich wie in der Electron-Version.

use crate::create::{new_record, write_eula, CreateInput};
use crate::http::{Http, HttpFetch};
use crate::live::Sample;
use crate::ops::Reserved;
use crate::players::Tracker;
use crate::schedule::Schedules;
use crate::{install, javamgr, orphans, phpmgr, properties, proxy, trash};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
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
use trm_core::smartstart::SleepServer;
use trm_core::{ping, rcon};
use trm_loaders::pocketmine::{self, Release};
use trm_platform::{AppDirs, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

pub type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

const LOG_LIMIT: usize = 2000;
pub(crate) const PROXIES: [&str; 3] = ["velocity", "waterfall", "bungeecord"];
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
    /// Nur für Tests: feste Zeit ohne Spieler, nach der Smart-Start den Server schlafen legt.
    pub idle_override: Option<Duration>,
    /// Länge einer Sekunde bei Vorwarnungen (Tests kürzen sie ab).
    pub second: Duration,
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

pub(crate) struct Runtime {
    pub(crate) proc: ServerProcess,
    logs: Mutex<VecDeque<String>>,
    st: Mutex<RtState>,
    pub(crate) tracker: Mutex<Tracker>,
    pub(crate) stats: Mutex<VecDeque<Sample>>,
    pub(crate) live: Mutex<Live>,
    /// Immer nur ein Backup gleichzeitig: Es schaltet das Speichern des Servers aus und wieder ein.
    pub(crate) save_lock: Mutex<()>,
    /// Ein geplantes Backup läuft oder wartet. Weitere fallen aus, sonst stauen sie sich.
    pub(crate) planned: Mutex<()>,
    pub(crate) sleeper: tokio::sync::Mutex<Option<SleepServer>>,
    pub(crate) sleeping: AtomicBool,
}

#[derive(Default)]
pub(crate) struct Live {
    pub(crate) tps: Option<f64>,
    /// Messungen in Folge mit zu niedrigen TPS.
    pub(crate) low: u32,
    pub(crate) empty_since: Option<Instant>,
    /// Spielerzahl aus der letzten Abfrage. Sie stimmt auch, wenn sich Namen nicht lesen ließen.
    pub(crate) online: u32,
    /// Plätze des laufenden Servers (`max-players`). Während des Starts bei jeder Ansicht neu gelesen, danach gemerkt.
    max_players: Option<u32>,
    /// Ein Start läuft: Der Schlaf-Wächter darf den Port jetzt nicht (wieder) belegen.
    pub(crate) starting: bool,
    /// Während des Starts kam ein Stopp, und danach (`again`) vielleicht doch wieder ein Start.
    cancelled: bool,
    again: bool,
}

impl Runtime {
    pub(crate) fn rcon_access(&self) -> Option<(u16, String)> {
        lock(&self.st).rcon.clone()
    }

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
    pub(crate) dirs: AppDirs,
    pub(crate) o: Options,
    pub(crate) file: Mutex<ServerFile>,
    pub(crate) runtimes: Mutex<HashMap<String, Arc<Runtime>>>,
    /// Server, deren Dateien gerade geändert werden (Wiederherstellen, Update, Klonen …).
    pub(crate) busy: Mutex<HashSet<String>>,
    /// Ports und IDs von Servern, die gerade entstehen und noch nicht in der Liste stehen.
    /// Wird immer vor `file` gesperrt.
    pending: Mutex<Vec<Taken>>,
    pub(crate) schedules: Mutex<Schedules>,
    pub(crate) books: Mutex<crate::statistik::Books>,
    pub(crate) pregens: Mutex<crate::pregen::Pregens>,
    /// Zwei Server dürfen dieselbe Java-Version nicht gleichzeitig installieren.
    pub(crate) java_lock: Mutex<()>,
    pub(crate) shutting_down: AtomicBool,
    /// Ob gerade ein Fenster zu sehen ist. Sonst entfallen Messungen, die nur der Anzeige dienen.
    pub watched: AtomicBool,
    /// Sind Netzwerk, Laufwerk, Akku und Temperatur gerade zu sehen? Nur dann werden sie gelesen.
    pub usage_detail: AtomicBool,
    pub usage_now: tokio::sync::Notify,
    /// RCON-Port suchen und belegen in einem Schritt: Gleichzeitig startende Server bekommen nie denselben.
    rcon_lock: Mutex<()>,
    /// Wird vor jedem Start gerufen, auch beim Autostart, Aufwecken und bei Zeitplänen.
    pub(crate) guard: std::sync::OnceLock<Hook>,
}

#[derive(Clone, PartialEq)]
enum Taken {
    Port(u16),
    Id(String),
}

/// Hält einen Port oder eine ID frei, bis der neue Server in der Liste steht.
pub(crate) struct Claim<'a>(&'a Servers, Taken);
impl Claim<'_> {
    pub(crate) fn port(&self) -> u16 {
        match self.1 {
            Taken::Port(p) => p,
            Taken::Id(_) => 0,
        }
    }
}
impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut p = lock(&self.0.pending);
        if let Some(i) = p.iter().position(|t| *t == self.1) {
            p.swap_remove(i);
        }
    }
}

pub(crate) type Hook = Box<dyn Fn(&str) + Send + Sync>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
pub(crate) fn err(code: ErrorCode, m: impl Into<String>) -> ApiError {
    ApiError::new(code, m)
}
pub(crate) fn bad(m: impl Into<String>) -> ApiError {
    err(ErrorCode::InvalidArgs, m)
}
pub(crate) fn internal(m: impl std::fmt::Display) -> ApiError {
    err(ErrorCode::Internal, m.to_string())
}
pub(crate) fn now_ms() -> u64 {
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

pub(crate) fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if getrandom::fill(&mut b).is_err() {
        b = now_ms().to_le_bytes().to_vec();
    }
    hex::encode(b)
}

pub(crate) fn tcp_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok()
}

fn udp_free(port: u16) -> bool {
    std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok()
}

pub(crate) fn port_free(port: u16, udp: bool) -> bool {
    if udp {
        udp_free(port)
    } else {
        tcp_free(port)
    }
}

pub(crate) fn bedrock_port(r: &ServerRecord) -> Option<u16> {
    extra_u32(r, "bedrockPort").and_then(|p| u16::try_from(p).ok())
}

pub(crate) fn status_name(s: Status) -> &'static str {
    match s {
        Status::Stopped => "stopped",
        Status::Starting => "starting",
        Status::Running => "running",
        Status::Stopping => "stopping",
        Status::Crashed => "crashed",
    }
}

pub(crate) fn extra_u32(r: &ServerRecord, k: &str) -> Option<u32> {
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

/// Eigener Zwischenspeicher für Java, wenn aus `/tmp` nichts ausgeführt werden darf. Reste vom letzten Lauf verschwinden.
fn own_tmp(dir: &Path) -> Result<String, ApiError> {
    let tmp = dir.join(".trm/tmp");
    if tmp.exists() {
        fs::remove_dir_all(&tmp).map_err(internal)?;
    }
    fs::create_dir_all(&tmp).map_err(internal)?;
    Ok(format!("-Djava.io.tmpdir={}", tmp.display()))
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
        let schedules = Mutex::new(Schedules::open(dirs.data.join("schedules.json")));
        Ok(Servers {
            dirs,
            o,
            file: Mutex::new(file),
            runtimes: Mutex::new(HashMap::new()),
            busy: Mutex::new(HashSet::new()),
            pending: Mutex::default(),
            schedules,
            books: Mutex::default(),
            pregens: Mutex::default(),
            java_lock: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            watched: AtomicBool::new(true),
            usage_detail: AtomicBool::new(false),
            usage_now: tokio::sync::Notify::new(),
            rcon_lock: Mutex::new(()),
            guard: std::sync::OnceLock::new(),
        })
    }

    pub(crate) fn save(&self, f: &ServerFile) -> Result<(), ApiError> {
        f.write(&self.dirs.data.join("servers.json"))
            .map_err(|e| internal(format!("servers.json konnte nicht gespeichert werden: {e}")))
    }

    pub(crate) fn emit(&self, event: &str, payload: Value) {
        (self.o.emit)(event, payload);
    }

    pub(crate) fn record(&self, id: &str) -> Result<ServerRecord, ApiError> {
        lock(&self.file)
            .servers
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| err(ErrorCode::NotFound, "Diesen Server gibt es nicht."))
    }

    pub(crate) fn server_dir(&self, id: &str) -> PathBuf {
        self.dirs.servers().join(id)
    }

    pub(crate) fn runtime(self: &Arc<Self>, id: &str) -> Arc<Runtime> {
        let mut m = lock(&self.runtimes);
        if let Some(r) = m.get(id) {
            return r.clone();
        }
        let rt = Arc::new(Runtime {
            proc: ServerProcess::new(),
            logs: Mutex::new(VecDeque::new()),
            st: Mutex::new(RtState::default()),
            tracker: Mutex::new(Tracker::open(self.server_dir(id).join(".trm/players.json"))),
            stats: Mutex::new(VecDeque::new()),
            live: Mutex::new(Live::default()),
            save_lock: Mutex::new(()),
            planned: Mutex::new(()),
            sleeper: tokio::sync::Mutex::new(None),
            sleeping: AtomicBool::new(false),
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
                        orphans::forget(&me.server_dir(&id));
                        me.sync_players(&r);
                        if e.crashed {
                            me.emit("servers.crashed", json!(id));
                            me.on_crash(&id, &r, e.code);
                        }
                        me.push_status(&id);
                        if !e.crashed && !me.shutting_down.load(Ordering::SeqCst) {
                            me.arm_sleep(&id).await;
                        }
                    }
                    // Auch nach verpassten Ereignissen muss die Oberfläche den aktuellen Stand bekommen.
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        me.sync_players(&r);
                        me.push_status(&id);
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
        rt
    }

    fn sync_players(&self, rt: &Runtime) {
        let on = matches!(rt.proc.status(), Status::Running | Status::Stopping);
        let names = if on { rt.proc.players() } else { vec![] };
        lock(&rt.tracker).sync(&names, now_ms());
    }

    pub(crate) fn log(&self, id: &str, rt: &Runtime, line: &str) {
        rt.push_log(line);
        self.emit("servers.log", json!({ "id": id, "line": line }));
    }

    /// Zeile in der Konsole eines Servers, ohne den Prozess zu brauchen.
    pub(crate) fn note(self: &Arc<Self>, id: &str, line: &str) {
        if self.record(id).is_ok() {
            let rt = self.runtime(id);
            self.log(id, &rt, line);
        }
    }

    pub(crate) fn logs(&self, id: &str) -> Vec<String> {
        let rt = lock(&self.runtimes).get(id).cloned();
        rt.map(|r| lock(&r.logs).iter().cloned().collect()).unwrap_or_default()
    }

    pub(crate) fn last_sample(&self, id: &str) -> Option<Sample> {
        let rt = lock(&self.runtimes).get(id).cloned()?;
        let s = lock(&rt.stats).back().cloned();
        s.filter(|_| rt.proc.status() == Status::Running)
    }

    pub(crate) fn push_status(&self, id: &str) {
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
            me.until_free(&id).await;
            if lock(&rt.st).generation == generation && !me.shutting_down.load(Ordering::SeqCst) {
                me.start_in_background(id, "Automatischer Neustart fehlgeschlagen").await;
            }
        });
    }

    /// Wartet, solange an den Dateien gearbeitet wird (z. B. ein Backup): Ein Start von selbst fällt deshalb nicht aus.
    async fn until_free(&self, id: &str) {
        while lock(&self.busy).contains(id) && !self.shutting_down.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    pub(crate) async fn start_in_background(self: &Arc<Self>, id: String, failure: &str) {
        self.until_free(&id).await;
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
        let sleeping = rt.as_ref().is_some_and(|r| r.sleeping.load(Ordering::SeqCst));
        let max = rt
            .as_ref()
            .filter(|_| matches!(status, Status::Starting | Status::Running))
            .and_then(|r| {
                let known = lock(&r.live).max_players.filter(|_| status == Status::Running);
                let max = known.or_else(|| self.max_players(id));
                lock(&r.live).max_players = max;
                max
            });
        let (restarts, crash) = rt.map_or((0, None), |r| {
            let st = lock(&r.st);
            (st.restarts, st.last_crash.clone())
        });
        let o = v.as_object_mut()?;
        o.insert("status".into(), status_name(status).into());
        o.insert("players".into(), json!(players));
        o.insert("startedAt".into(), json!(started));
        o.insert("restarts".into(), json!(restarts));
        o.insert("sleeping".into(), json!(sleeping));
        if let Some(m) = max {
            o.insert("maxPlayers".into(), json!(m));
        }
        if let Some(c) = crash {
            o.insert("lastCrash".into(), json!(c));
        }
        Some(v)
    }

    fn max_players(&self, id: &str) -> Option<u32> {
        let text = crate::properties::read(&self.server_dir(id).join("server.properties")).ok()?;
        crate::properties::parse(&text).get("max-players")?.trim().parse().ok()
    }

    pub fn list(&self) -> Vec<Value> {
        let ids: Vec<String> = lock(&self.file).servers.iter().map(|r| r.id.clone()).collect();
        ids.iter().filter_map(|i| self.view(i)).collect()
    }

    /// Verarbeitet die Server-Befehle. `None`, wenn der Befehl nicht hierher gehört.
    pub fn handle(self: &Arc<Self>, command: &str, args: Value) -> Option<Result<Value, ApiError>> {
        let id_arg = |a: &Value| a.as_str().map(str::to_string).ok_or_else(|| bad("Erwartet eine Server-ID."));
        Some(match command {
            "statistics.get" => self.statistics(&args, now_ms()),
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
            "servers.logs" => id_arg(&args).and_then(|i| self.record(&i)).map(|r| json!(self.logs(&r.id))),
            "servers.properties.get" => id_arg(&args).and_then(|i| self.props_get(&i)),
            "servers.properties.set" => self.props_set(&args).map(|()| Value::Null),
            "servers.update" => self.update(&args),
            other => return self.handle_ops(other, &args),
        })
    }

    fn versions(&self, args: &Value) -> Result<Value, ApiError> {
        let loader = args.as_str().ok_or_else(|| bad("Erwartet den Namen der Server-Software."))?;
        let list = install::versions(loader, self.dirs.os, self.o.http.as_ref())?;
        serde_json::to_value(list).map_err(internal)
    }

    /// Alle vergebenen Ports, auch die Bedrock-Ports von Crossplay-Servern und die gerade entstehender Server.
    pub(crate) fn used_ports(&self) -> Vec<u16> {
        self.ports_with(&lock(&self.pending))
    }

    fn ports_with(&self, pending: &[Taken]) -> Vec<u16> {
        let new = pending.iter().filter_map(|t| match t {
            Taken::Port(p) => Some(*p),
            Taken::Id(_) => None,
        });
        lock(&self.file)
            .servers
            .iter()
            .flat_map(|r| [Some(r.port), bedrock_port(r)])
            .flatten()
            .chain(new)
            .collect()
    }

    /// Sucht einen freien Port und hält ihn frei.
    pub(crate) fn claim_port(&self, start: u16, udp: bool) -> Result<Claim<'_>, ApiError> {
        let mut p = lock(&self.pending);
        let port = self.find_port(start, &self.ports_with(&p), udp)?;
        p.push(Taken::Port(port));
        Ok(Claim(self, Taken::Port(port)))
    }

    /// Hält genau diesen Port frei.
    fn claim_exact(&self, port: u16) -> Result<Claim<'_>, ApiError> {
        self.port_unassigned("", port)?;
        let mut p = lock(&self.pending);
        if self.ports_with(&p).contains(&port) {
            return Err(port_pending(port));
        }
        p.push(Taken::Port(port));
        Ok(Claim(self, Taken::Port(port)))
    }

    /// Eine ID, die weder ein Server noch ein übrig gebliebener Ordner benutzt.
    pub(crate) fn claim_id(&self, name: &str) -> (String, Claim<'_>) {
        let mut p = lock(&self.pending);
        let mut n = 2;
        let id = loop {
            let id = format!("{}-{}", slug(name), random_hex(n));
            let known = lock(&self.file).servers.iter().any(|r| r.id == id);
            if !known && !p.contains(&Taken::Id(id.clone())) && !self.server_dir(&id).exists() {
                break id;
            }
            // Bei vielen gleichnamigen Servern wird die ID länger, damit die Suche sicher endet.
            n = (n + 1).min(16);
        };
        p.push(Taken::Id(id.clone()));
        (id.clone(), Claim(self, Taken::Id(id)))
    }

    pub(crate) fn find_port(&self, start: u16, taken: &[u16], udp: bool) -> Result<u16, ApiError> {
        (start..start.saturating_add(200))
            .find(|p| !taken.contains(p) && port_free(*p, udp))
            .ok_or_else(|| err(ErrorCode::Conflict, "Es wurde kein freier Port gefunden."))
    }

    pub(crate) fn progress(&self, token: &str, label: &str, percent: Option<f64>) {
        self.emit("servers.progress", json!({ "token": token, "label": label, "percent": percent }));
    }

    pub(crate) fn create(self: &Arc<Self>, args: &Value) -> Result<Value, ApiError> {
        self.create_held(args).map(|(rec, _)| rec)
    }

    /// Wie [`Self::create`]. Solange die Reservierung lebt, lässt sich der neue Server noch nicht starten.
    pub(crate) fn create_held(self: &Arc<Self>, args: &Value) -> Result<(Value, Reserved<'_>), ApiError> {
        let token = args.get("token").and_then(Value::as_str).unwrap_or("").to_string();
        let i = args.get("input").ok_or_else(|| bad("Es fehlen die Angaben zum Server."))?;
        let input = CreateInput::parse(i)?;
        let info = input.info;
        let port = match input.port {
            Some(p) => {
                let c = self.claim_exact(p)?;
                if !port_free(p, info.bedrock) {
                    return Err(err(ErrorCode::Conflict, format!("Port {p} ist auf diesem PC bereits belegt.")));
                }
                c
            }
            None => self.claim_port(info.default_port, info.bedrock)?,
        };
        let crossplay = input.crossplay && info.crossplay && !info.proxy && !info.bedrock;
        let bedrock = crossplay.then(|| self.claim_port(19132, true)).transpose()?;
        let bedrock = bedrock.as_ref().map(Claim::port);
        let (id, _id) = self.claim_id(&input.name);
        let held = self.hold(&id);
        let dir = self.server_dir(&id);
        fs::create_dir_all(&dir).map_err(internal)?;
        let built = self
            .build(&token, &id, &dir, &input, port.port(), bedrock)
            .and_then(|rec| self.add_record(rec));
        match built {
            Ok(rec) => {
                self.progress(&token, "Fertig", Some(100.0));
                self.push_status(&id);
                Ok((serde_json::to_value(rec).map_err(internal)?, held))
            }
            Err(e) => {
                let _ = install::remove_tree(&dir);
                Err(e)
            }
        }
    }

    pub(crate) fn add_record(&self, rec: ServerRecord) -> Result<ServerRecord, ApiError> {
        rec.validate().map_err(|e| bad(e.to_string()))?;
        let mut f = lock(&self.file);
        if f.servers.iter().any(|r| r.id == rec.id) {
            return Err(err(ErrorCode::Conflict, "Diesen Server gibt es schon."));
        }
        f.servers.push(rec.clone());
        if let Err(e) = self.save(&f) {
            f.servers.pop();
            return Err(e);
        }
        Ok(rec)
    }

    fn build(&self, token: &str, id: &str, dir: &Path, i: &CreateInput, port: u16, bedrock: Option<u16>) -> Result<ServerRecord, ApiError> {
        let (http, info) = (self.o.http.as_ref(), i.info);
        let p = |l: &str, pc: Option<f64>| self.progress(token, l, pc);
        p("Version wird gesucht …", None);
        let major = install::java_major(info.id, &i.version, http)?;
        let java = match major {
            None => PathBuf::new(),
            Some(m) => self.ensure_java(m, install::needs_jdk(info.id), token)?,
        };
        let ctx = install::Ctx {
            dir,
            version: &i.version,
            loader_version: i.loader_version.as_deref(),
            java: &java,
            os: self.dirs.os,
            http,
            cancel: &self.shutting_down,
            progress: &p,
        };
        let done = ctx.install(info.id)?;
        if let Some(e) = info.ext_folder {
            fs::create_dir_all(dir.join(e)).map_err(internal)?;
        }
        let accepted = chrono_now();
        if !info.proxy {
            if !info.bedrock {
                write_eula(dir, &accepted)?;
            }
            let file = dir.join("server.properties");
            properties::set(&file, &i.properties(port)).map_err(bad)?;
            if let Some(zip) = &i.world_zip {
                p("Welt wird importiert …", None);
                crate::worlds::import(zip, &crate::worlds::root(dir, info.bedrock), i.world_name(), true).map_err(bad)?;
            }
            if let Some(b) = bedrock {
                install::crossplay(dir, http, port, b, &p)?;
            }
        }
        let mut extra = Map::new();
        extra.insert("jvmPreset".into(), "aikar".into());
        if let Some(m) = major {
            extra.insert("javaMajor".into(), m.into());
        }
        extra.insert("crossplay".into(), bedrock.is_some().into());
        if let Some(b) = bedrock {
            extra.insert("bedrockPort".into(), b.into());
        }
        extra.insert(
            "eulaAcceptedAt".into(),
            if info.proxy { Value::Null } else { accepted.clone().into() },
        );
        extra.insert("createdAt".into(), accepted.into());
        if let Some(b) = done.build {
            extra.insert("build".into(), b.into());
        }
        if info.proxy {
            extra.insert(proxy::OWN_PORT.into(), true.into());
        }
        let mut version = i.version.clone();
        if let Some(r) = done.pocketmine {
            extra.insert("phpVersion".into(), r.php.into());
            version = r.mc;
        }
        Ok(new_record(id, &i.name, info, &version, port, i.ram_mb, done.launch, extra))
    }

    /// Java bereitstellen (bei Bedarf laden). Zwei Server laden dieselbe Version nie gleichzeitig.
    pub(crate) fn ensure_java(&self, major: u32, jdk: bool, token: &str) -> Result<PathBuf, ApiError> {
        if let Some(j) = &self.o.java_override {
            return Ok(j.clone());
        }
        // Ist es schon da, muss der Start nicht warten, bis ein anderer Server seine Version geladen hat.
        if let Some(j) = javamgr::present(&self.dirs.java(), self.dirs.os, major, jdk) {
            return Ok(j);
        }
        let mut p = |l: &str, pc: Option<f64>| self.progress(token, l, pc);
        let _one = lock(&self.java_lock);
        let get = if jdk { javamgr::ensure_jdk } else { javamgr::ensure };
        get(
            &self.dirs.java(),
            &self.dirs.cache,
            self.dirs.os,
            major,
            self.o.http.as_ref(),
            &mut p,
        )
        .map_err(|e| err(ErrorCode::Network, format!("Java konnte nicht bereitgestellt werden: {e}")))
    }

    fn java_for(&self, r: &ServerRecord) -> Result<PathBuf, ApiError> {
        let major = extra_u32(r, "javaMajor").unwrap_or_else(|| trm_java::fallback_major(&r.mc_version));
        self.ensure_java(major, false, &format!("start-{}", r.id))
    }

    /// PHP für einen PocketMine-Server. Nach einem Import ist die Version unbekannt, dann gilt die aktuelle.
    fn php_for(&self, r: &ServerRecord) -> Result<PathBuf, ApiError> {
        if let Some(j) = &self.o.java_override {
            return Ok(j.clone());
        }
        if let Some(m) = phpmgr::missing_runtime(self.dirs.os) {
            return Err(internal(m));
        }
        let http = self.o.http.as_ref();
        let known = |k: &str| r.extra.get(k).and_then(Value::as_str).map(str::to_string);
        let release = match (known("build"), known("phpVersion")) {
            (Some(build), Some(php)) => Release {
                build,
                php,
                mc: r.mc_version.clone(),
            },
            _ => pocketmine::resolve(&HttpFetch(http)).map_err(internal)?,
        };
        let token = format!("start-{}", r.id);
        let home = self.dirs.tools.join("php");
        if let Some(b) = phpmgr::present(&home, self.dirs.os, &release) {
            return Ok(b);
        }
        let _one = lock(&self.java_lock);
        phpmgr::ensure(&home, self.dirs.os, &release, http, &|l, p| self.progress(&token, l, p)).map_err(internal)
    }

    pub(crate) fn start(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        self.record(id)?;
        let rt = self.runtime(id);
        // Zwei Starts gleichzeitig (Doppelklick, Zeitplan): Der zweite hat nichts mehr zu tun.
        {
            let mut l = lock(&rt.live);
            if l.starting {
                l.again = l.cancelled;
                return Ok(());
            }
            (l.starting, l.cancelled, l.again) = (true, false, false);
        }
        self.o.rt.block_on(Self::disarm_sleep(&rt));
        let result = loop {
            let result = self.start_now(id, &rt);
            let mut l = lock(&rt.live);
            l.starting = l.again;
            if !l.again {
                break result;
            }
            (l.cancelled, l.again) = (false, false);
        };
        if result.is_err() {
            self.o.rt.block_on(self.arm_sleep(id));
        }
        result
    }

    fn not_busy(&self, id: &str, busy: &HashSet<String>) -> Result<(), ApiError> {
        if busy.contains(id) {
            return Err(err(
                ErrorCode::Conflict,
                "Die Dateien dieses Servers werden gerade geändert. Warte, bis das fertig ist.",
            ));
        }
        Ok(())
    }

    /// Das Programm eines Bedrock-Servers für dieses System. Im Dual-Boot fehlt es beim ersten Start noch.
    fn native_program(&self, r: &ServerRecord, dir: &Path, exe: &str) -> Result<PathBuf, ApiError> {
        let name = if r.loader == "bedrock" {
            install::bedrock_exe(self.dirs.os)
        } else {
            exe.to_string()
        };
        let path = dir.join(&name);
        // Fehlt es auch für das andere System, ist der Ordner kaputt: Das soll der Start melden, nicht ein Download verdecken.
        if name != exe && !path.is_file() && dir.join(exe).is_file() {
            let token = format!("start-{}", r.id);
            install::Ctx {
                dir,
                version: &r.mc_version,
                loader_version: None,
                java: Path::new(""),
                os: self.dirs.os,
                http: self.o.http.as_ref(),
                cancel: &self.shutting_down,
                progress: &|l, p| self.progress(&token, l, p),
            }
            .bedrock_program(r.extra.get("build").and_then(Value::as_str))?;
        }
        // Nach dem Wiederherstellen eines älteren Backups fehlt unter Linux das Recht zum Ausführen.
        if r.loader == "bedrock" && path.is_file() {
            let _ = install::make_executable(&path);
        }
        Ok(path)
    }

    fn start_now(self: &Arc<Self>, id: &str, rt: &Arc<Runtime>) -> Result<(), ApiError> {
        let rec = self.record(id)?;
        self.not_busy(id, &lock(&self.busy))?;
        // Läuft er schon, ist der Wunsch erfüllt (wie in der Electron-Version, z. B. bei einem Doppelklick).
        if matches!(rt.proc.status(), Status::Starting | Status::Running | Status::Stopping) {
            return Ok(());
        }
        rt.cancel_restart();
        let proxy = PROXIES.contains(&rec.loader.as_str());
        if !proxy && !rec.extra.get("eulaAcceptedAt").is_some_and(Value::is_string) {
            return Err(err(ErrorCode::Conflict, "Die Minecraft-EULA wurde nicht akzeptiert."));
        }
        if let Some(g) = self.guard.get() {
            g(id);
        }
        // Ein unterbrochenes Wiederherstellen (Stromausfall) zuerst rückgängig machen, sonst fehlen Teile der Welt.
        crate::backups::recover(&self.server_dir(id)).map_err(internal)?;
        self.ports_free(&rec)?;
        let dir = self.server_dir(id);
        let spec = match &rec.launch {
            Launch::Exe { .. } if rec.loader == "pocketmine" => {
                let php = self.php_for(&rec)?;
                LaunchSpec {
                    args: phpmgr::args(&php),
                    command: php,
                    cwd: dir.clone(),
                    env: vec![],
                    priority: priority(&rec),
                    stop_command: None,
                }
            }
            Launch::Exe { exe } => LaunchSpec {
                command: self.native_program(&rec, &dir, exe)?,
                args: vec![],
                cwd: dir.clone(),
                // Die mitgelieferten Bibliotheken liegen unter Linux neben dem Programm.
                env: if self.dirs.os == Os::Linux {
                    vec![("LD_LIBRARY_PATH".into(), ".".into())]
                } else {
                    vec![]
                },
                priority: priority(&rec),
                stop_command: None,
            },
            _ => LaunchSpec {
                command: self.java_for(&rec)?,
                args: {
                    let mut a = jvm_args(&rec, self.dirs.os)?;
                    if trm_platform::noexec(&std::env::temp_dir()) {
                        a.insert(0, own_tmp(&dir)?);
                    }
                    if proxy {
                        a.extend(proxy::apply_port(&rec, &dir)?);
                    }
                    a
                },
                cwd: dir.clone(),
                env: vec![],
                priority: priority(&rec),
                // BungeeCord und Waterfall kennen `stop` nicht.
                stop_command: matches!(rec.loader.as_str(), "bungeecord" | "waterfall").then_some("end"),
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
        let (tps, stats) = (&rt.live, &rt.stats);
        {
            let mut l = lock(tps);
            (l.tps, l.online) = (None, 0);
        }
        lock(stats).clear();
        // Die Sperre bleibt bis zum Start: So kann sich dazwischen kein Eingriff in die Dateien schieben.
        let busy = lock(&self.busy);
        self.not_busy(id, &busy)?;
        if lock(&rt.live).cancelled {
            return Err(err(
                ErrorCode::Conflict,
                "Der Start wurde abgebrochen, weil der Server gestoppt wurde.",
            ));
        }
        match self.o.rt.block_on(rt.proc.start(spec)) {
            Ok(()) => {
                drop(busy);
                if let Some(pid) = rt.proc.pid() {
                    orphans::remember(&dir, pid);
                }
                Ok(())
            }
            Err(ProcessError::AlreadyRunning) => Ok(()),
            Err(e) => Err(internal(e)),
        }
    }

    /// Bricht einen laufenden oder geplanten Start ab. Die Sperre macht es eindeutig: Entweder läuft der Prozess danach
    /// schon (und lässt sich stoppen), oder er startet nicht mehr.
    fn cancel_start(&self, rt: &Runtime) {
        let _busy = lock(&self.busy);
        rt.cancel_restart();
        let mut l = lock(&rt.live);
        (l.cancelled, l.again) = (l.starting, false);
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
        let kv = [
            ("enable-rcon", "true".to_string()),
            ("rcon.port", port.to_string()),
            ("rcon.password", password.clone()),
            ("broadcast-rcon-to-ops", "false".to_string()),
        ]
        .map(|(k, v)| (k.to_string(), v));
        properties::set(&file, &kv).ok()?;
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

    /// Startet nach dem Öffnen der App alles mit „Autostart“ und was für die Fortsetzung vorgemerkt war.
    pub fn resume(self: &Arc<Self>) -> Result<(), ApiError> {
        // Ab sofort gesperrt: Bis sie beendet sind, darf niemand diese Server starten oder ihre Dateien ändern.
        let old = self.orphans();
        lock(&self.busy).extend(old.iter().cloned());
        let ids: Vec<String> = {
            let mut f = lock(&self.file);
            let ids = f
                .servers
                .iter()
                .filter(|r| r.autostart || f.resume.contains(&r.id) || old.contains(&r.id))
                .map(|r| r.id.clone())
                .collect();
            if !f.resume.is_empty() {
                f.resume.clear();
                self.save(&f)?;
            }
            ids
        };
        let me = self.clone();
        let ends: Vec<_> = old
            .into_iter()
            .map(|id| {
                let me = me.clone();
                self.o.rt.spawn_blocking(move || {
                    let _free = me.release_later(&id);
                    me.end_orphan(&id)
                })
            })
            .collect();
        self.o.rt.spawn(async move {
            for e in ends {
                let _ = e.await;
            }
            for id in ids {
                me.start_in_background(id, "Autostart fehlgeschlagen").await;
            }
            me.arm_all().await;
        });
        Ok(())
    }

    pub fn active_count(&self) -> usize {
        lock(&self.runtimes)
            .values()
            .filter(|r| !matches!(r.proc.status(), Status::Stopped | Status::Crashed))
            .count()
    }

    pub(crate) fn stop(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        self.record(id)?;
        let rt = self.runtime(id);
        self.cancel_start(&rt);
        self.o.rt.block_on(rt.proc.stop(Duration::from_secs(60)));
        Ok(())
    }

    fn kill(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        self.record(id)?;
        let rt = self.runtime(id);
        self.cancel_start(&rt);
        self.o.rt.block_on(rt.proc.kill());
        Ok(())
    }

    pub(crate) fn command(self: &Arc<Self>, args: &Value) -> Result<(), ApiError> {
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
    pub(crate) fn delete(self: &Arc<Self>, id: &str) -> Result<(), ApiError> {
        let rec = self.record(id)?;
        let rt = self.runtime(id);
        if !matches!(rt.proc.status(), Status::Stopped | Status::Crashed) {
            return Err(err(ErrorCode::Conflict, "Stoppe den Server, bevor du ihn löschst."));
        }
        let _busy = self.reserve(id)?;
        rt.cancel_restart();
        self.o.rt.block_on(Self::disarm_sleep(&rt));
        let dir = self.server_dir(id);
        let moved = if dir.exists() {
            Some(
                trash::put(
                    &self.dirs.trash(),
                    &dir,
                    &format!("Server „{}“", rec.name),
                    &format!("server-{id}"),
                    Some(&rec),
                )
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
        if let Err(e) = lock(&self.schedules).remove_server(id) {
            eprintln!("TRM-Craft: {e}");
        }
        self.emit("servers.removed", json!(id));
        Ok(())
    }

    fn props_path(&self, id: &str) -> Result<PathBuf, ApiError> {
        self.record(id)?;
        Ok(self.server_dir(id).join("server.properties"))
    }

    fn props_get(&self, id: &str) -> Result<Value, ApiError> {
        let t = properties::read(&self.props_path(id)?).map_err(internal)?;
        let mut all = properties::parse(&t);
        all.retain(|k, _| !is_rcon_key(k));
        if self.record(id)?.loader == "pocketmine" {
            if let Some(d) = all.get_mut("difficulty") {
                *d = properties::pocketmine_difficulty(d, false);
            }
        }
        serde_json::to_value(all).map_err(internal)
    }

    pub(crate) fn props_set(self: &Arc<Self>, args: &Value) -> Result<(), ApiError> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Erwartet eine Server-ID."))?;
        let vals = args
            .get("values")
            .and_then(Value::as_object)
            .ok_or_else(|| bad("Erwartet Werte."))?;
        let mut kv: Vec<(String, String)> = vals
            .iter()
            .filter(|(k, _)| !is_rcon_key(k))
            .map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string)))
            .collect();
        if self.record(id)?.loader == "pocketmine" {
            for (_, v) in kv.iter_mut().filter(|(k, _)| k == "difficulty") {
                *v = properties::pocketmine_difficulty(v, true);
            }
        }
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
        properties::set(&path, &kv).map_err(bad)?;
        if let Some(p) = port {
            let mut old = p;
            self.change(id, |r| old = std::mem::replace(&mut r.port, p))?;
            if old != p {
                // Der Schlaf-Wächter muss auf den neuen Port umziehen.
                self.o.rt.block_on(self.arm_sleep(id));
            }
            self.push_status(id);
        }
        Ok(())
    }

    /// Fehler, wenn der Port schon einem anderen Server gehört.
    pub(crate) fn port_unassigned(&self, id: &str, port: u16) -> Result<(), ApiError> {
        if lock(&self.pending).contains(&Taken::Port(port)) {
            return Err(port_pending(port));
        }
        match lock(&self.file)
            .servers
            .iter()
            .find(|r| r.id != id && (r.port == port || bedrock_port(r) == Some(port)))
        {
            None => Ok(()),
            Some(o) => Err(err(
                ErrorCode::Conflict,
                format!("Port {port} ist bereits dem Server „{}“ zugewiesen.", o.name),
            )),
        }
    }

    pub(crate) fn update(self: &Arc<Self>, args: &Value) -> Result<Value, ApiError> {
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
        if let Some(p) = patch.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()) {
            if lock(&self.pending).contains(&Taken::Port(p)) {
                return Err(port_pending(p));
            }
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
        let mut rec: ServerRecord = serde_json::from_value(v).map_err(|e| bad(format!("Ungültige Angaben: {e}")))?;
        if rec.port != old_port && PROXIES.contains(&rec.loader.as_str()) {
            rec.extra.insert(proxy::OWN_PORT.into(), true.into());
        }
        rec.validate().map_err(|e| bad(e.to_string()))?;
        let new_port = rec.port;
        let before = std::mem::replace(&mut f.servers[idx], rec.clone());
        if let Err(e) = self.save(&f) {
            f.servers[idx] = before;
            return Err(e);
        }
        drop(f);
        if new_port != old_port {
            let path = self.server_dir(id).join("server.properties");
            if path.is_file() {
                properties::set(&path, &[("server-port".into(), new_port.to_string())]).map_err(internal)?;
            }
        }
        if patch.contains_key("smartStart") || new_port != old_port {
            self.o.rt.block_on(self.arm_sleep(id));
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
        for (_, r) in &rts {
            self.cancel_start(r);
        }
        let dirs: Vec<PathBuf> = rts.iter().map(|(id, _)| self.server_dir(id)).collect();
        self.o.rt.block_on(async {
            for (_, r) in &rts {
                Self::disarm_sleep(r).await;
            }
            let stops: Vec<_> = rts
                .into_iter()
                .map(|(_, r)| tokio::spawn(async move { r.proc.stop(Duration::from_secs(60)).await }))
                .collect();
            for s in stops {
                let _ = s.await;
            }
        });
        for d in dirs.iter().filter(|d| d.is_dir()) {
            orphans::forget(d);
        }
    }
}

fn port_pending(port: u16) -> ApiError {
    err(
        ErrorCode::Conflict,
        format!("Port {port} ist für einen Server vorgesehen, der gerade angelegt wird."),
    )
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
            if let Some(l) = parse_list_output(&answer) {
                lock(&rt.live).online = l.online;
                // Sind alle Namen unlesbar, ist trotzdem jemand da: Dann bleibt die bisherige Liste.
                if settled(rt) && (l.online == 0 || !l.names.is_empty()) {
                    rt.proc.set_players(&l.names);
                }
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
        lock(&rt.live).online = p.online;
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

pub(crate) fn chrono_now() -> String {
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

    #[test]
    fn ids_are_unique_even_for_servers_being_created() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, crate::http::testing::MockHttp::default());
        // Bei 65 536 Möglichkeiten gäbe es unter so vielen sonst fast sicher Doppelte.
        let ids: Vec<_> = (0..1500).map(|_| a.servers.claim_id("Mein Server")).collect();
        assert_eq!(ids.iter().map(|(i, _)| i).collect::<HashSet<_>>().len(), 1500);
        drop(ids);
        assert!(lock(&a.servers.pending).is_empty());
    }

    /// Lädt ein anderer Server gerade stundenlang seine Version, startet dieser trotzdem.
    #[test]
    fn present_java_does_not_wait_for_a_download() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, crate::http::testing::MockHttp::default());
        let bin = javamgr::java_path(&a.dirs.java(), a.dirs.os, 21);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "").unwrap();
        let _download = lock(&a.servers.java_lock);
        let (tx, rx) = std::sync::mpsc::channel();
        let s = a.servers.clone();
        std::thread::spawn(move || tx.send(s.ensure_java(21, false, "t").ok()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Some(bin)));
    }
}
