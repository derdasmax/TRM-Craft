//! Gesundheitsampel und Benchmark.

use crate::problems::{memory, Problem};
use crate::servers::{err, internal, lock, now_ms, random_hex};
use crate::{backups, App};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::fs;
use std::hint::black_box;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use trm_core::process::Status;
use trm_errors::Severity;
use trm_remote::protocol::{ApiError, ErrorCode};

const DAY: u64 = 86_400_000;

#[derive(Default)]
pub struct HealthInput<'a> {
    pub running: bool,
    pub crashed: bool,
    pub tps: Option<f64>,
    pub ram_percent: Option<f64>,
    pub problems: &'a [Problem],
    pub last_backup: Option<u64>,
    pub keep: u64,
    pub now: u64,
}

/// Grün, gelb oder rot, jeweils mit Begründung.
pub fn health(i: &HealthInput) -> Value {
    let mut r: Vec<(&str, String)> = Vec::new();
    if i.crashed {
        r.push(("fail", "Der Server ist abgestürzt.".into()));
    }
    let open: Vec<_> = i.problems.iter().filter(|p| p.status == "open").collect();
    let bad: Vec<_> = open.iter().filter(|p| p.severity <= Severity::Error).collect();
    let warn: Vec<_> = open.iter().filter(|p| p.severity == Severity::Warn).collect();
    if let Some(p) = bad.first() {
        let (n, more) = (bad.len(), bad.len() > 1);
        r.push((
            "fail",
            format!(
                "{n} Problem{} offen: {}{}",
                if more { "e" } else { "" },
                p.title,
                if more { " u. a." } else { "" }
            ),
        ));
    } else if let Some(p) = warn.first() {
        let n = warn.len();
        r.push(("warn", format!("{n} Warnung{} offen: {}", if n > 1 { "en" } else { "" }, p.title)));
    }
    if let Some(t) = i.tps.filter(|_| i.running) {
        r.push(match t {
            t if t < 12.0 => ("fail", format!("Sehr niedrige TPS ({t:.1} von 20): Der Server ruckelt stark.")),
            t if t < 17.0 => ("warn", format!("Die TPS sind etwas niedrig ({t:.1} von 20).")),
            t => ("ok", format!("TPS gut ({t:.1}).")),
        });
    }
    if let Some(p) = i.ram_percent.filter(|_| i.running) {
        r.push(match p {
            p if p >= 95.0 => ("fail", format!("Der Arbeitsspeicher ist fast voll ({p:.0} %).")),
            p if p >= 85.0 => ("warn", format!("Der Arbeitsspeicher ist ziemlich voll ({p:.0} %).")),
            p => ("ok", format!("Arbeitsspeicher in Ordnung ({p:.0} %).")),
        });
    }
    let days = i.last_backup.map(|t| i.now.saturating_sub(t) / DAY);
    r.push(match days {
        _ if i.keep == 0 => ("warn", "Backups sind ausgeschaltet.".into()),
        None => ("warn", "Es gibt noch kein Backup.".into()),
        Some(d) if d >= 7 => ("warn", format!("Das letzte Backup ist {d} Tage alt.")),
        Some(_) => ("ok", "Es gibt ein aktuelles Backup.".into()),
    });
    let has = |l: &str| r.iter().any(|x| x.0 == l);
    let (level, label) = if has("fail") {
        ("red", "Achtung")
    } else if has("warn") {
        ("yellow", "Beobachten")
    } else if !i.running && open.is_empty() {
        ("grey", "Gestoppt")
    } else {
        ("green", "Gesund")
    };
    let reasons: Vec<Value> = r.iter().map(|(l, t)| json!({ "level": l, "text": t })).collect();
    json!({ "level": level, "label": label, "reasons": reasons })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub cpu_single: f64,
    pub cpu_multi: f64,
    pub cores: usize,
    pub ram_total_gb: f64,
    pub ram_free_gb: f64,
    pub ram_speed: f64,
    #[serde(rename = "diskWriteMBs")]
    pub disk_write: f64,
    #[serde(rename = "diskReadMBs")]
    pub disk_read: f64,
    pub upload_mbit: Option<f64>,
    pub ping_ms: Option<u64>,
}

/// So viele Millionen Schritte/s schafft ein Kern eines durchschnittlichen modernen Laptops (etwa 4,7 GHz, 6 Takte je Schritt).
/// Das entspricht 60 von 100 Punkten.
const REFERENCE: f64 = 780.0;

/// Aus Messwerten verständliche Aussagen machen.
pub fn evaluate(m: &Metrics, at: u64) -> Value {
    let single = (m.cpu_single / REFERENCE * 60.0).round().min(100.0);
    let players = |div: f64, min: f64| (single / div).round().max(min);
    // Etwa 0,8 Mbit/s je Spieler; gemessene Null heißt trotzdem mindestens ein Spieler.
    let net = m.upload_mbit.map_or(f64::INFINITY, |u| (u / 0.8).floor().max(1.0));
    let plain = [players(9.0, 2.0).min(net), players(6.0, 2.0).min(net)];
    let modded = [players(16.0, 1.0).min(net), players(11.0, 2.0).min(net)];
    let vanilla = match m.ram_total_gb {
        g if g >= 15.0 => 4096,
        g if g >= 7.0 => 3072,
        _ => 2048,
    };
    let big = if m.ram_total_gb >= 15.0 { 8192.0 } else { 6144.0 };
    let mod_ram = ((m.ram_total_gb * 1024.0 * 0.6 / 512.0).floor() * 512.0).min(big);
    let up = m.upload_mbit.unwrap_or(f64::INFINITY);
    let mut issues = [
        ("Der Prozessor (ein Kern)", if single < 35.0 { 100.0 - single } else { 0.0 }),
        ("Die Festplatte", if m.disk_write < 60.0 { 80.0 } else { 0.0 }),
        (
            "Der Upload",
            if up < 5.0 {
                90.0
            } else if up < 10.0 {
                50.0
            } else {
                0.0
            },
        ),
        ("Der Arbeitsspeicher", if m.ram_total_gb < 7.0 { 85.0 } else { 0.0 }),
    ];
    issues.sort_by(|a, b| b.1.total_cmp(&a.1));
    let bottleneck = if issues[0].1 > 0.0 {
        format!("{} ist der Flaschenhals.", issues[0].0)
    } else {
        "Kein klarer Flaschenhals: Dein PC ist ausgewogen.".into()
    };
    let mut advice: Vec<String> = Vec::new();
    let mut say = |yes: bool, t: &str| {
        if yes {
            advice.push(t.into());
        }
    };
    say(
        single < 45.0,
        "Nimm Paper (oder Purpur) statt Vanilla: Es braucht deutlich weniger Prozessor.",
    );
    say(single < 45.0, "Sichtweite auf 8 und Simulationsdistanz auf 6 stellen.");
    say(
        single < 45.0,
        "Installiere Performance-Mods: Lithium und FerriteCore (Fabric) oder Spark zum Messen.",
    );
    say((45.0..70.0).contains(&single), "Paper statt Vanilla spart spürbar Leistung.");
    say((45.0..70.0).contains(&single), "Sichtweite 8 bis 10 reicht für die meisten.");
    say(
        up < 10.0,
        &format!("Der Upload ({up:.1} Mbit/s) begrenzt die Spielerzahl. Mehr als etwa {net} Spieler gleichzeitig werden ruckeln."),
    );
    say(
        m.disk_write < 60.0,
        "Die Festplatte ist langsam. Lege den Server auf eine SSD, das beschleunigt Start und Speichern.",
    );
    say(
        m.ram_total_gb < 7.0,
        "Mit weniger als 8 GB RAM bleib bei kleinen Servern ohne viele Mods.",
    );
    say(
        m.ram_free_gb < 2.0,
        "Gerade ist wenig RAM frei. Schließe Programme vor dem Start (Browser, Spiele).",
    );
    say(
        m.cores < 4,
        "Ein Prozessor mit wenigen Kernen: Betreibe nicht mehrere Server gleichzeitig.",
    );
    if advice.is_empty() {
        advice.push("Dein PC ist gut geeignet. Für mehr Spieler hilft vor allem ein guter Upload.".into());
    }
    let score = (single * 0.6 + (m.disk_write / 5.0).min(20.0) + m.ram_total_gb.min(16.0) * 1.25)
        .min(100.0)
        .round() as u32;
    let [pl, ph] = plain.map(|x| x as u32);
    let [ml, mh] = modded.map(|x| x as u32);
    json!({
        "id": format!("b-{at}"), "at": at, "metrics": m, "playersPlain": [pl, ph], "playersModpack": [ml, mh],
        "summary": format!("Dein PC schafft etwa {pl}–{ph} Spieler auf Vanilla/Paper und {ml}–{mh} auf einem großen Modpack."),
        "ramVanillaMb": vanilla, "ramModdedMb": mod_ram as u32, "bottleneck": bottleneck, "advice": advice, "score": score
    })
}

/// Millionen einfacher Rechenschritte pro Sekunde über alle Threads. Jeder Schritt hängt vom vorigen ab, misst also den Takt eines Kerns.
fn cpu(threads: usize, time: Duration) -> f64 {
    let one = move || {
        let start = Instant::now();
        let (mut n, mut x) = (0u64, 1u32);
        while start.elapsed() < time {
            for _ in 0..200_000 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                x ^= x >> 13;
            }
            n += 200_000;
        }
        black_box(x);
        n as f64 / start.elapsed().as_secs_f64() / 1e6
    };
    let all: Vec<_> = (0..threads).map(|_| std::thread::spawn(one)).collect();
    all.into_iter().filter_map(|t| t.join().ok()).sum()
}

fn ram(time: Duration) -> f64 {
    let a = vec![1u8; 64 << 20];
    let mut b = vec![0u8; 64 << 20];
    let (start, mut n) = (Instant::now(), 0u64);
    while start.elapsed() < time {
        b.copy_from_slice(black_box(&a));
        black_box(&b);
        n += a.len() as u64;
    }
    n as f64 / 1_073_741_824.0 / start.elapsed().as_secs_f64()
}

fn disk(dir: &Path, mb: usize) -> std::io::Result<(f64, f64)> {
    fs::create_dir_all(dir)?;
    let f = dir.join("benchmark.tmp");
    // Zufall, damit Laufwerke mit Kompression nicht schummeln können.
    let mut block = vec![0u8; 1 << 20];
    getrandom::fill(&mut block).map_err(|e| std::io::Error::other(e.to_string()))?;
    let run = || {
        let mut o = fs::File::create(&f)?;
        let t = Instant::now();
        for _ in 0..mb {
            o.write_all(&block)?;
        }
        o.sync_all()?;
        let w = mb as f64 / t.elapsed().as_secs_f64();
        drop(o);
        let mut i = fs::File::open(&f)?;
        let mut buf = vec![0u8; 1 << 20];
        let t = Instant::now();
        while i.read(&mut buf)? > 0 {}
        Ok((w, mb as f64 / t.elapsed().as_secs_f64()))
    };
    let r = run();
    let _ = fs::remove_file(&f);
    let _ = fs::remove_dir(dir);
    r
}

impl App {
    pub(crate) fn health_all(&self) -> Value {
        let recs = lock(&self.servers.file).servers.clone();
        let mut out = Map::new();
        for r in recs {
            let st = self.servers.status_of(&r.id);
            let last = self.servers.last_sample(&r.id);
            let problems = self.problem_list(&r.id);
            let last_backup = self
                .servers
                .backup_dir(&r)
                .ok()
                .and_then(|d| backups::list(&d).iter().map(|b| b.created).max());
            let h = health(&HealthInput {
                running: st == Status::Running,
                crashed: st == Status::Crashed,
                tps: last.as_ref().and_then(|s| s.tps),
                ram_percent: last.map(|s| s.ram_mb as f64 / f64::from(r.ram_mb.max(1)) * 100.0),
                problems: &problems,
                last_backup,
                keep: r.extra.get("backup").and_then(|b| b["keep"].as_u64()).unwrap_or(10),
                now: now_ms(),
            });
            out.insert(r.id, h);
        }
        out.into()
    }

    pub(crate) fn bench_history(&self) -> Vec<Value> {
        let t = fs::read_to_string(self.dirs.data.join("benchmarks.json")).unwrap_or_default();
        serde_json::from_str(&t).unwrap_or_default()
    }

    pub(crate) fn bench_run(&self, network: bool) -> Result<Value, ApiError> {
        if self.servers.active_count() > 0 {
            return Err(err(
                ErrorCode::Conflict,
                "Stoppe zuerst alle Server: Sie würden das Ergebnis verfälschen (und der Benchmark bremst sie aus).",
            ));
        }
        let Ok(_one) = self.bench_lock.try_lock() else {
            return Err(err(ErrorCode::Conflict, "Der Benchmark läuft schon."));
        };
        let step = |s: &str, p: u32| self.servers.emit("bench.progress", json!({ "step": s, "percent": p }));
        let sec = self.servers.o.second;
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        step("Ein Kern wird gemessen …", 5);
        let cpu_single = cpu(1, sec * 3);
        step("Alle Kerne werden gemessen …", 25);
        let cpu_multi = cpu(cores, sec * 3);
        step("Arbeitsspeicher wird gemessen …", 45);
        let ram_speed = ram(sec * 3 / 2);
        step("Festplatte wird gemessen …", 60);
        let mb = if sec < Duration::from_secs(1) { 4 } else { 128 };
        let (disk_write, disk_read) =
            disk(&self.dirs.data.join("bench-tmp"), mb).map_err(|e| internal(format!("Die Festplatte ließ sich nicht messen: {e}")))?;
        step("Upload wird gemessen …", 75);
        let upload_mbit = network.then(|| self.upload_mbit()).flatten();
        step("Verbindung zu playit wird gemessen …", 92);
        let ping_ms = network.then(|| self.playit_ping()).flatten();
        let (total, free) = memory();
        let m = Metrics {
            cpu_single,
            cpu_multi,
            cores,
            ram_total_gb: total as f64 / 1024.0,
            ram_free_gb: free as f64 / 1024.0,
            ram_speed,
            disk_write,
            disk_read,
            upload_mbit,
            ping_ms,
        };
        let r = evaluate(&m, now_ms());
        let mut all = self.bench_history();
        all.push(r.clone());
        let keep = &all[all.len().saturating_sub(20)..];
        crate::files::write_atomic(&self.dirs.data.join("benchmarks.json"), json!(keep).to_string().as_bytes()).map_err(internal)?;
        step("Fertig", 100);
        Ok(r)
    }

    fn upload_mbit(&self) -> Option<f64> {
        let body = random_hex(3 << 20);
        let t = Instant::now();
        let h = [("content-type", "application/octet-stream")];
        let r = self
            .servers
            .o
            .http
            .request("POST", "https://speed.cloudflare.com/__up", &h, Some(&body));
        matches!(r, Ok((200..=299, _))).then(|| body.len() as f64 * 8.0 / 1e6 / t.elapsed().as_secs_f64())
    }

    fn playit_ping(&self) -> Option<u64> {
        let mut t = Vec::new();
        for _ in 0..3 {
            let s = Instant::now();
            self.servers.o.http.request("HEAD", "https://api.playit.gg", &[], None).ok()?;
            t.push(s.elapsed().as_millis() as u64);
        }
        t.sort_unstable();
        t.get(1).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(i: HealthInput) -> String {
        health(&HealthInput {
            now: 100 * DAY,
            keep: 5,
            ..i
        })["level"]
            .as_str()
            .unwrap()
            .into()
    }

    #[test]
    fn traffic_light() {
        let fresh = Some(99 * DAY + 1);
        assert_eq!(
            level(HealthInput {
                last_backup: fresh,
                ..Default::default()
            }),
            "grey"
        );
        assert_eq!(
            level(HealthInput {
                running: true,
                tps: Some(20.0),
                ram_percent: Some(50.0),
                last_backup: fresh,
                ..Default::default()
            }),
            "green"
        );
        assert_eq!(
            level(HealthInput {
                running: true,
                tps: Some(16.0),
                last_backup: fresh,
                ..Default::default()
            }),
            "yellow"
        );
        assert_eq!(
            level(HealthInput {
                running: true,
                tps: Some(5.0),
                last_backup: fresh,
                ..Default::default()
            }),
            "red"
        );
        assert_eq!(
            level(HealthInput {
                crashed: true,
                last_backup: fresh,
                ..Default::default()
            }),
            "red"
        );
        assert_eq!(
            level(HealthInput {
                last_backup: Some(80 * DAY),
                ..Default::default()
            }),
            "yellow"
        );
        assert_eq!(level(HealthInput::default()), "yellow");
    }

    #[test]
    fn benchmark_texts() {
        let m = Metrics {
            cpu_single: 780.0,
            cpu_multi: 5000.0,
            cores: 8,
            ram_total_gb: 15.6,
            ram_free_gb: 9.0,
            ram_speed: 10.0,
            disk_write: 900.0,
            disk_read: 1500.0,
            upload_mbit: Some(40.0),
            ping_ms: Some(20),
        };
        let r = evaluate(&m, 1);
        assert_eq!(r["playersPlain"], json!([7, 10]));
        assert_eq!(r["ramVanillaMb"], 4096);
        assert!(r["bottleneck"].as_str().unwrap().starts_with("Kein klarer"));
        let r = evaluate(
            &Metrics {
                upload_mbit: Some(3.0),
                ..m
            },
            1,
        );
        assert_eq!(r["bottleneck"], "Der Upload ist der Flaschenhals.");
        assert_eq!(r["playersPlain"], json!([3, 3]));
        assert_eq!(r["metrics"]["diskWriteMBs"], 900.0);
    }
}
