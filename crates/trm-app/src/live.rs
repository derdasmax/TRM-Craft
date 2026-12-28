//! Laufende Server: Messwerte (CPU, RAM, TPS), Smart-Start und die regelmäßigen Aufgaben im Hintergrund.

use crate::servers::{lock, now_ms, Runtime, Servers};
use serde::Serialize;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use trm_core::process::Status;
use trm_core::rcon;
use trm_core::records::{Launch, ServerRecord};
use trm_core::smartstart::{SleepOptions, SleepServer};
use trm_loaders::info;

/// 30 Minuten bei einer Messung alle 5 Sekunden.
const HISTORY: usize = 360;
const LOW_TPS: f64 = 15.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub t: u64,
    pub cpu: f64,
    pub ram_mb: u64,
    pub players: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tps: Option<f64>,
}

/// Paper/Purpur: „TPS from last 1m, 5m, 15m: 20.0, 19.9, *19.8“ (mit Farbcodes). Liefert den Wert der letzten Minute.
pub fn parse_tps(text: &str) -> Option<f64> {
    let mut clean = String::new();
    let mut it = text.chars();
    while let Some(c) = it.next() {
        match c {
            '§' => drop(it.next()),
            '\u{1b}' => drop(it.by_ref().find(|c| *c == 'm')),
            c => clean.push(c),
        }
    }
    let rest = clean.split_once("TPS from last 1m, 5m, 15m:")?.1;
    let v: f64 = rest.split(',').next()?.trim().trim_start_matches('*').parse().ok()?;
    v.is_finite().then(|| v.min(20.0))
}

pub(crate) fn push(q: &mut VecDeque<Sample>, s: Sample) {
    q.push_back(s);
    while q.len() > HISTORY {
        q.pop_front();
    }
}

fn smart(r: &ServerRecord) -> bool {
    r.smart_start.enabled
        && r.edition == "java"
        && !matches!(r.launch, Launch::Exe { .. })
        && info::get(&r.loader).is_some_and(|i| !i.proxy)
}

impl Servers {
    /// Hintergrundarbeit; endet beim Beenden der App.
    pub fn start_monitoring(self: &Arc<Self>) {
        let me = self.clone();
        self.o.rt.spawn(async move {
            while me.pause(10).await {
                me.reconcile().await;
                me.check_idle(Instant::now());
            }
        });
        let me = self.clone();
        let sys = Arc::new(Mutex::new(System::new()));
        self.o.rt.spawn(async move {
            let mut n = 0u32;
            while me.pause(5).await {
                n = n.wrapping_add(1);
                if n.is_multiple_of(12) {
                    me.read_tps().await;
                }
                let (me, sys) = (me.clone(), sys.clone());
                let _ = tokio::task::spawn_blocking(move || me.sample(&sys)).await;
            }
        });
        let me = self.clone();
        self.o.rt.spawn(async move {
            let meter = Arc::new(Mutex::new(crate::usage::Meter::new(&me.dirs.data)));
            loop {
                // Öffnet jemand die Einzelheiten, kommen sie sofort und nicht erst mit der nächsten Messung.
                tokio::select! {
                    go = me.pause(2) => if !go { break },
                    () = me.usage_now.notified() => {}
                }
                // Schaut niemand hin, wird nichts gemessen und nichts geschickt.
                let (me, meter) = (me.clone(), meter.clone());
                let _ = tokio::task::spawn_blocking(move || {
                    if me.watched.load(Ordering::Relaxed) {
                        me.emit("system.usage", lock(&meter).read(me.usage_detail.load(Ordering::Relaxed)));
                    }
                })
                .await;
            }
        });
        let me = self.clone();
        self.o.rt.spawn(async move {
            while me.pause(20).await {
                let me = me.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    me.statistics_tick(now_ms());
                    me.pregen_tick(now_ms());
                    me.run_schedules(chrono::Local::now())
                })
                .await;
            }
        });
    }

    async fn pause(&self, secs: u64) -> bool {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        !self.shutting_down.load(Ordering::SeqCst)
    }

    fn running(&self) -> Vec<(String, Arc<Runtime>)> {
        lock(&self.runtimes)
            .iter()
            .filter(|(_, r)| r.proc.status() == Status::Running)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Misst CPU und Speicher der laufenden Server (100 % = ein voller Kern).
    pub fn sample(self: &Arc<Self>, sys: &Mutex<System>) {
        let live: Vec<_> = self
            .running()
            .into_iter()
            .filter_map(|(id, rt)| rt.proc.pid().map(|p| (id, rt, Pid::from_u32(p))))
            .collect();
        if live.is_empty() {
            return;
        }
        let pids: Vec<Pid> = live.iter().map(|l| l.2).collect();
        let mut s = lock(sys);
        s.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        for (id, rt, pid) in live {
            let Some(p) = s.process(pid) else { continue };
            let tps = lock(&rt.live).tps;
            let sample = Sample {
                t: now_ms(),
                cpu: (f64::from(p.cpu_usage()) * 10.0).round() / 10.0,
                ram_mb: p.memory() / 1_048_576,
                players: rt.proc.players().len(),
                tps,
            };
            push(&mut lock(&rt.stats), sample.clone());
            self.emit("servers.stats", json!({ "id": id, "sample": sample }));
        }
    }

    /// Fragt die TPS über RCON ab, also ohne Spur in der Konsole. Nur Paper und Purpur kennen den Befehl in dieser Form.
    async fn read_tps(self: &Arc<Self>) {
        for (id, rt) in self.running() {
            if !self.record(&id).is_ok_and(|r| ["paper", "purpur"].contains(&r.loader.as_str())) {
                continue;
            }
            let Some((port, pw)) = rt.rcon_access() else { continue };
            let Ok(t) = rcon::command(port, &pw, "tps", Duration::from_secs(4)).await else {
                continue;
            };
            let Some(v) = parse_tps(&t) else { continue };
            let warn = {
                let mut l = lock(&rt.live);
                l.tps = Some(v);
                l.low = if v < LOW_TPS { l.low + 1 } else { 0 };
                l.low == 3
            };
            if warn {
                self.log(
                    &id,
                    &rt,
                    &format!("[TRM-Craft] Warnung: Die TPS liegen seit längerem unter 15 ({v:.1})."),
                );
                self.emit("servers.lowTps", json!({ "id": id, "tps": v }));
            }
        }
    }

    // ---------- Smart-Start ----------
    /// Legt den Server schlafen, wenn lange niemand gespielt hat.
    pub fn check_idle(self: &Arc<Self>, now: Instant) {
        for (id, rt) in self.running() {
            let Some(r) = self.record(&id).ok().filter(smart) else {
                lock(&rt.live).empty_since = None;
                continue;
            };
            let wait = self
                .o
                .idle_override
                .unwrap_or_else(|| Duration::from_secs(u64::from(r.smart_start.idle_minutes) * 60));
            let busy = self.pregen_active(&id);
            let sleep = {
                let mut l = lock(&rt.live);
                if !rt.proc.players().is_empty() || l.online > 0 || busy {
                    l.empty_since = None;
                    false
                } else {
                    let since = *l.empty_since.get_or_insert(now);
                    let due = now.saturating_duration_since(since) >= wait;
                    if due {
                        l.empty_since = None;
                    }
                    due
                }
            };
            if sleep {
                let text = format!(
                    "[TRM-Craft] Smart-Start: {} Minuten ohne Spieler – der Server geht schlafen.",
                    r.smart_start.idle_minutes
                );
                self.log(&id, &rt, &text);
                let me = self.clone();
                self.o.rt.spawn_blocking(move || me.stop(&id));
            }
        }
    }

    /// Belegt den Port eines gestoppten Servers mit dem kleinen Wächter, der ihn beim ersten Beitritt weckt.
    pub(crate) async fn arm_sleep(self: &Arc<Self>, id: &str) {
        let Ok(r) = self.record(id) else { return };
        let rt = self.runtime(id);
        let mut slot = rt.sleeper.lock().await;
        if let Some(old) = slot.take() {
            old.close().await;
        }
        rt.sleeping.store(false, Ordering::SeqCst);
        let blocked = lock(&rt.live).starting || self.shutting_down.load(Ordering::SeqCst);
        if smart(&r) && !blocked && rt.proc.status() == Status::Stopped {
            let (me, i) = (self.clone(), id.to_string());
            let o = SleepOptions {
                host: "0.0.0.0".into(),
                port: r.port,
                motd: "💤 Server schläft – verbinde dich, um ihn zu wecken".into(),
                kick_text: "Der Server wacht gerade auf. Bitte in ca. einer Minute noch einmal verbinden.".into(),
                on_wake: Arc::new(move || {
                    let (me, i) = (me.clone(), i.clone());
                    let rt = me.o.rt.clone();
                    rt.spawn(async move { me.start_in_background(i, "Aufwecken fehlgeschlagen").await });
                }),
            };
            // Ist der Port belegt, gibt es eben keinen Schlafmodus.
            if let Ok(s) = SleepServer::listen(o).await {
                *slot = Some(s);
                rt.sleeping.store(true, Ordering::SeqCst);
                self.log(
                    id,
                    &rt,
                    "[TRM-Craft] Smart-Start: Der Server schläft und wacht beim ersten Beitritt auf.",
                );
            }
        }
        drop(slot);
        self.push_status(id);
    }

    pub(crate) async fn disarm_sleep(rt: &Runtime) {
        let mut slot = rt.sleeper.lock().await;
        if let Some(s) = slot.take() {
            s.close().await;
        }
        rt.sleeping.store(false, Ordering::SeqCst);
    }

    pub(crate) async fn arm_all(self: &Arc<Self>) {
        let ids: Vec<String> = lock(&self.file).servers.iter().filter(|r| smart(r)).map(|r| r.id.clone()).collect();
        for id in ids {
            self.arm_sleep(&id).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tps_with_color_codes() {
        assert_eq!(parse_tps("§6TPS from last 1m, 5m, 15m: §a*20.0§r, §a19.9, §a19.8"), Some(20.0));
        assert_eq!(
            parse_tps("\u{1b}[33mTPS from last 1m, 5m, 15m: \u{1b}[32m17.35\u{1b}[0m, 18, 19"),
            Some(17.35)
        );
        assert_eq!(parse_tps("Unknown command"), None);
    }
}
