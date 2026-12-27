//! Zeitpläne (`schedules.json`): Neustart, Backup, Befehl oder Durchsage in Abständen, täglich oder an Wochentagen.

use crate::files::write_atomic;
use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Spec {
    Interval {
        #[serde(rename = "everyMinutes")]
        every_minutes: u32,
    },
    Daily {
        time: String,
    },
    Weekly {
        days: Vec<u8>,
        time: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Action {
    Restart {
        #[serde(rename = "warnSeconds")]
        warn_seconds: u32,
    },
    Backup,
    Command {
        command: String,
    },
    Announce {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    #[serde(default)]
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub enabled: bool,
    pub spec: Spec,
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<u64>,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    tasks: Vec<Task>,
}

/// Liegt ein Termin länger zurück (PC war aus), fällt er aus und wird nicht nachgeholt.
const MAX_LATE_MS: u64 = 3_600_000;

fn hhmm(t: &str) -> Option<NaiveTime> {
    (t.len() == 5).then(|| NaiveTime::parse_from_str(t, "%H:%M").ok()).flatten()
}

fn validate(t: &Task) -> Result<(), String> {
    let e = |m: &str| Err(m.to_string());
    match &t.spec {
        Spec::Interval { every_minutes } if !(1..=60 * 24 * 7).contains(every_minutes) => {
            return e("Intervall muss zwischen 1 Minute und 7 Tagen liegen.")
        }
        Spec::Daily { time } if hhmm(time).is_none() => return e("Uhrzeit muss HH:MM sein."),
        Spec::Weekly { days, time } if hhmm(time).is_none() || days.is_empty() || days.iter().any(|d| *d > 6) => {
            return e("Ungültiger Wochenplan.")
        }
        _ => {}
    }
    if t.name.trim().is_empty() || t.name.chars().count() > 60 {
        return e("Name fehlt oder ist zu lang.");
    }
    match &t.action {
        Action::Restart { warn_seconds } if *warn_seconds > 600 => e("Vorwarnzeit muss zwischen 0 und 600 Sekunden liegen."),
        Action::Command { command } if command.trim().is_empty() || command.contains(['\r', '\n']) => e("Ungültiger Befehl."),
        Action::Announce { message } if message.trim().is_empty() => e("Nachricht fehlt."),
        _ => Ok(()),
    }
}

/// Nächster Termin nach `after` (Ortszeit; 0 = Sonntag wie in JavaScript).
pub fn next_run(spec: &Spec, after: DateTime<Local>) -> Option<DateTime<Local>> {
    let (time, days) = match spec {
        Spec::Interval { every_minutes } => return Some(after + chrono::Duration::minutes(i64::from(*every_minutes))),
        Spec::Daily { time } => (hhmm(time)?, None),
        Spec::Weekly { days, time } => (hhmm(time)?, Some(days)),
    };
    (0..=8).find_map(|n| {
        let day = after.date_naive().checked_add_days(Days::new(n))?;
        if days.is_some_and(|d| !d.contains(&(day.weekday().num_days_from_sunday() as u8))) {
            return None;
        }
        // Bei der Umstellung auf Sommerzeit gibt es 02:30 nicht; dann gilt eine Stunde später.
        let naive = day.and_time(time);
        let t = Local
            .from_local_datetime(&naive)
            .earliest()
            .or_else(|| Local.from_local_datetime(&(naive + chrono::Duration::hours(1))).earliest())?;
        (t > after).then_some(t)
    })
}

pub struct Schedules {
    file: PathBuf,
    tasks: Vec<Task>,
}

impl Schedules {
    pub fn open(file: PathBuf) -> Schedules {
        let tasks = match std::fs::read_to_string(&file) {
            Ok(t) => match serde_json::from_str::<serde_json::Value>(&t) {
                // Einzeln lesen: Ein ungültiger Eintrag darf die anderen nicht verdrängen.
                Ok(v) => v["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|t| serde_json::from_value(t.clone()).ok())
                    .collect(),
                Err(_) => {
                    let _ = std::fs::copy(&file, file.with_extension("json.kaputt"));
                    vec![]
                }
            },
            Err(_) => vec![],
        };
        Schedules { file, tasks }
    }

    fn save(&self) -> Result<(), String> {
        let t = serde_json::to_vec_pretty(&File { tasks: self.tasks.clone() }).map_err(|e| e.to_string())?;
        write_atomic(&self.file, &t).map_err(|e| format!("Zeitpläne konnten nicht gespeichert werden: {e}"))
    }

    pub fn list(&self) -> &[Task] {
        &self.tasks
    }

    pub fn upsert(&mut self, mut t: Task, now: u64, new_id: String) -> Result<Task, String> {
        validate(&t)?;
        if t.id.is_empty() {
            t.id = new_id;
        }
        match self.tasks.iter_mut().find(|x| x.id == t.id) {
            Some(old) => {
                // Wird der Rhythmus geändert oder die Aufgabe wieder eingeschaltet, zählt die Zeit ab jetzt.
                t.last_run = if old.spec != t.spec || (t.enabled && !old.enabled) {
                    Some(now)
                } else {
                    old.last_run
                };
                *old = t.clone();
            }
            None => {
                t.last_run = Some(now);
                self.tasks.push(t.clone());
            }
        }
        self.save()?;
        Ok(t)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.tasks.retain(|t| t.id != id);
        self.save()
    }

    pub fn remove_server(&mut self, server: &str) -> Result<(), String> {
        let n = self.tasks.len();
        self.tasks.retain(|t| t.server_id != server);
        if self.tasks.len() == n {
            return Ok(());
        }
        self.save()
    }

    /// Fällige Aufgaben. Sie gelten damit als ausgeführt.
    pub fn due(&mut self, now: DateTime<Local>) -> Vec<Task> {
        let ms = now.timestamp_millis().max(0) as u64;
        let mut out = Vec::new();
        let mut changed = false;
        for t in self.tasks.iter_mut().filter(|t| t.enabled) {
            let Some(last) = t.last_run.filter(|l| *l <= ms) else {
                // Noch nie gelaufen oder die Uhr wurde zurückgestellt: ab jetzt zählen.
                t.last_run = Some(ms);
                changed = true;
                continue;
            };
            let Some(from) = Local.timestamp_millis_opt(last as i64).single() else {
                continue;
            };
            let Some(at) = next_run(&t.spec, from).filter(|d| *d <= now) else {
                continue;
            };
            t.last_run = Some(ms);
            changed = true;
            if ms.saturating_sub(at.timestamp_millis().max(0) as u64) <= MAX_LATE_MS {
                out.push(t.clone());
            }
        }
        if changed {
            if let Err(e) = self.save() {
                eprintln!("TRM-Craft: {e}");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(d: u32, h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 6, d, h, m, 0).unwrap()
    }
    fn task(spec: Spec) -> Task {
        Task {
            id: String::new(),
            server_id: "a".into(),
            name: "Test".into(),
            enabled: true,
            spec,
            action: Action::Backup,
            last_run: None,
        }
    }

    #[test]
    fn next_dates() {
        let daily = Spec::Daily { time: "04:00".into() };
        assert_eq!(next_run(&daily, at(1, 3, 59)), Some(at(1, 4, 0)));
        assert_eq!(next_run(&daily, at(1, 4, 0)), Some(at(2, 4, 0)));
        // 1. Juni 2026 ist ein Montag; 0 = Sonntag.
        let weekly = Spec::Weekly {
            days: vec![0],
            time: "10:00".into(),
        };
        assert_eq!(next_run(&weekly, at(1, 0, 0)), Some(at(7, 10, 0)));
    }

    #[test]
    fn runs_once_and_skips_missed_dates() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("schedules.json");
        let mut s = Schedules::open(f.clone());
        let t0 = at(1, 3, 0);
        s.upsert(
            task(Spec::Daily { time: "04:00".into() }),
            t0.timestamp_millis() as u64,
            "x1".into(),
        )
        .unwrap();
        assert!(s.due(at(1, 3, 30)).is_empty());
        assert_eq!(s.due(at(1, 4, 1)).len(), 1);
        assert!(s.due(at(1, 4, 2)).is_empty());
        let mut s = Schedules::open(f);
        assert!(s.due(at(3, 12, 0)).is_empty(), "acht Stunden zu spät: ausfallen lassen");
        assert_eq!(s.due(at(4, 4, 0)).len(), 1);
    }

    #[test]
    fn invalid_tasks_are_refused_and_the_json_shape_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Schedules::open(d.path().join("s.json"));
        for spec in [
            Spec::Interval { every_minutes: 0 },
            Spec::Daily { time: "24:00".into() },
            Spec::Daily { time: "4:00".into() },
            Spec::Weekly {
                days: vec![7],
                time: "10:00".into(),
            },
        ] {
            assert!(s.upsert(task(spec), 0, "i".into()).is_err());
        }
        let j = r#"{"id":"","serverId":"a","name":"N","enabled":true,"spec":{"kind":"interval","everyMinutes":5},"action":{"type":"restart","warnSeconds":30}}"#;
        let t = s.upsert(serde_json::from_str(j).unwrap(), 7, "neu".into()).unwrap();
        let v = serde_json::to_value(t).unwrap();
        assert_eq!((v["id"].as_str(), v["lastRun"].as_u64()), (Some("neu"), Some(7)));
        assert_eq!(v["action"]["warnSeconds"], 30);
        s.remove_server("a").unwrap();
        assert!(s.list().is_empty());
    }
}
