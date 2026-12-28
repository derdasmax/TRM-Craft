//! Spieler: Verlauf und Spielzeit je Server (`.trm/players.json`, Format der Electron-Version), Aktionen, Positionen.

use crate::files::write_atomic;
use chrono::{DateTime, Datelike, Duration as Span, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Rec {
    first_seen: u64,
    last_seen: u64,
    sessions: u64,
    play_ms: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    version: u32,
    players: BTreeMap<String, Rec>,
    sessions: BTreeMap<String, Vec<(u64, u64)>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub online: bool,
    pub first_seen: u64,
    pub last_seen: u64,
    pub sessions: u64,
    pub play_ms: u64,
}

pub struct Tracker {
    file: PathBuf,
    data: Data,
    online: BTreeMap<String, u64>,
}

impl Tracker {
    pub fn open(file: PathBuf) -> Tracker {
        let mut data: Data = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        data.version = 1;
        Tracker {
            file,
            data,
            online: BTreeMap::new(),
        }
    }

    fn save(&self) {
        // Der Server-Ordner kann inzwischen im Papierkorb liegen; dann entsteht er hier nicht neu.
        let Some(dir) = self.file.parent().filter(|d| d.parent().is_some_and(std::path::Path::is_dir)) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        if let Ok(t) = serde_json::to_vec(&self.data) {
            if let Err(e) = write_atomic(&self.file, &t) {
                eprintln!("TRM-Craft: Spielerverlauf nicht gespeichert: {e}");
            }
        }
    }

    /// Übernimmt, wer jetzt online ist, und verbucht Beitritte und Abgänge.
    pub fn sync(&mut self, now_online: &[String], now: u64) {
        let left: Vec<String> = self.online.keys().filter(|n| !now_online.contains(n)).cloned().collect();
        let joined: Vec<&String> = now_online.iter().filter(|n| !self.online.contains_key(*n)).collect();
        if left.is_empty() && joined.is_empty() {
            return;
        }
        for n in left {
            let Some(start) = self.online.remove(&n) else { continue };
            let Some(r) = self.data.players.get_mut(&n) else { continue };
            r.play_ms += now.saturating_sub(start);
            r.last_seen = now;
            if now.saturating_sub(start) >= 1000 {
                let log = self.data.sessions.entry(n).or_default();
                log.push((start, now));
                let extra = log.len().saturating_sub(300);
                log.drain(..extra);
            }
        }
        for n in joined {
            let r = self.data.players.entry(n.clone()).or_insert_with(|| Rec {
                first_seen: now,
                ..Rec::default()
            });
            r.sessions += 1;
            r.last_seen = now;
            self.online.insert(n.clone(), now);
        }
        self.save();
    }

    pub fn list(&self, now: u64) -> Vec<Entry> {
        let mut v: Vec<Entry> = self
            .data
            .players
            .iter()
            .map(|(n, r)| {
                let start = self.online.get(n);
                Entry {
                    name: n.clone(),
                    online: start.is_some(),
                    first_seen: r.first_seen,
                    last_seen: if start.is_some() { now } else { r.last_seen },
                    sessions: r.sessions,
                    play_ms: r.play_ms + start.map_or(0, |s| now.saturating_sub(*s)),
                }
            })
            .collect();
        v.sort_by(|a, b| b.online.cmp(&a.online).then(b.last_seen.cmp(&a.last_seen)));
        v
    }

    /// Alle beendeten Sitzungen, für die Statistik der Vergangenheit.
    pub(crate) fn all_sessions(&self) -> Vec<(String, u64, u64)> {
        let s = self.data.sessions.iter();
        s.flat_map(|(n, l)| l.iter().map(|(a, b)| (n.clone(), *a, *b))).collect()
    }

    pub fn profile(&self, name: &str, now: u64) -> Option<Value> {
        let all = self.list(now);
        let entry = all.iter().find(|e| e.name == name)?;
        let none = Vec::new();
        let log = self.data.sessions.get(name).unwrap_or(&none);
        let (mut hours, mut days) = ([0f64; 24], [0f64; 7]);
        for (a, b) in log {
            spread(*a, *b, &mut hours, &mut days);
        }
        let lens: Vec<u64> = log.iter().map(|(a, b)| b.saturating_sub(*a)).collect();
        let total: u64 = all.iter().map(|e| e.play_ms).sum();
        let sum: u64 = lens.iter().sum();
        let round = |v: &[f64]| v.iter().map(|x| x.round() as u64).collect::<Vec<_>>();
        Some(json!({
            "entry": entry,
            "avgMs": sum.checked_div(lens.len() as u64).unwrap_or(0),
            "longestMs": lens.iter().max().unwrap_or(&0),
            "share": if total > 0 { entry.play_ms as f64 / total as f64 } else { 0.0 },
            "rank": 1 + all.iter().filter(|e| e.play_ms > entry.play_ms).count(),
            "byHour": round(&hours),
            "byWeekday": round(&days),
            "recent": log.iter().rev().take(12).map(|(s, e)| json!({ "start": s, "end": e })).collect::<Vec<_>>(),
        }))
    }
}

/// Zerlegt eine Sitzung in Minuten je Stunde und Wochentag (Ortszeit, Montag zuerst).
fn spread(start: u64, end: u64, hours: &mut [f64; 24], days: &mut [f64; 7]) {
    let at = |ms: u64| i64::try_from(ms).ok().and_then(|m| Local.timestamp_millis_opt(m).single());
    let (Some(mut t), Some(end)) = (at(start), at(end)) else { return };
    // Eine Sitzung über Monate wäre ein Fehler in der Datei; die Schleife bleibt trotzdem begrenzt.
    for _ in 0..24 * 400 {
        if t >= end {
            break;
        }
        let into: DateTime<Local> = t + Span::seconds(3600 - i64::from(t.minute() * 60 + t.second()));
        let next = into.min(end);
        let min = (next - t).num_milliseconds() as f64 / 60_000.0;
        hours[t.hour() as usize % 24] += min;
        days[t.weekday().num_days_from_monday() as usize % 7] += min;
        t = next;
    }
}

fn name_ok(n: &str, spaces: bool) -> bool {
    (1..=32).contains(&n.len())
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || spaces && c == ' ')
}

/// Baut den Konsolenbefehl für eine Aktion. Namen und Texte werden streng geprüft, damit niemand weitere Befehle einschleust.
/// `loader`: Mojangs Bedrock-Server kennt andere Befehle als alle übrigen, PocketMine nur dessen Namen mit Leerzeichen.
pub fn action(loader: &str, action: &str, name: &str, arg: Option<&str>) -> Result<String, String> {
    let (bedrock, spaces) = (loader == "bedrock", matches!(loader, "bedrock" | "pocketmine"));
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .trim()
            .chars()
            .take(200)
            .collect()
    };
    if action == "say" {
        let m = clean(name);
        return if m.is_empty() {
            Err("Nachricht ist leer.".into())
        } else {
            Ok(format!("say {m}"))
        };
    }
    if !name_ok(name, spaces) || name.trim().is_empty() {
        return Err("Ungültiger Spielername.".into());
    }
    let quote = |n: &str| if n.contains(' ') { format!("\"{n}\"") } else { n.to_string() };
    let t = quote(name);
    let reason = arg
        .map(clean)
        .filter(|a| !a.is_empty())
        .map(|a| format!(" {a}"))
        .unwrap_or_default();
    let list = if bedrock { "allowlist" } else { "whitelist" };
    Ok(match action {
        "kick" => format!("kick {t}{reason}"),
        // Bedrock kennt keinen Bann-Befehl.
        "ban" if bedrock => format!("kick {t}{reason}"),
        "ban" => format!("ban {t}{reason}"),
        "pardon" if bedrock => return Err("Bedrock-Server kennen keinen Bann.".into()),
        "pardon" => format!("pardon {t}"),
        "op" => format!("op {t}"),
        "deop" => format!("deop {t}"),
        "whitelistAdd" => format!("{list} add {t}"),
        "whitelistRemove" => format!("{list} remove {t}"),
        "gamemode" => match arg {
            Some(m @ ("survival" | "creative" | "adventure" | "spectator")) => format!("gamemode {m} {t}"),
            _ => return Err("Ungültiger Spielmodus.".into()),
        },
        "tp" => match arg {
            Some(a) if name_ok(a, spaces) => format!("tp {t} {}", quote(a)),
            _ => return Err("Ungültiges Teleport-Ziel.".into()),
        },
        _ => return Err("Unbekannte Aktion.".into()),
    })
}

/// Koordinaten aus der Antwort auf `data get entity <Name> Pos`.
pub fn parse_pos(text: &str) -> Option<[f64; 3]> {
    let inner = text.rsplit_once('[')?.1.split_once(']')?.0;
    let v: Vec<f64> = inner
        .split(',')
        .map(|p| {
            p.trim()
                .trim_end_matches(['d', 'D', 'f', 'F'])
                .parse()
                .ok()
                .filter(|x: &f64| x.is_finite())
        })
        .collect::<Option<_>>()?;
    v.try_into().ok()
}

/// Welt aus der Antwort auf `data get entity <Name> Dimension`.
pub fn parse_dimension(text: &str) -> String {
    let last = text.split_whitespace().last().unwrap_or("").trim_matches('"');
    let ok = last.contains(':') && last.chars().all(|c| c.is_ascii_alphanumeric() || "_:./-".contains(c)) && !last.ends_with(':');
    if ok {
        last.strip_prefix("minecraft:").unwrap_or(last).to_string()
    } else {
        "overworld".into()
    }
}

/// Darf der Name in einen RCON-Befehl?
pub fn queryable(name: &str) -> bool {
    name_ok(name, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_sessions_and_reads_them_back() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(".trm/players.json");
        let mut t = Tracker::open(f.clone());
        let at = |h| Local.with_ymd_and_hms(2026, 3, 2, h, 30, 0).unwrap().timestamp_millis() as u64;
        t.sync(&["Alex".into(), "Steve".into()], at(10));
        t.sync(&["Steve".into()], at(12));
        assert!(t.list(at(13))[0].online);
        t.sync(&[], at(11) + 3_600_000);
        let t = Tracker::open(f);
        let p = t.profile("Alex", at(14)).unwrap();
        assert_eq!(p["entry"]["playMs"], 7_200_000);
        assert_eq!(
            (p["byHour"][10].as_u64(), p["byHour"][11].as_u64(), p["byHour"][12].as_u64()),
            (Some(30), Some(60), Some(30))
        );
        assert_eq!(p["byWeekday"][0], 120, "2. März 2026 ist ein Montag");
        assert_eq!(p["longestMs"], 7_200_000);
        assert!(t.profile("Niemand", 0).is_none());
    }

    #[test]
    fn actions_cannot_inject_commands() {
        assert_eq!(
            action("paper", "kick", "Alex", Some("Tschüss\nop Alex")).unwrap(),
            "kick Alex Tschüss op Alex"
        );
        assert!(action("paper", "op", "Alex\nstop", None).is_err());
        assert!(action("paper", "op", "Al ex", None).is_err());
        assert_eq!(action("bedrock", "whitelistAdd", "Al ex", None).unwrap(), "allowlist add \"Al ex\"");
        assert_eq!(
            action("pocketmine", "whitelistAdd", "Al ex", None).unwrap(),
            "whitelist add \"Al ex\""
        );
        assert_eq!(action("pocketmine", "ban", "Alex", None).unwrap(), "ban Alex");
        assert!(action("paper", "gamemode", "Alex", Some("god")).is_err());
        assert_eq!(action("paper", "tp", "Alex", Some("Steve")).unwrap(), "tp Alex Steve");
        assert!(action("paper", "tp", "Alex", Some("0 0 0")).is_err());
        assert!(action("paper", "say", " \n ", None).is_err());
        assert!(action("paper", "stop", "Alex", None).is_err());
    }

    #[test]
    fn positions() {
        assert_eq!(
            parse_pos("Alex has the following entity data: [12.5d, 64.0d, -3.25d]"),
            Some([12.5, 64.0, -3.25])
        );
        assert_eq!(parse_pos("No entity was found"), None);
        assert_eq!(
            parse_dimension("Alex has the following entity data: \"minecraft:the_nether\""),
            "the_nether"
        );
        assert_eq!(parse_dimension("Fehler"), "overworld");
    }
}
