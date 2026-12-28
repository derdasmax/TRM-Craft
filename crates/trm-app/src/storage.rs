//! Speicher-Aufräumer: Findet, was weg kann, und legt es für 7 Tage in den Papierkorb der App.

use crate::servers::{bad, extra_u32, internal, lock, now_ms};
use crate::worlds::dir_size;
use crate::{trash, App};
use serde::Serialize;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use trm_core::process::Status;
use trm_remote::protocol::ApiError;

const DAY: u64 = 86_400_000;
const HOUR: u64 = 3_600_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub kind: &'static str,
    pub label: String,
    pub detail: String,
    pub path: PathBuf,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub risky: bool,
}

/// Name, Pfad, ob Ordner. Verknüpfungen werden übergangen.
fn entries(dir: &Path) -> Vec<(String, PathBuf, bool)> {
    let rd = fs::read_dir(dir).into_iter().flatten().flatten();
    rd.filter_map(|e| {
        let t = e.file_type().ok().filter(|t| !t.is_symlink())?;
        Some((e.file_name().into_string().ok()?, e.path(), t.is_dir()))
    })
    .collect()
}

fn size(p: &Path) -> u64 {
    if p.is_dir() {
        dir_size(p)
    } else {
        p.metadata().map_or(0, |m| m.len())
    }
}

fn age(p: &Path) -> u64 {
    let t = p.metadata().and_then(|m| m.modified()).ok();
    t.and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_millis() as u64)
}

fn is_world(p: &Path) -> bool {
    p.join("level.dat").exists() || p.join("region").exists()
}

#[derive(Default)]
struct Scan {
    items: Vec<Item>,
    used: BTreeMap<&'static str, u64>,
}

impl Scan {
    fn add(&mut self, kind: &'static str, label: String, detail: &str, path: &Path, server: Option<&str>) {
        let mut h = Sha1::new();
        h.update(format!("{kind}|{}", path.display()));
        self.items.push(Item {
            id: hex::encode(h.finalize())[..16].to_string(),
            kind,
            label,
            detail: detail.into(),
            path: path.into(),
            bytes: size(path),
            server_id: server.map(str::to_string),
            risky: kind == "orphan-server",
        });
    }

    fn count(&mut self, key: &'static str, bytes: u64) {
        *self.used.entry(key).or_default() += bytes;
    }

    fn server(&mut self, id: &str, name: &str, dir: &Path, idle: bool, max_age: u64) {
        let total = dir_size(dir);
        let mut known = 0;
        for (n, p, is_dir) in entries(dir) {
            let old = |p: &Path| idle && age(p) > max_age;
            let (key, bytes) = if is_dir && is_world(&p) {
                ("worlds", size(&p))
            } else if is_dir && (n == "logs" || n == "crash-reports") {
                let (key, kind, what) = if n == "logs" {
                    ("logs", "old-log", "Altes Log")
                } else {
                    ("crash", "crash-report", "Crash-Report")
                };
                for (f, fp, d) in entries(&p) {
                    if !d && f != "latest.log" && old(&fp) {
                        self.add(kind, format!("{what} „{f}“"), name, &fp, Some(id));
                    }
                }
                (key, size(&p))
            } else if !is_dir && n.starts_with("hs_err_pid") && n.ends_with(".log") {
                if old(&p) {
                    self.add("crash-report", format!("Java-Absturzdatei „{n}“"), name, &p, Some(id));
                }
                ("crash", size(&p))
            } else if !is_dir && n.ends_with(".part") {
                if idle {
                    self.add("cache", format!("Abgebrochener Download „{n}“"), name, &p, Some(id));
                }
                ("cache", size(&p))
            } else {
                continue;
            };
            known += bytes;
            self.count(key, bytes);
        }
        for (n, p, d) in entries(&dir.join(".trm/map")) {
            if !d {
                continue;
            }
            let b = size(&p);
            known += b;
            self.count("tiles", b);
            let world = n.split("__").next().unwrap_or(&n);
            if idle && !is_world(&dir.join(world)) {
                self.add("tiles", format!("Karten-Kacheln der gelöschten Welt „{world}“"), name, &p, Some(id));
            }
        }
        if idle {
            for f in ["mods", "plugins"] {
                self.duplicates(id, name, &dir.join(f));
            }
        }
        self.count("server", total.saturating_sub(known));
    }

    /// Gleicher Inhalt mehrfach im Mod-Ordner: Die jüngste Datei bleibt, eingeschaltete vor ausgeschalteten.
    fn duplicates(&mut self, id: &str, name: &str, dir: &Path) {
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for (n, p, d) in entries(dir) {
            if !d && (n.ends_with(".jar") || n.ends_with(".jar.disabled")) {
                by_size.entry(size(&p)).or_default().push(p);
            }
        }
        for group in by_size.into_values().filter(|g| g.len() > 1) {
            let mut same: HashMap<String, Vec<PathBuf>> = HashMap::new();
            for p in group {
                if let Ok(h) = crate::http::file_hash(&p, crate::http::Algo::Sha1) {
                    same.entry(h).or_default().push(p);
                }
            }
            for mut v in same.into_values() {
                v.sort_by_key(|p| (p.extension().is_some_and(|e| e == "disabled"), age(p)));
                for p in v.iter().skip(1) {
                    let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.add("duplicate-mod", format!("Doppelte Datei „{n}“"), name, p, Some(id));
                }
            }
        }
    }
}

const LABELS: [(&str, &str); 9] = [
    ("worlds", "Welten"),
    ("backups", "Backups"),
    ("server", "Server-Dateien"),
    ("java", "Java-Versionen"),
    ("logs", "Logs"),
    ("crash", "Crash-Reports"),
    ("cache", "Cache und Downloads"),
    ("tiles", "Karten-Kacheln"),
    ("trash", "Papierkorb"),
];

impl App {
    /// Freier und gesamter Platz auf dem Laufwerk der Server-Daten in GB.
    pub(crate) fn disk(&self) -> Option<(f64, f64)> {
        let s = fs4::statvfs(&self.dirs.data).ok()?;
        let gb = |b: u64| b as f64 / 1_073_741_824.0;
        Some((gb(s.available_space()), gb(s.total_space())))
    }

    /// Misst, wofür der Speicher draufgeht, und sucht Aufräumbares. Löscht nichts.
    fn storage_scan(&self) -> Scan {
        let mut s = Scan::default();
        let max_age = self.setting("storage")["maxAgeDays"].as_u64().unwrap_or(14) * DAY;
        let recs = lock(&self.servers.file).servers.clone();
        let mut backup_dirs = HashSet::new();
        for r in &recs {
            let idle = matches!(self.servers.status_of(&r.id), Status::Stopped | Status::Crashed);
            s.server(&r.id, &r.name, &self.servers.server_dir(&r.id), idle, max_age);
            // Backups über der Aufbewahrungsregel; das neueste bleibt immer.
            let Ok(dir) = self.servers.backup_dir(r) else { continue };
            let mut all: Vec<_> = entries(&dir).into_iter().filter(|e| !e.2 && e.0.ends_with(".zip")).collect();
            all.sort_by_key(|e| age(&e.1));
            s.count("backups", all.iter().map(|e| size(&e.1)).sum());
            let keep = r.extra.get("backup").and_then(|b| b["keep"].as_u64()).unwrap_or(10);
            for (n, p, _) in all.iter().skip(keep.max(1) as usize) {
                let d = format!("{} (Regel: {keep} behalten)", r.name);
                s.add("old-backup", format!("Altes Backup „{n}“"), &d, p, Some(&r.id));
            }
            backup_dirs.insert(dir);
        }
        for (n, p, d) in entries(&self.dirs.servers()) {
            // Ein Server, der gerade erstellt wird, steht noch nicht in der Liste: Er ist dann höchstens Minuten alt.
            if d && !recs.iter().any(|r| r.id == n) && age(&p) > HOUR {
                s.count("server", size(&p));
                s.add(
                    "orphan-server",
                    format!("Ordner eines gelöschten Servers „{n}“"),
                    "Kann Welten enthalten",
                    &p,
                    None,
                );
            }
        }
        let used: HashSet<u32> = recs.iter().filter_map(|r| extra_u32(r, "javaMajor")).collect();
        for (n, p, _) in entries(&self.dirs.java()) {
            let major = |x: &str| n.strip_prefix(x).and_then(|m| m.parse::<u32>().ok());
            if let Some(m) = major("java-") {
                s.count("java", size(&p));
                if !used.contains(&m) {
                    s.add("unused-java", format!("Java {m}"), "Kein Server nutzt diese Version", &p, None);
                }
            } else if let Some(m) = major("jdk-") {
                s.count("java", size(&p));
                if age(&p) > HOUR {
                    let d = "Wird nur zum Bauen von Spigot gebraucht und bei Bedarf neu geladen";
                    s.add("unused-java", format!("Java {m} mit Compiler"), d, &p, None);
                }
            } else if age(&p) > HOUR {
                s.count("cache", size(&p));
                s.add("cache", format!("Rest eines Java-Downloads „{n}“"), "", &p, None);
            }
        }
        for (n, p, d) in entries(&self.dirs.logs) {
            s.count("logs", size(&p));
            if !d && n.ends_with(".1.log") && age(&p) > max_age {
                s.add("old-log", format!("Altes App-Log „{n}“"), "TRM-Craft", &p, None);
            }
        }
        for (n, p, _) in entries(&self.dirs.cache) {
            s.count("cache", size(&p));
            // Was gerade erst entstanden ist, gehört womöglich zu einer laufenden Installation.
            if age(&p) > HOUR {
                s.add("cache", format!("Zwischenspeicher „{n}“"), "", &p, None);
            }
        }
        for (_, p, _) in entries(&self.dirs.data.join("backups")) {
            if !backup_dirs.contains(&p) {
                s.count("backups", size(&p));
            }
        }
        s.count("trash", size(&self.dirs.trash()));
        s.items.sort_by_key(|i| std::cmp::Reverse(i.bytes));
        s
    }

    fn storage_report(&self) -> Value {
        let s = self.storage_scan();
        let mut bd: Vec<(u64, Value)> = LABELS
            .iter()
            .filter_map(|(k, l)| {
                let b = s.used.get(k).copied().filter(|b| *b > 0)?;
                Some((b, json!({ "key": k, "label": l, "bytes": b })))
            })
            .collect();
        bd.sort_by_key(|x| std::cmp::Reverse(x.0));
        let sum: u64 = s.items.iter().filter(|i| !i.risky).map(|i| i.bytes).sum();
        let disk = self.disk();
        json!({ "breakdown": bd.into_iter().map(|x| x.1).collect::<Vec<_>>(), "items": s.items, "reclaimable": sum,
            "freeGb": disk.map(|d| d.0), "totalGb": disk.map(|d| d.1) })
    }

    /// Verschiebt die gewählten Einträge in den Papierkorb. Es zählt nur, was ein frischer Scan selbst gefunden hat:
    /// Eine manipulierte Liste kann nichts anderes löschen.
    fn cleanup(&self, wanted: &dyn Fn(&Item) -> bool, ids: &[String]) -> Value {
        let items = self.storage_scan().items;
        let (mut removed, mut bytes, mut skipped) = (0, 0, Vec::new());
        for i in items.iter().filter(|i| wanted(i)) {
            match trash::put(&self.dirs.trash(), &i.path, &i.label, &i.id, None) {
                Ok(_) => {
                    removed += 1;
                    bytes += i.bytes;
                }
                Err(e) => {
                    self.warn(&format!("Aufräumen: {} blieb liegen: {e}", i.path.display()));
                    skipped.push(i.id.clone());
                }
            }
        }
        skipped.extend(ids.iter().filter(|x| !items.iter().any(|i| i.id == **x)).cloned());
        json!({ "removed": removed, "bytes": bytes, "skipped": skipped })
    }

    /// Täglich: Papierkorb nach 7 Tagen leeren und, wenn eingeschaltet, sichere Dinge aufräumen.
    pub fn housekeeping(&self) {
        trash::empty(&self.dirs.trash(), 7 * DAY, now_ms());
        if self.setting("storage")["autoCleanup"] == true {
            self.cleanup(&|i| !i.risky && i.kind != "duplicate-mod", &[]);
        }
    }

    pub(crate) fn storage_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        Some(match c.strip_prefix("storage.")? {
            "scan" => Ok(self.storage_report()),
            "cleanup" => serde_json::from_value::<Vec<String>>(a.clone())
                .map_err(|_| bad("Erwartet eine Liste von Einträgen."))
                .map(|ids| self.cleanup(&|i| ids.contains(&i.id), &ids)),
            "trash" => Ok(json!(trash::list(&self.dirs.trash()))),
            "restore" => a
                .as_str()
                .ok_or_else(|| bad("Erwartet einen Eintrag des Papierkorbs."))
                .and_then(|id| self.restore_trash(id)),
            "emptyTrash" => Ok(trash::empty(&self.dirs.trash(), 0, now_ms()).into()),
            _ => return None,
        })
    }

    /// Gelöschte Server erscheinen danach wieder in der Liste.
    fn restore_trash(&self, id: &str) -> Result<Value, ApiError> {
        let Some(rec) = trash::restore(&self.dirs.trash(), &self.dirs.servers(), id).map_err(internal)? else {
            return Ok(false.into());
        };
        if let Some(r) = rec {
            let sid = r.id.clone();
            if self.servers.record(&sid).is_err() {
                self.servers.add_record(r)?;
            }
            self.servers.push_status(&sid);
        }
        Ok(true.into())
    }
}
