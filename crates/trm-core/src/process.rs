//! Prozess-Manager für Minecraft-Server: Start, Stopp, Kill, Absturz-Erkennung, Spielerliste aus Log und Abfrage.
//! Kinder laufen in einer eigenen Prozessgruppe (Linux) bzw. werden samt Unterprozessen beendet (Windows),
//! damit nach „Kill“ keine Java-Prozesse übrig bleiben. Einen harten Abbruch der App überleben sie; darum kümmert sich `trm-app` beim nächsten Öffnen.

use crate::logparse::{is_safe_command, parse_log_line, LogEvent};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{broadcast, watch, Mutex as AsyncMutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

pub use trm_platform::Class as Priority;

#[derive(Debug, Clone, Default)]
pub struct LaunchSpec {
    pub command: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub priority: Priority,
    /// Befehl zum sauberen Beenden, falls er nicht `stop` heißt.
    pub stop_command: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub crashed: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Status(Status),
    Line(String),
    Players(Vec<String>),
    Exit(ExitInfo),
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("Der Server läuft bereits.")]
    AlreadyRunning,
    #[error("Der Server läuft nicht.")]
    NotRunning,
    #[error("Ungültiger Befehl.")]
    InvalidCommand,
    #[error("Start fehlgeschlagen: {0}")]
    Spawn(#[from] std::io::Error),
}

struct State {
    status: Status,
    players: BTreeSet<String>,
    expected_stop: bool,
    stop_command: &'static str,
    pid: Option<u32>,
    last_player_event: Option<Instant>,
    started: Option<Instant>,
}

struct Inner {
    state: Mutex<State>,
    stdin: AsyncMutex<Option<ChildStdin>>,
    events: broadcast::Sender<Event>,
    status_tx: watch::Sender<Status>,
}

#[derive(Clone)]
pub struct ServerProcess {
    inner: Arc<Inner>,
}

impl Default for ServerProcess {
    fn default() -> Self {
        ServerProcess::new()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ServerProcess {
    pub fn new() -> ServerProcess {
        let (events, _) = broadcast::channel(2048);
        let (status_tx, _) = watch::channel(Status::Stopped);
        ServerProcess {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    status: Status::Stopped,
                    players: BTreeSet::new(),
                    expected_stop: false,
                    stop_command: "stop",
                    pid: None,
                    last_player_event: None,
                    started: None,
                }),
                stdin: AsyncMutex::new(None),
                events,
                status_tx,
            }),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }
    pub fn status(&self) -> Status {
        lock(&self.inner.state).status
    }
    pub fn players(&self) -> Vec<String> {
        lock(&self.inner.state).players.iter().cloned().collect()
    }
    pub fn pid(&self) -> Option<u32> {
        lock(&self.inner.state).pid
    }
    pub fn uptime(&self) -> Option<Duration> {
        lock(&self.inner.state).started.map(|s| s.elapsed())
    }
    /// Wie lange der letzte Join/Leave aus dem Log her ist (ein Abgleich direkt danach würde frische Änderungen überschreiben).
    pub fn since_last_player_event(&self) -> Option<Duration> {
        lock(&self.inner.state).last_player_event.map(|t| t.elapsed())
    }

    fn set_status(&self, s: Status) {
        let mut st = lock(&self.inner.state);
        if st.status != s {
            st.status = s;
            self.announce(s);
        }
    }

    /// `send_replace` statt `send`: `send` verwirft den Wert, wenn gerade niemand zuhört. Ein späteres `stop()` sähe dann
    /// noch den alten Zustand „gestoppt“ und käme sofort zurück, obwohl der Server noch läuft.
    /// Immer unter der Sperre von `state` rufen: Sonst überholen sich zwei Wechsel, und Wartende sehen am Ende den falschen.
    fn announce(&self, s: Status) {
        self.inner.status_tx.send_replace(s);
        let _ = self.inner.events.send(Event::Status(s));
    }

    /// Wechselt nur, wenn der Zustand noch `from` ist („Done“ darf einen Server, der schon stoppt, nicht wieder auf „läuft“ setzen).
    fn transition(&self, from: Status, to: Status) {
        let mut st = lock(&self.inner.state);
        if st.status == from {
            st.status = to;
            self.announce(to);
        }
    }

    /// Wartet, bis der Status erreicht ist (oder schon ist).
    pub async fn wait_for(&self, want: Status, limit: Duration) -> bool {
        let mut rx = self.inner.status_tx.subscribe();
        tokio::time::timeout(limit, async {
            loop {
                if *rx.borrow_and_update() == want {
                    return true;
                }
                if rx.changed().await.is_err() {
                    return false;
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    pub async fn start(&self, spec: LaunchSpec) -> Result<(), ProcessError> {
        let on = |s| matches!(s, Status::Starting | Status::Running | Status::Stopping);
        if on(self.status()) {
            return Err(ProcessError::AlreadyRunning);
        }
        // Bis das Programm läuft: Ein Stoppbefehl wartet so auf die Eingabe des Servers, statt ins Leere zu gehen.
        let mut stdin = self.inner.stdin.lock().await;
        {
            let mut st = lock(&self.inner.state);
            if on(st.status) {
                return Err(ProcessError::AlreadyRunning);
            }
            // Prüfen und Setzen unter derselben Sperre: Zwei gleichzeitige Starts ergeben nie zwei Prozesse.
            st.status = Status::Starting;
            st.expected_stop = false;
            st.players.clear();
            st.stop_command = spec.stop_command.unwrap_or("stop");
            self.announce(Status::Starting);
        }
        let mut cmd = Command::new(&spec.command);
        cmd.args(&spec.args)
            .current_dir(&spec.cwd)
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        trm_platform::background(cmd.as_std_mut(), spec.priority);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = self
                    .inner
                    .events
                    .send(Event::Line(format!("[TRM-Craft] Start fehlgeschlagen: {e}")));
                self.set_status(Status::Stopped);
                return Err(e.into());
            }
        };
        {
            let mut st = lock(&self.inner.state);
            st.pid = child.id();
            st.started = Some(Instant::now());
        }
        if let Some(pid) = child.id() {
            trm_platform::set_nice(pid, spec.priority);
        }
        *stdin = child.stdin.take();
        drop(stdin);
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(self.spawn_reader(BufReader::new(out)));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(self.spawn_reader(BufReader::new(err)));
        }
        let me = self.clone();
        tokio::spawn(async move { me.wait_exit(child, readers).await });
        Ok(())
    }

    fn spawn_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(&self, mut r: BufReader<R>) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    // Zeilenweise über Bytes: Mehrbyte-Zeichen werden nie an einer Blockgrenze zerrissen.
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        // Nach einem Wagenrücklauf überschreibt die Konsole die Zeile, z. B. BungeeCord seine Eingabeaufforderung „>“.
                        let line = line.trim_end_matches(['\n', '\r']).rsplit('\r').next().unwrap_or_default();
                        me.handle_line(line.to_string());
                    }
                }
            }
        })
    }

    fn handle_line(&self, line: String) {
        let _ = self.inner.events.send(Event::Line(line.clone()));
        let Some(ev) = parse_log_line(&line) else { return };
        match ev {
            LogEvent::Done => self.transition(Status::Starting, Status::Running),
            LogEvent::Join(n) => self.change_players(|p| p.insert(n)),
            LogEvent::Leave(n) => self.change_players(|p| p.remove(&n)),
        }
    }

    fn change_players(&self, f: impl FnOnce(&mut BTreeSet<String>) -> bool) {
        let list = {
            let mut st = lock(&self.inner.state);
            st.last_player_event = Some(Instant::now());
            if !f(&mut st.players) {
                return;
            }
            st.players.iter().cloned().collect::<Vec<_>>()
        };
        let _ = self.inner.events.send(Event::Players(list));
    }

    /// Setzt die Liste auf den abgefragten Stand (RCON/Ping/`list`); meldet nur echte Änderungen.
    pub fn set_players(&self, names: &[String]) -> bool {
        let next: BTreeSet<String> = names.iter().cloned().collect();
        {
            let mut st = lock(&self.inner.state);
            if st.players == next {
                return false;
            }
            st.players = next.clone();
        }
        let _ = self.inner.events.send(Event::Players(next.into_iter().collect()));
        true
    }

    async fn wait_exit(&self, mut child: Child, readers: Vec<tokio::task::JoinHandle<()>>) {
        let code = child.wait().await.ok().and_then(|s| s.code());
        // Erst die letzten Zeilen lesen: Dort steht der Absturzgrund. Mit Frist, falls ein Enkelprozess die Ausgabe offen hält.
        for r in readers {
            let _ = tokio::time::timeout(Duration::from_secs(2), r).await;
        }
        *self.inner.stdin.lock().await = None;
        let (crashed, had_players) = {
            let mut st = lock(&self.inner.state);
            let crashed = !st.expected_stop && code != Some(0);
            let had = !st.players.is_empty();
            st.players.clear();
            st.pid = None;
            st.started = None;
            (crashed, had)
        };
        if had_players {
            let _ = self.inner.events.send(Event::Players(Vec::new()));
        }
        self.set_status(if crashed { Status::Crashed } else { Status::Stopped });
        let _ = self.inner.events.send(Event::Exit(ExitInfo { code, crashed }));
    }

    pub async fn send(&self, command: &str) -> Result<(), ProcessError> {
        if !is_safe_command(command) {
            return Err(ProcessError::InvalidCommand);
        }
        if !matches!(self.status(), Status::Starting | Status::Running | Status::Stopping) {
            return Err(ProcessError::NotRunning);
        }
        let mut g = self.inner.stdin.lock().await;
        let Some(w) = g.as_mut() else {
            return Err(ProcessError::NotRunning);
        };
        w.write_all(format!("{command}\n").as_bytes()).await?;
        w.flush().await?;
        Ok(())
    }

    /// Sauberes Stoppen über `stop`, danach hartes Beenden nach der Frist.
    pub async fn stop(&self, limit: Duration) {
        let command = {
            // Prüfen und Setzen in einem Schritt: Endet der Server gerade von selbst, bliebe er sonst für immer auf „stoppt“.
            let mut st = lock(&self.inner.state);
            if matches!(st.status, Status::Stopped | Status::Crashed) {
                return;
            }
            st.expected_stop = true;
            if st.status != Status::Stopping {
                st.status = Status::Stopping;
                self.announce(Status::Stopping);
            }
            st.stop_command
        };
        if self.send(command).await.is_err() {
            self.kill_tree();
        }
        let done = async {
            let mut rx = self.inner.status_tx.subscribe();
            loop {
                if matches!(*rx.borrow_and_update(), Status::Stopped | Status::Crashed) {
                    return;
                }
                if rx.changed().await.is_err() {
                    return;
                }
            }
        };
        if tokio::time::timeout(limit, done).await.is_err() {
            self.kill_tree();
            let _ = self.wait_for(Status::Stopped, Duration::from_secs(10)).await;
        }
    }

    /// Beendet sofort (gewolltes Ende, kein Absturz).
    pub async fn kill(&self) {
        if matches!(self.status(), Status::Stopped | Status::Crashed) {
            return;
        }
        lock(&self.inner.state).expected_stop = true;
        self.kill_tree();
        let _ = self.wait_for(Status::Stopped, Duration::from_secs(10)).await;
    }

    fn kill_tree(&self) {
        if let Some(pid) = self.pid() {
            trm_platform::kill_process_tree(pid);
        }
    }
}
