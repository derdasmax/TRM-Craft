//! Statistik je Server und Tag (`.trm/statistik.json`): Laufzeit, Schlafzeit, Abstürze, Spielzeit. Bleibt auf diesem PC.

use crate::files::write_atomic;
use crate::servers::{bad, lock, now_ms, Servers};
use chrono::{DateTime, Datelike, Days, Duration as Span, Local, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use trm_core::process::Status;
use trm_remote::protocol::ApiError;

/// Länger zurück braucht sie niemand, und die Datei bleibt klein.
const KEEP_DAYS: u64 = 800;
/// War der PC im Ruhezustand, zählt die Lücke nicht als Laufzeit.
const MAX_STEP: u64 = 90_000;
const SAVE_MS: u64 = 5 * 60_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
struct Day {
    run_ms: u64,
    /// So lange hat der Server geschlafen (Smart-Start) und keinen Strom gebraucht.
    sleep_ms: u64,
    crashes: u32,
    peak: u32,
    /// Spielzeit aller Spieler je Stunde.
    hours: [u64; 24],
    players: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    version: u32,
    /// Ab hier sind Laufzeit und Abstürze bekannt; Spielzeiten davor stammen aus dem Spielerverlauf.
    since: u64,
    days: BTreeMap<NaiveDate, Day>,
}

struct Book {
    file: PathBuf,
    data: Data,
    saved: u64,
    dirty: bool,
}

fn local(ms: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(i64::try_from(ms).ok()?).single()
}

impl Data {
    /// Spielzeit eines Spielers, aufgeteilt auf Stunden und Tage (Ortszeit).
    fn play(&mut self, name: &str, start: u64, end: u64) {
        let (Some(mut t), Some(end)) = (local(start), local(end)) else {
            return;
        };
        for _ in 0..24 * 400 {
            if t >= end {
                break;
            }
            let next = (t + Span::seconds(3600 - i64::from(t.minute() * 60 + t.second()))).min(end);
            let ms = u64::try_from((next - t).num_milliseconds()).unwrap_or(0);
            let d = self.days.entry(t.date_naive()).or_default();
            d.hours[t.hour() as usize % 24] += ms;
            *d.players.entry(name.to_string()).or_default() += ms;
            t = next;
        }
    }
}

impl Book {
    fn open(file: PathBuf, sessions: impl FnOnce() -> Vec<(String, u64, u64)>, now: u64) -> Book {
        let old = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Data>(&b).ok());
        let data = old.unwrap_or_else(|| {
            let mut d = Data {
                version: 1,
                since: now,
                ..Data::default()
            };
            for (n, a, b) in sessions() {
                d.play(&n, a, b);
            }
            d
        });
        Book {
            file,
            data,
            saved: now,
            dirty: true,
        }
    }

    fn save(&mut self, now: u64) {
        self.saved = now;
        self.dirty = false;
        // Der Server-Ordner kann inzwischen im Papierkorb liegen; dann entsteht er hier nicht neu.
        let Some(dir) = self.file.parent().filter(|d| d.parent().is_some_and(Path::is_dir)) else {
            return;
        };
        if let Some(first) = local(now).and_then(|t| t.date_naive().checked_sub_days(Days::new(KEEP_DAYS))) {
            self.data.days = self.data.days.split_off(&first);
        }
        let _ = std::fs::create_dir_all(dir);
        if let Ok(t) = serde_json::to_vec(&self.data) {
            let _ = write_atomic(&self.file, &t);
        }
    }
}

#[derive(Default)]
pub(crate) struct Books {
    of: HashMap<String, Book>,
    last: u64,
    /// Höchste Zahl gleichzeitiger Spieler über alle Server.
    peaks: Option<BTreeMap<NaiveDate, u32>>,
}

/// Summen eines Zeitraums.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Total {
    run_ms: u64,
    sleep_ms: u64,
    crashes: u32,
    peak: u32,
    play_ms: u64,
    players: usize,
}

fn total(days: &[&Day]) -> Total {
    let mut names = BTreeSet::new();
    let mut t = Total::default();
    for d in days {
        t.run_ms += d.run_ms;
        t.sleep_ms += d.sleep_ms;
        t.crashes += d.crashes;
        t.peak = t.peak.max(d.peak);
        t.play_ms += d.hours.iter().sum::<u64>();
        names.extend(d.players.keys());
    }
    t.players = names.len();
    t
}

fn merge(into: &mut Day, d: &Day) {
    into.run_ms += d.run_ms;
    into.sleep_ms += d.sleep_ms;
    into.crashes += d.crashes;
    into.peak = into.peak.max(d.peak);
    for (a, b) in into.hours.iter_mut().zip(d.hours) {
        *a += b;
    }
    for (n, ms) in &d.players {
        *into.players.entry(n.clone()).or_default() += ms;
    }
}

impl Servers {
    fn book<'a>(self: &Arc<Self>, b: &'a mut Books, id: &str, now: u64) -> &'a mut Book {
        b.of.entry(id.to_string()).or_insert_with(|| {
            let rt = self.runtime(id);
            Book::open(
                self.server_dir(id).join(".trm/statistik.json"),
                || lock(&rt.tracker).all_sessions(),
                now,
            )
        })
    }

    fn peaks_file(&self) -> PathBuf {
        self.dirs.data.join("statistik.json")
    }

    /// Verbucht die Zeit seit dem letzten Aufruf (alle 20 Sekunden).
    pub(crate) fn statistics_tick(self: &Arc<Self>, now: u64) {
        let mut books = lock(&self.books);
        let last = std::mem::replace(&mut books.last, now);
        let step = now.saturating_sub(last);
        let Some(today) = local(now).map(|t| t.date_naive()) else { return };
        if last == 0 || step == 0 {
            return;
        }
        let known = step <= MAX_STEP;
        let ids: Vec<String> = lock(&self.file).servers.iter().map(|r| r.id.clone()).collect();
        books.of.retain(|k, _| ids.contains(k));
        let mut online = 0u32;
        for id in ids {
            let Some(rt) = lock(&self.runtimes).get(&id).cloned() else {
                continue;
            };
            let running = rt.proc.status() == Status::Running;
            let asleep = rt.sleeping.load(Ordering::SeqCst);
            if !running && !asleep {
                // Nach dem Stoppen einmal sichern.
                if let Some(b) = books.of.get_mut(&id).filter(|b| b.dirty) {
                    b.save(now);
                }
                continue;
            }
            let names = if running { rt.proc.players() } else { vec![] };
            let b = self.book(&mut books, &id, now);
            b.dirty = true;
            if known {
                for n in &names {
                    b.data.play(n, last, now);
                }
            }
            let d = b.data.days.entry(today).or_default();
            if known && running {
                d.run_ms += step;
            } else if known {
                d.sleep_ms += step;
            }
            let n = u32::try_from(names.len()).unwrap_or(0);
            d.peak = d.peak.max(n);
            online += n;
            if now.saturating_sub(b.saved) >= SAVE_MS {
                b.save(now);
            }
        }
        let file = self.peaks_file();
        let peaks = books.peaks.get_or_insert_with(|| {
            let t = std::fs::read(&file).unwrap_or_default();
            serde_json::from_slice(&t).unwrap_or_default()
        });
        if online > peaks.get(&today).copied().unwrap_or(0) {
            peaks.insert(today, online);
            if let Ok(t) = serde_json::to_vec(peaks) {
                let _ = write_atomic(&file, &t);
            }
        }
    }

    pub(crate) fn statistics_crash(self: &Arc<Self>, id: &str) {
        let now = now_ms();
        let Some(today) = local(now).map(|t| t.date_naive()) else { return };
        let mut books = lock(&self.books);
        let b = self.book(&mut books, id, now);
        b.data.days.entry(today).or_default().crashes += 1;
        b.save(now);
    }

    /// Beim Beenden der App.
    pub(crate) fn statistics_save(&self) {
        let now = now_ms();
        for b in lock(&self.books).of.values_mut().filter(|b| b.dirty) {
            b.save(now);
        }
    }

    /// `serverId` fehlt: alle Server zusammen.
    pub(crate) fn statistics(self: &Arc<Self>, a: &Value, now: u64) -> Result<Value, ApiError> {
        let span = a["days"].as_u64().unwrap_or(30);
        if !(1..=366).contains(&span) {
            return Err(bad("Der Zeitraum muss zwischen 1 und 366 Tagen liegen."));
        }
        let one = a["serverId"].as_str().filter(|s| !s.is_empty());
        let list: Vec<(String, String)> = match one {
            Some(id) => self.record(id).map(|r| vec![(r.id, r.name)])?,
            None => lock(&self.file).servers.iter().map(|r| (r.id.clone(), r.name.clone())).collect(),
        };
        let today = local(now)
            .map(|t| t.date_naive())
            .ok_or_else(|| bad("Die Uhr des PCs geht falsch."))?;
        let back = |n: u64| today.checked_sub_days(Days::new(n)).unwrap_or(today);
        let (from, before) = (back(span - 1), back(2 * span - 1));
        let mut books = lock(&self.books);
        let mut sum: BTreeMap<NaiveDate, Day> = BTreeMap::new();
        let mut servers = Vec::new();
        let mut since = now;
        for (id, name) in &list {
            let b = self.book(&mut books, id, now);
            since = since.min(b.data.since);
            for (k, d) in b.data.days.range(before..) {
                merge(sum.entry(*k).or_default(), d);
            }
            let t = total(&b.data.days.range(from..).map(|(_, d)| d).collect::<Vec<_>>());
            let mut v = json!(t);
            v["id"] = id.as_str().into();
            v["name"] = name.as_str().into();
            servers.push(v);
        }
        if one.is_none() {
            for (k, p) in books.peaks.iter().flatten() {
                if let Some(d) = sum.get_mut(k) {
                    d.peak = d.peak.max(*p);
                }
            }
        }
        drop(books);
        let now_days: Vec<&Day> = sum.range(from..).map(|(_, d)| d).collect();
        let old_days: Vec<&Day> = sum.range(before..from).map(|(_, d)| d).collect();
        let empty = Day::default();
        let (mut days, mut heat, mut count) = (Vec::new(), [[0u64; 24]; 7], [0u64; 7]);
        for i in (0..span).rev() {
            let k = back(i);
            let d = sum.get(&k).unwrap_or(&empty);
            let w = k.weekday().num_days_from_monday() as usize % 7;
            count[w] += 1;
            for (a, b) in heat[w].iter_mut().zip(d.hours) {
                *a += b;
            }
            days.push(
                json!({ "date": k.to_string(), "players": d.players.len(), "playMs": d.hours.iter().sum::<u64>(), "peak": d.peak,
                "runMs": d.run_ms, "sleepMs": d.sleep_ms, "crashes": d.crashes }),
            );
        }
        // Durchschnittlich gleichzeitig online, je Wochentag und Stunde.
        let heat: Vec<Vec<f64>> = heat
            .iter()
            .zip(count)
            .map(|(h, c)| {
                h.iter()
                    .map(|ms| (*ms as f64 / 3_600_000.0 / c.max(1) as f64 * 100.0).round() / 100.0)
                    .collect()
            })
            .collect();
        let mut who: BTreeMap<&str, (u64, u32)> = BTreeMap::new();
        for d in &now_days {
            for (n, ms) in &d.players {
                let e = who.entry(n).or_default();
                e.0 += ms;
                e.1 += 1;
            }
        }
        let mut who: Vec<_> = who.into_iter().collect();
        who.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
        Ok(json!({
            "from": from.to_string(), "to": today.to_string(), "since": since, "days": days, "heat": heat,
            "totals": total(&now_days), "previous": total(&old_days), "servers": servers,
            "players": who.iter().take(50).map(|(n, (ms, d))| json!({ "name": n, "playMs": ms, "days": d })).collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;

    const H: u64 = 3_600_000;

    fn at(day: u32, h: u32) -> u64 {
        let t = Local.with_ymd_and_hms(2026, 6, day, h, 0, 0).single().unwrap();
        u64::try_from(t.timestamp_millis()).unwrap()
    }

    #[test]
    fn sessions_split_at_midnight_and_fill_the_past() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("srv/.trm/statistik.json");
        let mut b = Book::open(f.clone(), || vec![("Max".into(), at(10, 23), at(11, 1))], at(11, 2));
        let day = |b: &Book, n| b.data.days[&NaiveDate::from_ymd_opt(2026, 6, n).unwrap()].clone();
        assert_eq!((day(&b, 10).players["Max"], day(&b, 11).players["Max"]), (H, H));
        assert_eq!((day(&b, 10).hours[23], day(&b, 11).hours[0]), (H, H));
        b.save(at(11, 2));
        assert!(!f.exists(), "gelöschter Server entsteht nicht neu");
        std::fs::create_dir_all(d.path().join("srv")).unwrap();
        b.save(at(11, 2));
        let again = Book::open(f, || panic!("nur beim ersten Mal"), at(12, 0));
        assert_eq!((again.data.since, again.data.days.len()), (at(11, 2), 2));
    }

    #[test]
    fn totals_heat_and_ranking() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, MockHttp::default());
        for id in ["a1", "b2"] {
            let rec = json!({ "id": id, "name": id, "loader": "paper", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
            a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
            std::fs::create_dir_all(a.servers.server_dir(id)).unwrap();
        }
        let now = at(20, 12);
        {
            let mut b = lock(&a.servers.books);
            let x = a.servers.book(&mut b, "a1", now);
            x.data.play("Max", at(20, 9), at(20, 11));
            x.data.play("Lena", at(20, 10), at(20, 11));
            x.data.days.get_mut(&NaiveDate::from_ymd_opt(2026, 6, 20).unwrap()).unwrap().run_ms = 3 * H;
            x.data.play("Alt", at(12, 10), at(12, 11));
            let y = a.servers.book(&mut b, "b2", now);
            y.data.play("Max", at(19, 9), at(19, 10));
        }
        let v = a.servers.statistics(&json!({ "days": 7 }), now).unwrap();
        assert_eq!(v["days"].as_array().unwrap().len(), 7);
        assert_eq!(
            (
                v["totals"]["playMs"].as_u64(),
                v["totals"]["players"].as_u64(),
                v["totals"]["runMs"].as_u64()
            ),
            (Some(4 * H), Some(2), Some(3 * H))
        );
        assert_eq!(v["previous"]["playMs"], H);
        assert_eq!(
            (
                v["players"][0]["name"].as_str(),
                v["players"][0]["playMs"].as_u64(),
                v["players"][0]["days"].as_u64()
            ),
            (Some("Max"), Some(3 * H), Some(2))
        );
        assert_eq!(v["heat"][5][10], 2.0, "Samstag um zehn waren zwei online");
        let only = a.servers.statistics(&json!({ "days": 7, "serverId": "b2" }), now).unwrap();
        assert_eq!(only["totals"]["playMs"], H);
        assert!(
            a.servers.statistics(&json!({ "days": 0 }), now).is_err() && a.servers.statistics(&json!({ "serverId": "weg" }), now).is_err()
        );
        a.servers.statistics_crash("a1");
        assert!(a.servers.server_dir("a1").join(".trm/statistik.json").exists());
    }
}
