//! Welt vorab erzeugen: steuert Chunky (Mod oder Plugin) über die Konsole. Läuft sofort, nur nachts oder nur, wenn niemand online ist.

use crate::files::write_atomic;
use crate::servers::{bad, err, internal, lock, now_ms, Servers};
use crate::App;
use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use trm_core::process::Status;
use trm_loaders::info;
use trm_remote::protocol::{ApiError, ErrorCode};

/// So viel braucht ein erzeugter Chunk ungefähr auf der Festplatte (gemessen: 4–8 KB, je nach Gelände).
const CHUNK_BYTES: u64 = 8 * 1024;
const MAX_RADIUS: u64 = 20_000;
/// Kommt so lange kein Lebenszeichen, wird nachgefragt und danach neu angestoßen.
const SILENT_MS: u64 = 60_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Plan {
    /// `overworld`, `nether` oder `end`.
    dimension: String,
    radius: u64,
    /// Mitte in Blöcken. Fehlt sie, ist es der Weltspawn.
    center: Option<[i64; 2]>,
    /// `now`, `night` oder `empty` (nur wenn niemand online ist).
    mode: String,
    from: String,
    to: String,
    /// Den Server dafür starten und danach wieder stoppen.
    wake: bool,
    /// `waiting`, `running`, `paused` (von Hand) oder `done`.
    state: String,
    percent: f64,
    chunks: u64,
    rate: f64,
    eta: Option<String>,
    /// Warum gerade nichts läuft oder was schiefging.
    note: Option<String>,
    created: u64,
    finished: Option<u64>,
    /// Chunky kennt die Aufgabe schon: fortsetzen statt neu anfangen.
    begun: bool,
    /// Chunky wurde gerade erst installiert oder eine Einstellung geändert: Das wirkt erst nach einem Neustart.
    restart: bool,
    /// TRM-Craft hat den Server nur hierfür gestartet.
    woke: bool,
    /// So heißt die Welt bei Chunky, falls der übliche Name nicht passt.
    world: Option<String>,
}

#[derive(Default)]
struct Live {
    plan: Option<Plan>,
    /// Chunky arbeitet gerade (seit der letzten Meldung).
    active: bool,
    heard: u64,
    asked: bool,
}

#[derive(Default)]
pub(crate) struct Pregens(HashMap<String, Live>);

struct Rx {
    update: Regex,
    done: Regex,
    worlds: Regex,
}

fn rx() -> &'static Rx {
    static R: OnceLock<Rx> = OnceLock::new();
    R.get_or_init(|| {
        let c = |p: &str| match Regex::new(p) {
            Ok(r) => r,
            Err(e) => panic!("ungültiges eingebautes Muster {p}: {e}"),
        };
        Rx {
            update: c(r"Task running for (\S+)\. Processed: (\d+) chunks \(([\d.,]+)%\), ETA: (\d+:\d{2}:\d{2}), Rate: ([\d.,]+) cps"),
            done: c(r"Task finished for (\S+)\. Processed: (\d+) chunks"),
            worlds: c(r"World (\S+) not found\. Available worlds: (.+)$"),
        }
    })
}

fn num(s: &str) -> f64 {
    s.replace(',', ".").parse().unwrap_or(0.0)
}

/// Quadrat mit Seitenlänge `2 × radius`.
fn chunks_in(radius: u64) -> u64 {
    let side = (2 * radius).div_ceil(16) + 1;
    side * side
}

fn plan_file(dir: &Path) -> PathBuf {
    dir.join(".trm/pregen.json")
}

/// Liegt Chunky im Erweiterungs-Ordner? `ChunkyBorder` allein zählt nicht.
fn has_chunky(ext: &Path) -> bool {
    std::fs::read_dir(ext).into_iter().flatten().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        n.starts_with("chunky") && !n.starts_with("chunkyborder") && !n.starts_with("chunky-border") && n.ends_with(".jar")
    })
}

/// Welche Welt aus Chunkys Liste passt zur Dimension?
fn pick_world(list: &str, dimension: &str) -> Option<String> {
    let names = list.split([',', ' ']).map(str::trim).filter(|n| !n.is_empty());
    let kind = |n: &str| {
        let n = n.to_lowercase();
        if n.contains("nether") {
            "nether"
        } else if n.ends_with("_end") || n.ends_with(":the_end") || n == "end" {
            "end"
        } else {
            "overworld"
        }
    };
    names.map(str::to_string).find(|n| kind(n) == dimension)
}

impl Servers {
    fn pregen_world(&self, id: &str, p: &Plan) -> String {
        if let Some(w) = &p.world {
            return w.clone();
        }
        let bukkit = self
            .record(id)
            .is_ok_and(|r| info::get(&r.loader).and_then(|i| i.ext_folder) == Some("plugins"));
        let name = if bukkit {
            let t = crate::properties::read(&self.server_dir(id).join("server.properties")).unwrap_or_default();
            crate::properties::parse(&t)
                .get("level-name")
                .map_or("world".into(), |v| v.trim().to_string())
        } else {
            String::new()
        };
        match (p.dimension.as_str(), bukkit) {
            ("nether", true) => format!("{name}_nether"),
            ("end", true) => format!("{name}_the_end"),
            (_, true) => name,
            ("nether", false) => "minecraft:the_nether".into(),
            ("end", false) => "minecraft:the_end".into(),
            _ => "minecraft:overworld".into(),
        }
    }

    fn pregen_save(&self, id: &str, p: Option<&Plan>) {
        let f = plan_file(&self.server_dir(id));
        match p {
            None => drop(std::fs::remove_file(f)),
            Some(p) => {
                if let (Some(d), Ok(t)) = (
                    f.parent().filter(|d| d.parent().is_some_and(Path::is_dir)),
                    serde_json::to_vec_pretty(p),
                ) {
                    let _ = std::fs::create_dir_all(d);
                    let _ = write_atomic(&f, &t);
                }
            }
        }
    }

    /// Ändert den Plan, speichert ihn und meldet ihn der Oberfläche. `f` liefert `true`, wenn auch die Datei neu geschrieben werden soll.
    fn pregen_with(&self, id: &str, f: impl FnOnce(&mut Live) -> bool) {
        let shown = {
            let mut m = lock(&self.pregens);
            let l = m.0.entry(id.to_string()).or_insert_with(|| Live {
                plan: std::fs::read(plan_file(&self.server_dir(id)))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok()),
                ..Live::default()
            });
            let before = (l.plan.clone(), l.active);
            let save = f(l);
            // Wer nur wartet, schreibt nicht alle 20 Sekunden dieselbe Datei.
            if save && before.0 != l.plan {
                self.pregen_save(id, l.plan.as_ref());
            }
            (before != (l.plan.clone(), l.active)).then(|| l.plan.clone())
        };
        if let Some(p) = shown {
            self.emit("servers.pregen", json!({ "id": id, "plan": p }));
        }
    }

    fn pregen_plan(&self, id: &str) -> Option<Plan> {
        let mut p = None;
        self.pregen_with(id, |l| {
            p.clone_from(&l.plan);
            false
        });
        p
    }

    /// Solange Chunky arbeitet, darf der Server nicht einschlafen.
    pub(crate) fn pregen_active(&self, id: &str) -> bool {
        lock(&self.pregens).0.get(id).is_some_and(|l| l.active)
    }

    fn chunky(self: &Arc<Self>, id: &str, lines: &[String]) -> bool {
        lines
            .iter()
            .all(|c| self.command(&json!({ "id": id, "command": format!("chunky {c}") })).is_ok())
    }

    fn pregen_begin(self: &Arc<Self>, id: &str, p: &Plan) -> bool {
        let mut c = vec!["quiet 10".to_string()];
        if p.begun {
            c.push(format!("continue {}", self.pregen_world(id, p)));
        } else {
            c.push(format!("world {}", self.pregen_world(id, p)));
            c.push(p.center.map_or_else(|| "spawn".into(), |[x, z]| format!("center {x} {z}")));
            c.push("shape square".into());
            c.push(format!("radius {}", p.radius));
            c.push("start".into());
            // Lag noch eine alte Aufgabe da, fragt Chunky nach. Gibt es nichts zu bestätigen, passiert nichts.
            c.push("confirm".into());
        }
        self.chunky(id, &c)
    }

    /// Alle 20 Sekunden: anfangen, anhalten, nachfragen, Server wecken.
    pub(crate) fn pregen_tick(self: &Arc<Self>, now: u64) {
        let ids: Vec<String> = lock(&self.file).servers.iter().map(|r| r.id.clone()).collect();
        for id in ids {
            let Some(p) = self.pregen_plan(&id).filter(|p| matches!(p.state.as_str(), "waiting" | "running")) else {
                continue;
            };
            let status = self.status_of(&id);
            let view = self.view(&id).unwrap_or_default();
            let online = view["players"].as_array().map_or(0, Vec::len);
            let wait = |why: &str| {
                self.pregen_with(&id, |l| {
                    l.active = false;
                    if let Some(p) = &mut l.plan {
                        p.state = "waiting".into();
                        p.note = Some(why.into());
                        p.eta = None;
                    }
                    true
                });
            };
            let time = p.mode != "night" || crate::phone::within(Local::now().time(), &p.from, &p.to);
            if status != Status::Running {
                if matches!(status, Status::Starting | Status::Stopping) {
                    wait("Der Server startet oder stoppt gerade.");
                } else if !time {
                    wait(&format!("Beginnt um {} Uhr.", p.from));
                } else if p.wake && status != Status::Crashed {
                    // Der Neustart ist damit auch erledigt.
                    self.pregen_with(&id, |l| {
                        if let Some(p) = &mut l.plan {
                            (p.restart, p.woke) = (false, true);
                            p.note = Some("Der Server wird dafür gestartet.".into());
                        }
                        true
                    });
                    self.note(&id, "[TRM-Craft] Der Server startet, um die Welt vorab zu erzeugen.");
                    if let Err(e) = self.start(&id) {
                        wait(&e.error);
                    }
                } else {
                    wait("Wartet, bis der Server läuft.");
                }
                continue;
            }
            let started = view["startedAt"].as_u64().unwrap_or(0);
            if p.restart && started > p.created {
                self.pregen_with(&id, |l| {
                    if let Some(p) = &mut l.plan {
                        p.restart = false;
                    }
                    true
                });
            } else if p.restart {
                if online > 0 {
                    wait("Chunky braucht einmal einen Neustart des Servers. TRM-Craft macht das, sobald niemand mehr online ist.");
                } else {
                    wait("Der Server startet einmal neu, damit Chunky geladen wird.");
                    let (me, id) = (self.clone(), id.clone());
                    self.o.rt.spawn_blocking(move || me.stop(&id).and_then(|()| me.start(&id)));
                }
                continue;
            }
            let active = self.pregen_active(&id);
            let free = p.mode != "empty" || online == 0;
            if !time || !free {
                if active {
                    self.chunky(&id, &["pause".into()]);
                }
                wait(&if time {
                    "Pause: Gerade spielt jemand.".to_string()
                } else {
                    format!("Geht um {} Uhr weiter.", p.from)
                });
                // Nur hierfür gestartet und niemand da: wieder schlafen legen.
                if p.woke && !time && online == 0 {
                    self.pregen_rest(&id);
                }
                continue;
            }
            let (heard, asked) = lock(&self.pregens).0.get(&id).map_or((0, false), |l| (l.heard, l.asked));
            if active && now.saturating_sub(heard) < SILENT_MS {
                continue;
            }
            if active && !asked {
                self.chunky(&id, &["progress".into()]);
                self.pregen_with(&id, |l| {
                    (l.asked, l.heard) = (true, now.saturating_sub(SILENT_MS / 2));
                    false
                });
                continue;
            }
            if self.pregen_begin(&id, &p) {
                self.pregen_with(&id, |l| {
                    (l.active, l.asked, l.heard) = (true, false, now);
                    if let Some(p) = &mut l.plan {
                        (p.begun, p.note) = (true, None);
                        p.state = "running".into();
                    }
                    true
                });
            }
        }
    }

    /// Stoppt einen Server, der nur für die Welt lief.
    fn pregen_rest(self: &Arc<Self>, id: &str) {
        self.pregen_with(id, |l| {
            if let Some(p) = &mut l.plan {
                p.woke = false;
            }
            true
        });
        self.note(id, "[TRM-Craft] Der Server lief nur für die Welt und wird wieder gestoppt.");
        let (me, id) = (self.clone(), id.to_string());
        self.o.rt.spawn_blocking(move || me.stop(&id));
    }

    /// Der Server steht: Chunky arbeitet nicht mehr.
    pub(crate) fn pregen_status(&self, id: &str, running: bool) {
        if !running && self.pregen_active(id) {
            self.pregen_with(id, |l| {
                l.active = false;
                if let Some(p) = l.plan.as_mut().filter(|p| p.state == "running") {
                    p.state = "waiting".into();
                }
                true
            });
        }
    }

    /// Meldungen von Chunky im Log.
    pub(crate) fn pregen_line(self: &Arc<Self>, id: &str, line: &str) {
        if !line.contains("Task ") && !line.contains("Available worlds") && !line.contains("No tasks to continue") {
            return;
        }
        if !lock(&self.pregens).0.get(id).is_some_and(|l| l.plan.is_some()) || trm_core::logparse::is_chat(line) {
            return;
        }
        let line = trm_core::logparse::clean_line(line);
        let get = |c: &regex::Captures<'_>, i: usize| c.get(i).map_or("", |m| m.as_str()).to_string();
        if let Some(c) = rx().update.captures(&line) {
            let mut save = false;
            self.pregen_with(id, |l| {
                // Eine letzte Meldung nach dem Anhalten heißt nicht, dass Chunky noch arbeitet.
                l.active = l.plan.as_ref().is_some_and(|p| p.state != "paused");
                (l.asked, l.heard) = (false, now_ms());
                if let Some(p) = l.plan.as_mut().filter(|p| p.state != "paused") {
                    let pc = num(&get(&c, 3)).clamp(0.0, 100.0);
                    save = pc - p.percent >= 1.0;
                    (p.chunks, p.percent, p.rate) = (get(&c, 2).parse().unwrap_or(0), pc, num(&get(&c, 5)));
                    p.eta = Some(get(&c, 4));
                    p.note = None;
                    p.state = "running".into();
                }
                save
            });
        } else if let Some(c) = rx().done.captures(&line) {
            let mut woke = false;
            self.pregen_with(id, |l| {
                l.active = false;
                if let Some(p) = l.plan.as_mut().filter(|p| p.state != "done") {
                    woke = p.woke;
                    (p.chunks, p.percent, p.eta, p.note) = (get(&c, 2).parse().unwrap_or(0), 100.0, None, None);
                    (p.state, p.finished) = ("done".into(), Some(now_ms()));
                }
                true
            });
            let empty = self.view(id).is_none_or(|v| v["players"].as_array().is_none_or(Vec::is_empty));
            if woke && empty {
                self.pregen_rest(id);
            }
        } else if let Some(c) = rx().worlds.captures(&line) {
            // Chunky nennt die Welten anders: den passenden Namen übernehmen und gleich neu anfangen.
            self.pregen_with(id, |l| {
                (l.active, l.heard) = (false, 0);
                if let Some(p) = &mut l.plan {
                    let hit = pick_world(&get(&c, 2), &p.dimension).filter(|w| p.world.as_deref() != Some(w));
                    p.begun = false;
                    if hit.is_some() {
                        p.world = hit;
                    } else {
                        p.state = "paused".into();
                        p.note = Some("Diese Dimension gibt es auf dem Server nicht.".into());
                    }
                }
                true
            });
            if self.pregen_plan(id).is_some_and(|p| p.state == "paused") {
                self.chunky(id, &["cancel".into(), "confirm".into()]);
            }
        } else if line.contains("No tasks to continue") {
            self.pregen_with(id, |l| {
                l.active = false;
                if let Some(p) = &mut l.plan {
                    p.begun = false;
                }
                true
            });
        }
    }

    fn pregen_view(&self, id: &str) -> Result<Value, ApiError> {
        let r = self.record(id)?;
        let i = info::get(&r.loader).filter(|i| !i.proxy && r.edition == "java");
        let ext = i.and_then(|i| i.ext_folder);
        let dir = self.server_dir(id);
        Ok(json!({
            "supported": ext.is_some(), "installed": ext.is_some_and(|e| has_chunky(&dir.join(e))),
            "freeBytes": fs4::available_space(&dir).ok(), "chunkBytes": CHUNK_BYTES, "maxRadius": MAX_RADIUS,
            "plan": self.pregen_plan(id),
        }))
    }
}

impl App {
    pub(crate) fn pregen_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("pregen.")?;
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("").to_string();
        if let Err(e) = self.servers.record(&id) {
            return Some(Err(e));
        }
        let s = &self.servers;
        let kick = || {
            let s = s.clone();
            s.o.rt.clone().spawn_blocking(move || s.pregen_tick(now_ms()));
        };
        let set = |f: &dyn Fn(&mut Plan)| {
            s.pregen_with(&id, |l| {
                l.active = false;
                if let Some(p) = &mut l.plan {
                    f(p);
                }
                true
            });
        };
        let running = s.status_of(&id) == Status::Running;
        match what {
            "get" => {}
            "start" => {
                if let Err(e) = self.pregen_new(&id, a) {
                    return Some(Err(e));
                }
                kick();
            }
            "pause" => {
                if running {
                    s.chunky(&id, &["pause".into()]);
                }
                set(&|p| (p.state, p.note, p.eta) = ("paused".into(), None, None));
            }
            "resume" => {
                set(&|p| (p.state, p.note) = ("waiting".into(), None));
                kick();
            }
            "cancel" => {
                if running {
                    s.chunky(&id, &["cancel".into(), "confirm".into()]);
                }
                s.pregen_with(&id, |l| {
                    (l.active, l.plan) = (false, None);
                    true
                });
            }
            _ => return None,
        }
        Some(s.pregen_view(&id))
    }

    fn pregen_new(&self, id: &str, a: &Value) -> Result<(), ApiError> {
        let s = &self.servers;
        let r = s.record(id)?;
        let ext = info::get(&r.loader)
            .filter(|i| !i.proxy && r.edition == "java")
            .and_then(|i| i.ext_folder)
            .ok_or_else(|| bad("Dafür braucht der Server Mods oder Plugins, z. B. Paper oder Fabric."))?;
        let one = |k: &str, ok: &[&str], d: &str| -> Result<String, ApiError> {
            let v = a[k].as_str().unwrap_or(d);
            ok.contains(&v)
                .then(|| v.to_string())
                .ok_or_else(|| bad(format!("Ungültige Angabe „{k}“.")))
        };
        let radius = a["radius"].as_u64().filter(|r| (100..=MAX_RADIUS).contains(r));
        let radius = radius.ok_or_else(|| bad(format!("Der Radius muss zwischen 100 und {MAX_RADIUS} Blöcken liegen.")))?;
        let center = match (a["center"][0].as_i64(), a["center"][1].as_i64()) {
            (Some(x), Some(z)) if x.abs() < 30_000_000 && z.abs() < 30_000_000 => Some([x, z]),
            _ => None,
        };
        let (from, to) = (a["from"].as_str().unwrap_or("01:00"), a["to"].as_str().unwrap_or("07:00"));
        let time = |t: &str| chrono::NaiveTime::parse_from_str(t, "%H:%M").is_ok();
        if !time(from) || !time(to) || from == to {
            return Err(bad("Die Uhrzeiten passen nicht zusammen."));
        }
        let dir = s.server_dir(id);
        let need = chunks_in(radius) * CHUNK_BYTES;
        if fs4::available_space(&dir).is_ok_and(|f| f < need + 2 * 1024 * 1024 * 1024) {
            let gb = |b: u64| (b as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
            return Err(err(
                ErrorCode::Conflict,
                format!(
                    "Dafür sind etwa {} GB nötig, so viel ist auf der Festplatte nicht frei. Wähle einen kleineren Radius.",
                    gb(need)
                ),
            ));
        }
        let mut restart = false;
        if !has_chunky(&dir.join(ext)) {
            let _one = lock(&self.mods_lock);
            self.mods_install(id, "modrinth", "chunky")?;
            restart = true;
        }
        // Ein leerer Server schläft sonst nach einer Minute ein, und Chunky kommt nicht voran.
        let props = dir.join("server.properties");
        let t = crate::properties::read(&props).map_err(internal)?;
        let key = "pause-when-empty-seconds";
        if crate::properties::parse(&t)
            .get(key)
            .is_some_and(|v| v.trim().parse::<i64>().is_ok_and(|n| n > 0))
        {
            Servers::set_props_at(&dir, &[(key, "-1".into())])?;
            restart = true;
        }
        let p = Plan {
            dimension: one("dimension", &["overworld", "nether", "end"], "overworld")?,
            radius,
            center,
            mode: one("mode", &["now", "night", "empty"], "now")?,
            from: from.into(),
            to: to.into(),
            wake: a["wake"] != false,
            state: "waiting".into(),
            created: now_ms(),
            restart: restart && s.status_of(id) != Status::Stopped,
            ..Plan::default()
        };
        if s.pregen_active(id) {
            s.chunky(id, &["cancel".into(), "confirm".into()]);
        }
        s.pregen_with(id, |l| {
            (l.active, l.asked) = (false, false);
            l.plan = Some(p);
            true
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;

    #[test]
    fn sizes_worlds_and_files() {
        assert_eq!(chunks_in(1000), 126 * 126);
        assert_eq!(
            pick_world("world, world_nether, world_the_end", "end").as_deref(),
            Some("world_the_end")
        );
        assert_eq!(
            pick_world("minecraft:overworld, minecraft:the_nether", "nether").as_deref(),
            Some("minecraft:the_nether")
        );
        assert_eq!(pick_world("legends", "end"), None);
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("ChunkyBorder-1.2.jar"), "").unwrap();
        assert!(!has_chunky(d.path()));
        std::fs::write(d.path().join("Chunky-Bukkit-1.4.jar"), "").unwrap();
        assert!(has_chunky(d.path()));
    }

    #[test]
    fn reads_chunky_and_keeps_the_plan() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, MockHttp::default());
        let rec = json!({ "id": "a1", "name": "a1", "loader": "paper", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let dir = a.servers.server_dir("a1");
        std::fs::create_dir_all(dir.join("plugins")).unwrap();
        std::fs::write(dir.join("plugins/Chunky-Bukkit-1.4.jar"), "x").unwrap();
        std::fs::write(dir.join("server.properties"), "pause-when-empty-seconds=60\nlevel-name=welt\n").unwrap();
        assert!(a.handle("pregen.start", json!({ "id": "a1", "radius": 50 })).is_err());
        let v = a
            .handle(
                "pregen.start",
                json!({ "id": "a1", "radius": 500, "wake": false, "dimension": "nether" }),
            )
            .unwrap();
        assert_eq!(
            (
                v["installed"].as_bool(),
                v["plan"]["radius"].as_u64(),
                v["plan"]["restart"].as_bool()
            ),
            (Some(true), Some(500), Some(false))
        );
        assert!(std::fs::read_to_string(dir.join("server.properties"))
            .unwrap()
            .contains("pause-when-empty-seconds=-1"));
        let plan = || a.servers.pregen_plan("a1").unwrap();
        assert_eq!(a.servers.pregen_world("a1", &plan()), "welt_nether");

        let line = "[12:00:00 INFO]: [Chunky] Task running for welt_nether. Processed: 2500 chunks (62.50%), ETA: 0:01:12, Rate: 210.4 cps, Current: 3, -7";
        a.servers.pregen_line("a1", &format!("[12:00:00 INFO]: <Max> {}", &line[17..]));
        assert_eq!(plan().percent, 0.0, "Chat zählt nicht");
        a.servers.pregen_line("a1", line);
        let p = plan();
        assert_eq!(
            (p.percent, p.chunks, p.eta.as_deref(), p.state.as_str()),
            (62.5, 2500, Some("0:01:12"), "running")
        );
        assert!(a.servers.pregen_active("a1"));
        a.servers.pregen_status("a1", false);
        assert!(!a.servers.pregen_active("a1") && plan().state == "waiting");

        a.handle("pregen.pause", json!("a1")).unwrap();
        a.servers.pregen_line("a1", line);
        assert!(
            !a.servers.pregen_active("a1") && plan().state == "paused",
            "eine späte Meldung hält den Server nicht wach"
        );
        a.handle("pregen.resume", json!("a1")).unwrap();

        a.servers.pregen_line(
            "a1",
            "[Chunky] World welt_nether not found. Available worlds: welt, welt_hell_nether",
        );
        assert_eq!(plan().world.as_deref(), Some("welt_hell_nether"));
        a.servers.pregen_line(
            "a1",
            "[Chunky] Task finished for x. Processed: 4096 chunks (100.00%), Total time: 0:03:00",
        );
        assert_eq!((plan().state.as_str(), plan().percent), ("done", 100.0));
        lock(&a.servers.pregens).0.clear();
        assert_eq!(plan().state, "done", "steht auf der Festplatte");
        a.handle("pregen.cancel", json!("a1")).unwrap();
        assert!(a.servers.pregen_plan("a1").is_none() && !plan_file(&dir).exists());
    }
}
