//! Alles rund um einen vorhandenen Server: Software-Update, Klonen, Import, Icon, Spieler, Dateien, Welten, Backups, Zeitpläne.

use crate::create::{self, new_record, write_eula};
use crate::files::ServerFiles;
use crate::schedule::{self, Task};
use crate::servers::{
    bad, bedrock_port, chrono_now, err, extra_u32, internal, lock, now_ms, port_free, random_hex, Claim, Runtime, Servers,
};
use crate::{backups, install, players, properties, worlds};
use base64::Engine;
use chrono::Local;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use trm_core::process::{Event, Status};
use trm_core::rcon;
use trm_core::records::{Launch, ServerRecord};
use trm_loaders::{geyser, info};
use trm_remote::protocol::{ApiError, ErrorCode};

type Res = Result<Value, ApiError>;

/// Solange dieser Wert lebt, kann der Server weder starten noch gelöscht oder ein zweites Mal bearbeitet werden.
pub(crate) struct Reserved<'a>(&'a Servers, String);
impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        lock(&self.0.busy).remove(&self.1);
    }
}

fn arg<'a>(a: &'a Value, k: &str) -> Result<&'a str, ApiError> {
    a.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| bad(format!("Es fehlt die Angabe „{k}“.")))
}
fn id_of(a: &Value) -> Result<&str, ApiError> {
    a.as_str()
        .or_else(|| a.get("id").and_then(Value::as_str))
        .ok_or_else(|| bad("Erwartet eine Server-ID."))
}
fn done(r: Result<(), impl std::fmt::Display>) -> Res {
    r.map(|()| Value::Null).map_err(bad_op)
}
/// Verständliche Fehler aus den Datei-Modulen: Sie beschreiben, was an der Anfrage oder am Zustand nicht passt.
fn bad_op(e: impl std::fmt::Display) -> ApiError {
    bad(e.to_string())
}

pub(crate) fn copy_tree(src: &Path, dest: &Path, skip: &dyn Fn(&Path) -> bool) -> std::io::Result<()> {
    fs::create_dir_all(dest)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let (from, to) = (e.path(), dest.join(e.file_name()));
        // Verknüpfungen werden nicht mitkopiert: Sie könnten aus dem Server-Ordner hinauszeigen.
        let t = e.file_type()?;
        if skip(&from) || e.file_name() == "session.lock" {
            continue;
        }
        if t.is_dir() {
            copy_tree(&from, &to, skip)?;
        } else if t.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

impl Servers {
    /// Befehle dieses Moduls. `None`, wenn der Befehl nicht hierher gehört.
    pub(crate) fn handle_ops(self: &Arc<Self>, command: &str, a: &Value) -> Option<Res> {
        Some(match command {
            "java.repair" => self.java_repair(),
            "servers.softwareStatus" => id_of(a).and_then(|i| self.software_status(i)),
            "servers.updateSoftware" => id_of(a).and_then(|i| self.update_software(i)),
            "servers.clone" => self.clone_server(a),
            "servers.import" => self.import_folder(a),
            "servers.setIcon" => self.set_icon(a),
            "servers.getIcon" => id_of(a).and_then(|i| self.get_icon(i)),
            "players.list" => id_of(a).and_then(|i| {
                self.record(i)?;
                serde_json::to_value(lock(&self.runtime(i).tracker).list(now_ms())).map_err(internal)
            }),
            "players.profile" => self.profile(a),
            "players.positions" => id_of(a).and_then(|i| self.positions(i)),
            "players.action" => self.player_action(a),
            "spark.profiler" => id_of(a).and_then(|i| {
                let c = if a["action"] == "start" { "start" } else { "stop" };
                self.command(&json!({ "id": i, "command": format!("spark profiler {c}") }))
                    .map(|()| Value::Null)
            }),
            "stats.history" => id_of(a).and_then(|i| {
                self.record(i)?;
                Ok(json!(*lock(&self.runtime(i).stats)))
            }),
            c if c.starts_with("files.") => self.files_cmd(c, a)?,
            c if c.starts_with("worlds.") => self.worlds_cmd(c, a)?,
            c if c.starts_with("backups.") => self.backups_cmd(c, a)?,
            "schedules.list" => Ok(json!(lock(&self.schedules).list())),
            "schedules.save" => self.save_schedule(a),
            "schedules.delete" => a
                .as_str()
                .ok_or_else(|| bad("Erwartet die ID der Aufgabe."))
                .and_then(|i| lock(&self.schedules).remove(i).map_err(internal))
                .map(|()| Value::Null),
            _ => return None,
        })
    }

    pub(crate) fn status_of(&self, id: &str) -> Status {
        lock(&self.runtimes).get(id).map_or(Status::Stopped, |r| r.proc.status())
    }

    /// Reserviert einen gestoppten Server für einen Eingriff in seine Dateien.
    pub(crate) fn reserve(&self, id: &str) -> Result<Reserved<'_>, ApiError> {
        self.record(id)?;
        let mut b = lock(&self.busy);
        if b.contains(id) {
            return Err(err(
                ErrorCode::Conflict,
                "An diesem Server wird gerade schon etwas geändert. Warte, bis das fertig ist.",
            ));
        }
        if !matches!(self.status_of(id), Status::Stopped | Status::Crashed) {
            return Err(err(ErrorCode::Conflict, "Stoppe den Server zuerst."));
        }
        b.insert(id.to_string());
        Ok(Reserved(self, id.to_string()))
    }

    /// Hält einen Server fest, den es in der Liste noch nicht gibt.
    pub(crate) fn hold(&self, id: &str) -> Reserved<'_> {
        lock(&self.busy).insert(id.to_string());
        Reserved(self, id.to_string())
    }

    /// Gibt eine schon eingetragene Sperre am Ende frei.
    pub(crate) fn release_later(&self, id: &str) -> Reserved<'_> {
        Reserved(self, id.to_string())
    }

    pub(crate) fn is_bedrock(r: &ServerRecord) -> bool {
        r.edition == "bedrock"
    }

    pub(crate) fn java_repair(&self) -> Res {
        if self.active_count() > 0 {
            return Err(err(ErrorCode::Conflict, "Stoppe zuerst alle Server, bevor du Java reparierst."));
        }
        let _one = lock(&self.java_lock);
        crate::javamgr::remove_all(&self.dirs.java()).map(Value::from).map_err(internal)
    }

    // ---------- Software ----------
    fn software_status(&self, id: &str) -> Res {
        let r = self.record(id)?;
        let current = r.extra.get("build").and_then(Value::as_str);
        let replaceable = r.loader == "pocketmine" || matches!(&r.launch, Launch::Jar { jar } if jar == "server.jar");
        let latest = if replaceable {
            install::latest(&r.loader, &r.mc_version, self.o.http.as_ref())?
        } else {
            None
        };
        let mut v = match &latest {
            None => json!({ "supported": false, "available": false,
                "reason": "Diese Server-Software wird nicht automatisch aktualisiert. Erstelle den Server für eine neue Version neu." }),
            Some(l) => json!({ "supported": true, "available": current != Some(l), "latest": l }),
        };
        if let Some(c) = current {
            v["current"] = c.into();
        }
        Ok(v)
    }

    /// Lädt den neuesten Build, sichert vorher den Server und ersetzt `server.jar`. Die alte Datei bleibt in `.trm` liegen.
    fn update_software(self: &Arc<Self>, id: &str) -> Res {
        let _busy = self.reserve(id)?;
        let st = self.software_status(id)?;
        if st["supported"] != true {
            return Err(bad(st["reason"].as_str().unwrap_or("Nicht unterstützt.")));
        }
        if st["available"] != true {
            return Err(err(ErrorCode::Conflict, "Die Server-Software ist bereits aktuell."));
        }
        let r = self.record(id)?;
        let dir = self.server_dir(id);
        let token = format!("update-{id}");
        self.progress(&token, "Backup wird angelegt …", None);
        self.backup_held(id, "vor-update")?;
        let tmp = dir.join(".trm/update");
        install::remove_tree(&tmp)
            .and_then(|()| fs::create_dir_all(&tmp))
            .map_err(internal)?;
        let p = |l: &str, pc: Option<f64>| self.progress(&token, l, pc);
        let result = install::Ctx {
            dir: &tmp,
            version: &r.mc_version,
            loader_version: None,
            java: Path::new(""),
            os: self.dirs.os,
            http: self.o.http.as_ref(),
            cancel: &self.shutting_down,
            progress: &p,
        }
        .install(&r.loader)
        .and_then(|new| {
            let name = match &r.launch {
                Launch::Exe { exe } => exe.as_str(),
                _ => "server.jar",
            };
            let (jar, old) = (dir.join(name), dir.join(".trm").join(format!("{name}.alt")));
            let had = jar.exists();
            if had {
                fs::rename(&jar, &old).map_err(internal)?;
            }
            let build = new.build.map(Value::from);
            let swapped = fs::rename(tmp.join(name), &jar).map_err(internal).and_then(|()| {
                self.change(id, |r| {
                    if let Some(b) = build {
                        r.extra.insert("build".into(), b);
                    }
                    if let Some(p) = new.pocketmine {
                        r.extra.insert("phpVersion".into(), p.php.into());
                        r.mc_version = p.mc;
                    }
                })
            });
            if swapped.is_err() && had {
                let _ = fs::rename(&old, &jar);
            }
            swapped
        });
        let _ = install::remove_tree(&tmp);
        result?;
        p("Fertig", Some(100.0));
        self.push_status(id);
        Ok(Value::Null)
    }

    /// Ändert einen Datensatz und speichert; schlägt das Speichern fehl, bleibt der alte Stand.
    pub(crate) fn change(&self, id: &str, f: impl FnOnce(&mut ServerRecord)) -> Result<(), ApiError> {
        let mut file = lock(&self.file);
        let i = file
            .servers
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| err(ErrorCode::NotFound, "Diesen Server gibt es nicht."))?;
        let before = file.servers[i].clone();
        f(&mut file.servers[i]);
        self.save(&file).inspect_err(|_| file.servers[i] = before)
    }

    pub(crate) fn set_props_at(dir: &Path, kv: &[(&str, String)]) -> Result<(), ApiError> {
        let f = dir.join("server.properties");
        let kv: Vec<(String, String)> = kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        properties::set(&f, &kv).map_err(bad)
    }

    pub(crate) fn port_props(r: &ServerRecord) -> Vec<(&'static str, String)> {
        let mut v = vec![("server-port", r.port.to_string())];
        if Self::is_bedrock(r) {
            v.push(("server-portv6", r.port.saturating_add(1).to_string()));
        }
        v
    }

    // ---------- Klonen und Importieren ----------
    fn clone_server(self: &Arc<Self>, a: &Value) -> Res {
        let id = id_of(a)?;
        let name = create::name(a)?;
        let _busy = self.reserve(id)?;
        let r = self.record(id)?;
        let i = info::get(&r.loader).ok_or_else(|| bad("Unbekannte Server-Software."))?;
        let port = self.claim_port(i.default_port, i.bedrock)?;
        let bedrock = bedrock_port(&r).map(|_| self.claim_port(19132, true)).transpose()?;
        let (port, bedrock) = (port.port(), bedrock.as_ref().map(Claim::port));
        let (nid, _id) = self.claim_id(&name);
        let (src, dest) = (self.server_dir(id), self.server_dir(&nid));
        let made = (|| {
            let skip = |p: &Path| {
                p.strip_prefix(&src)
                    .is_ok_and(|p| [".trm", "logs", "crash-reports"].iter().any(|x| p == Path::new(x)))
            };
            copy_tree(&src, &dest, &skip).map_err(internal)?;
            let mut n = r.clone();
            n.id = nid.clone();
            n.name = name;
            n.port = port;
            n.autostart = false;
            n.extra.insert("createdAt".into(), chrono_now().into());
            if let Some(b) = bedrock {
                n.extra.insert("bedrockPort".into(), b.into());
                let conf = dest.join("plugins/Geyser-Spigot/config.yml");
                if fs::read_to_string(&conf).is_ok_and(|t| t.contains(geyser::CONFIG_MARK)) {
                    fs::write(conf, geyser::config(b, port)).map_err(internal)?;
                }
            }
            if i.proxy {
                n.extra.insert(crate::proxy::OWN_PORT.into(), true.into());
            } else {
                Self::set_props_at(&dest, &Self::port_props(&n))?;
            }
            self.add_record(n)
        })();
        self.finish_new(&nid, &dest, made)
    }

    pub(crate) fn finish_new(self: &Arc<Self>, id: &str, dir: &Path, made: Result<ServerRecord, ApiError>) -> Res {
        match made {
            Ok(r) => {
                self.push_status(id);
                serde_json::to_value(r).map_err(internal)
            }
            Err(e) => {
                let _ = install::remove_tree(dir);
                Err(e)
            }
        }
    }

    fn import_folder(self: &Arc<Self>, a: &Value) -> Res {
        let name = create::name(a)?;
        create::eula(a)?;
        let i = create::loader(a)?;
        let version = create::version(a)?;
        let ram = create::ram(a)?;
        let path = PathBuf::from(arg(a, "path")?);
        if !path.is_absolute() || !path.is_dir() {
            return Err(bad("Der Ordner existiert nicht."));
        }
        let src = path.canonicalize().map_err(internal)?;
        // Bei einer frischen Installation gibt es den Ordner noch nicht.
        fs::create_dir_all(self.dirs.servers()).map_err(internal)?;
        let own = self.dirs.servers().canonicalize().map_err(internal)?;
        let data = self.dirs.data.canonicalize().map_err(internal)?;
        if src.starts_with(&own) || own.starts_with(&src) || src == data || src.parent().is_none() {
            return Err(bad("Dieser Ordner kann nicht importiert werden."));
        }
        let launch = install::detect_launch(&src, i.id, self.dirs.os).ok_or_else(|| {
            bad(if i.bedrock {
                let exe = if i.id == "bedrock" {
                    install::bedrock_exe(self.dirs.os)
                } else {
                    trm_loaders::pocketmine::FILE.into()
                };
                format!("Im Ordner fehlt das Programm „{exe}“.")
            } else {
                "Im Ordner wurde keine Server-JAR gefunden (erwartet: server.jar oder genau eine .jar-Datei).".into()
            })
        })?;
        let props = properties::parse(&properties::read(&src.join("server.properties")).map_err(internal)?);
        let wanted = props.get("server-port").and_then(|p| p.parse::<u16>().ok()).filter(|p| *p >= 1024);
        let claim = self.claim_port(wanted.unwrap_or(i.default_port), i.bedrock)?;
        let port = claim.port();
        let (id, _id) = self.claim_id(&name);
        let dir = self.server_dir(&id);
        let made = (|| {
            copy_tree(&src, &dir, &|_| false).map_err(internal)?;
            let now = chrono_now();
            let mut extra = Map::new();
            extra.insert("jvmPreset".into(), "aikar".into());
            if let Some(m) = install::java_major(i.id, &version, self.o.http.as_ref())? {
                extra.insert("javaMajor".into(), m.into());
            }
            extra.insert("eulaAcceptedAt".into(), if i.proxy { Value::Null } else { now.clone().into() });
            extra.insert("createdAt".into(), now.clone().into());
            if let Launch::Exe { exe } = &launch {
                install::make_executable(&dir.join(exe)).map_err(internal)?;
            }
            let r = new_record(&id, &name, i, &version, port, ram, launch, extra);
            if !i.proxy {
                if !i.bedrock {
                    write_eula(&dir, &now)?;
                }
                Self::set_props_at(&dir, &Self::port_props(&r))?;
            }
            self.add_record(r)
        })();
        self.finish_new(&id, &dir, made)
    }

    // ---------- Icon ----------
    fn set_icon(&self, a: &Value) -> Res {
        let r = self.record(id_of(a)?)?;
        if Self::is_bedrock(&r) || info::get(&r.loader).is_none_or(|i| i.proxy) {
            return Err(bad("Dieser Server-Typ unterstützt kein Icon."));
        }
        let b = base64::engine::general_purpose::STANDARD
            .decode(arg(a, "png")?)
            .map_err(|_| bad("Das Icon muss ein PNG sein."))?;
        if !(24..=100_000).contains(&b.len()) || !b.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(bad("Das Icon muss ein PNG sein."));
        }
        if b[16..24] != [0, 0, 0, 64, 0, 0, 0, 64] {
            return Err(bad("Das Icon muss 64 x 64 Pixel groß sein."));
        }
        done(crate::files::write_atomic(&self.server_dir(&r.id).join("server-icon.png"), &b))
    }

    fn get_icon(&self, id: &str) -> Res {
        self.record(id)?;
        Ok(match fs::read(self.server_dir(id).join("server-icon.png")) {
            Ok(b) => format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b)).into(),
            Err(_) => Value::Null,
        })
    }

    // ---------- Spieler ----------
    fn profile(self: &Arc<Self>, a: &Value) -> Res {
        let (id, name) = (id_of(a)?, arg(a, "name")?);
        self.record(id)?;
        let Some(mut p) = lock(&self.runtime(id).tracker).profile(name, now_ms()) else {
            return Ok(Value::Null);
        };
        let dir = self.server_dir(id);
        let has = |file: &str| {
            fs::read_to_string(dir.join(file))
                .ok()
                .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
                .is_some_and(|l| l.iter().any(|e| e["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))))
        };
        p["flags"] = json!({ "op": has("ops.json"), "banned": has("banned-players.json"),
            "whitelisted": has("whitelist.json") || has("allowlist.json") });
        Ok(p)
    }

    fn player_action(self: &Arc<Self>, a: &Value) -> Res {
        let r = self.record(id_of(a)?)?;
        if info::get(&r.loader).is_none_or(|i| i.proxy) {
            return Err(bad("Auf Proxys sind Spieleraktionen nicht verfügbar."));
        }
        let c = players::action(&r.loader, arg(a, "action")?, arg(a, "name")?, a.get("arg").and_then(Value::as_str)).map_err(bad)?;
        self.command(&json!({ "id": r.id, "command": c })).map(|()| Value::Null)
    }

    fn positions(self: &Arc<Self>, id: &str) -> Res {
        self.record(id)?;
        let rt = self.runtime(id);
        let Some((port, pw)) = rt.rcon_access().filter(|_| rt.proc.status() == Status::Running) else {
            return Ok(json!([]));
        };
        let limit = Duration::from_secs(3);
        Ok(self.o.rt.block_on(async {
            let mut out = Vec::new();
            for name in rt.proc.players().into_iter().filter(|n| players::queryable(n)).take(50) {
                let ask = |what: &str| format!("data get entity {name} {what}");
                let Ok(t) = rcon::command(port, &pw, &ask("Pos"), limit).await else {
                    continue;
                };
                let Some([x, y, z]) = players::parse_pos(&t) else { continue };
                let dim = rcon::command(port, &pw, &ask("Dimension"), limit).await.unwrap_or_default();
                out.push(json!({ "name": name, "x": x, "y": y, "z": z, "dim": players::parse_dimension(&dim) }));
            }
            json!(out)
        }))
    }

    // ---------- Dateien ----------
    pub fn files(&self, id: &str) -> Result<ServerFiles, ApiError> {
        self.record(id)?;
        Ok(ServerFiles::new(self.server_dir(id)))
    }

    fn files_cmd(&self, c: &str, a: &Value) -> Option<Res> {
        let run = |what: &str| -> Option<Res> {
            Some((|| {
                let f = self.files(id_of(a)?)?;
                match what {
                    "list" => f.list(arg(a, "path")?).map_err(bad_op),
                    "read" => f.read(arg(a, "path")?).map_err(bad_op),
                    "write" => done(f.write(arg(a, "path")?, arg(a, "content")?)),
                    "mkdir" => done(f.mkdir(arg(a, "path")?)),
                    "delete" => done(f.delete(arg(a, "path")?)),
                    "rename" => done(f.rename(arg(a, "from")?, arg(a, "to")?)),
                    "unzip" => done(f.unzip(arg(a, "path")?)),
                    _ => {
                        let p: Vec<PathBuf> =
                            serde_json::from_value(a["paths"].clone()).map_err(|_| bad("Erwartet eine Liste von Dateien."))?;
                        f.upload(arg(a, "dir")?, &p).map(Value::from).map_err(bad_op)
                    }
                }
            })())
        };
        match c.strip_prefix("files.")? {
            w @ ("list" | "read" | "write" | "mkdir" | "delete" | "rename" | "unzip" | "upload") => run(w),
            _ => None,
        }
    }

    // ---------- Speichern anhalten, Backups, Welten ----------
    /// Hält das Speichern eines laufenden Servers an, damit die Dateien zusammenpassen, und führt dann `f` aus.
    /// Ein gestoppter Server bleibt währenddessen reserviert, damit er nicht mittendrin startet; bei `held` hat das der Aufrufer schon getan.
    pub(crate) fn with_saved<T>(self: &Arc<Self>, id: &str, held: bool, f: impl FnOnce() -> Result<T, String>) -> Result<T, ApiError> {
        let r = self.record(id)?;
        let rt = self.runtime(id);
        // Zwei Backups gleichzeitig: Das erste würde das Speichern wieder einschalten, während das zweite noch liest.
        let _one = lock(&rt.save_lock);
        let handle = &self.o.rt;
        let mut busy = None;
        for _ in 0..360 {
            match rt.proc.status() {
                Status::Starting | Status::Stopping => {}
                Status::Running => break,
                Status::Stopped | Status::Crashed if held => break,
                Status::Stopped | Status::Crashed => match self.reserve(id) {
                    Ok(b) => {
                        busy = Some(b);
                        break;
                    }
                    // Er ist gerade in diesem Moment gestartet.
                    Err(_) if matches!(rt.proc.status(), Status::Starting | Status::Running) => {}
                    Err(e) => return Err(e),
                },
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        if busy.is_some() || rt.proc.status() != Status::Running || info::get(&r.loader).is_some_and(|i| i.proxy) {
            return f().map_err(bad_op);
        }
        let bedrock = Self::is_bedrock(&r);
        /// Schaltet das Speichern auf jedem Weg wieder ein, auch bei einem Fehler.
        struct Resume<'a>(&'a Runtime, &'a tokio::runtime::Handle, &'static str);
        impl Drop for Resume<'_> {
            fn drop(&mut self) {
                let _ = self.1.block_on(self.0.proc.send(self.2));
            }
        }
        let _resume = Resume(&rt, handle, if bedrock { "save resume" } else { "save-on" });
        let mut rx = rt.proc.subscribe();
        let marks: &[&str] = if bedrock {
            &["Files are now ready to be copied"]
        } else {
            &["Saved the game", "Saved the world", "All dimensions are saved"]
        };
        let saved = handle.block_on(async {
            for c in if bedrock {
                ["save hold", "save query"]
            } else {
                ["save-off", "save-all flush"]
            } {
                rt.proc.send(c).await.ok()?;
            }
            let wait = async {
                loop {
                    match tokio::time::timeout(Duration::from_secs(1), rx.recv()).await {
                        Ok(Ok(Event::Line(l))) if marks.iter().any(|m| l.contains(m)) => return true,
                        Ok(Ok(Event::Exit(_)) | Err(tokio::sync::broadcast::error::RecvError::Closed)) => return false,
                        Ok(_) => {}
                        // Bedrock meldet erst auf Nachfrage, wann die Dateien bereit sind.
                        Err(_) if bedrock => drop(rt.proc.send("save query").await),
                        Err(_) => {}
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(60), wait).await.ok()
        });
        if saved.is_none() && rt.proc.status() == Status::Running {
            self.log(
                id,
                &rt,
                "[TRM-Craft] Der Server hat das Speichern nicht bestätigt. Die Sicherung läuft trotzdem weiter.",
            );
        }
        f().map_err(bad_op)
    }

    pub fn backup_dir(&self, r: &ServerRecord) -> Result<PathBuf, ApiError> {
        match r.extra.get("backup").and_then(|b| b["dir"].as_str()).filter(|d| !d.is_empty()) {
            None => Ok(self.dirs.data.join("backups").join(&r.id)),
            Some(d) if Path::new(d).is_absolute() => Ok(Path::new(d).join("TRM-Craft").join(&r.id)),
            Some(d) => Err(bad(format!(
                "Der Backup-Ordner „{d}“ passt nicht zu diesem Betriebssystem. Wähle in den Server-Einstellungen einen anderen."
            ))),
        }
    }

    fn keep(r: &ServerRecord) -> usize {
        r.extra
            .get("backup")
            .and_then(|b| b["keep"].as_u64())
            .map_or(10, |k| k.clamp(1, 200) as usize)
    }

    pub(crate) fn backup(self: &Arc<Self>, id: &str, label: Option<&str>) -> Result<backups::Info, ApiError> {
        self.backup_as(id, false, label)
    }

    /// Backup eines Servers, den der Aufrufer schon reserviert hat.
    pub(crate) fn backup_held(self: &Arc<Self>, id: &str, label: &str) -> Result<backups::Info, ApiError> {
        self.backup_as(id, true, Some(label))
    }

    fn backup_as(self: &Arc<Self>, id: &str, held: bool, label: Option<&str>) -> Result<backups::Info, ApiError> {
        let r = self.record(id)?;
        let (src, dir) = (self.server_dir(id), self.backup_dir(&r)?);
        let made = self.with_saved(id, held, || backups::create(&src, &dir, Self::keep(&r), label, Local::now()))?;
        if !made.missing.is_empty() {
            let list = made.missing.join(", ");
            self.note(
                id,
                &format!("[TRM-Craft] Backup ohne diese Dateien, weil der laufende Server sie sperrt: {list}. Für ein vollständiges Backup stoppe den Server."),
            );
        }
        Ok(made)
    }

    fn backups_cmd(self: &Arc<Self>, c: &str, a: &Value) -> Option<Res> {
        let what = c.strip_prefix("backups.")?;
        if !["list", "create", "delete", "restore"].contains(&what) {
            return None;
        }
        Some((|| {
            let r = self.record(id_of(a)?)?;
            let dir = self.backup_dir(&r)?;
            match what {
                "list" => Ok(json!(backups::list(&dir))),
                "create" => self.backup(&r.id, a["label"].as_str()).map(|i| json!(i)),
                "delete" => done(backups::delete(&dir, arg(a, "file")?)),
                _ => {
                    let _busy = self.reserve(&r.id)?;
                    let s = self.server_dir(&r.id);
                    backups::restore(&s, &dir, Self::keep(&r), arg(a, "file")?).map_err(bad_op)?;
                    // Der Port kann sich seit dem Backup geändert haben; es gilt der aktuelle.
                    if info::get(&r.loader).is_some_and(|i| !i.proxy) {
                        Self::set_props_at(&s, &Self::port_props(&r))?;
                    }
                    Ok(Value::Null)
                }
            }
        })())
    }

    fn worlds_cmd(self: &Arc<Self>, c: &str, a: &Value) -> Option<Res> {
        let what = c.strip_prefix("worlds.")?;
        if !["list", "setActive", "export", "import", "reset"].contains(&what) {
            return None;
        }
        Some((|| {
            let r = self.record(id_of(a)?)?;
            if info::get(&r.loader).is_none_or(|i| i.proxy) {
                return Err(bad("Ein Proxy hat keine Welten."));
            }
            let (dir, b) = (self.server_dir(&r.id), Self::is_bedrock(&r));
            match what {
                "list" => Ok(json!(worlds::list(&dir, b))),
                "export" => {
                    let dest = PathBuf::from(arg(a, "dest")?);
                    let name = arg(a, "name")?;
                    self.with_saved(&r.id, false, || worlds::export(&dir, b, name, &dest))
                        .map(|()| Value::Null)
                }
                "import" => {
                    let _busy = self.reserve(&r.id)?;
                    let root = worlds::root(&dir, b);
                    fs::create_dir_all(&root).map_err(internal)?;
                    worlds::import(Path::new(arg(a, "zipPath")?), &root, "world", false)
                        .map(Value::from)
                        .map_err(bad_op)
                }
                _ => {
                    let _busy = self.reserve(&r.id)?;
                    let name = arg(a, "name")?;
                    if !worlds::exists(&dir, b, name) {
                        return Err(err(ErrorCode::NotFound, "Welt nicht gefunden."));
                    }
                    if what == "setActive" {
                        Self::set_props_at(&dir, &[("level-name", name.to_string())])?;
                    } else {
                        // Vor dem Löschen immer sichern.
                        self.backup_held(&r.id, &format!("vor-reset-{name}"))?;
                        worlds::reset(&dir, b, name).map_err(bad_op)?;
                    }
                    Ok(Value::Null)
                }
            }
        })())
    }

    // ---------- Zeitpläne ----------
    fn save_schedule(&self, a: &Value) -> Res {
        let t: Task = serde_json::from_value(a.clone()).map_err(|e| bad(format!("Ungültige Aufgabe: {e}")))?;
        self.record(&t.server_id)?;
        let t = lock(&self.schedules).upsert(t, now_ms(), random_hex(4)).map_err(bad)?;
        Ok(json!(t))
    }

    /// Führt fällige Aufgaben aus, jede in einem eigenen Thread (ein Backup darf andere Aufgaben nicht aufhalten).
    pub fn run_schedules(self: &Arc<Self>, now: chrono::DateTime<Local>) -> usize {
        let due = lock(&self.schedules).due(now);
        let n = due.len();
        for t in due {
            let me = self.clone();
            self.o.rt.spawn_blocking(move || {
                if let Err(e) = me.run_task(&t) {
                    if me.record(&t.server_id).is_ok() {
                        let rt = me.runtime(&t.server_id);
                        let line = format!("[TRM-Craft] Geplante Aufgabe „{}“ fehlgeschlagen: {}", t.name, e.error);
                        me.log(&t.server_id, &rt, &line);
                        if matches!(t.action, schedule::Action::Backup) {
                            me.emit("servers.backupFailed", json!({ "id": t.server_id, "error": e.error }));
                        }
                    }
                }
            });
        }
        n
    }

    fn run_task(self: &Arc<Self>, t: &Task) -> Result<(), ApiError> {
        let id = t.server_id.as_str();
        let running = self.status_of(id) == Status::Running;
        match &t.action {
            schedule::Action::Backup => {
                self.record(id)?;
                let rt = self.runtime(id);
                // Dauert ein Backup länger als der Abstand, fällt das nächste aus.
                let one = rt.planned.try_lock();
                if matches!(one, Err(std::sync::TryLockError::WouldBlock)) {
                    return Ok(());
                }
                self.backup(id, Some("geplant")).map(drop)
            }
            // Einen gestoppten Server lässt ein geplanter Neustart in Ruhe: Er wurde bewusst ausgeschaltet.
            schedule::Action::Restart { warn_seconds } if running => self.restart_with_warning(id, *warn_seconds),
            schedule::Action::Command { command } if running => self.command(&json!({ "id": id, "command": command })),
            schedule::Action::Announce { message } if running => self.say(id, message),
            _ => Ok(()),
        }
    }

    pub(crate) fn say(self: &Arc<Self>, id: &str, text: &str) -> Result<(), ApiError> {
        let c = players::action("", "say", text, None).map_err(bad)?;
        self.command(&json!({ "id": id, "command": c }))
    }

    /// Kündigt den Neustart im Chat an (volle Zeit, dann bei 30 und 10 Sekunden) und startet dann neu.
    pub fn restart_with_warning(self: &Arc<Self>, id: &str, seconds: u32) -> Result<(), ApiError> {
        let rt = self.runtime(id);
        let mut marks = vec![seconds, 30, 10];
        marks.retain(|m| *m > 0 && *m <= seconds);
        marks.sort_unstable_by(|a, b| b.cmp(a));
        marks.dedup();
        for (i, left) in marks.iter().enumerate() {
            if rt.proc.status() != Status::Running {
                break;
            }
            self.say(id, &format!("Der Server startet in {left} Sekunden neu."))?;
            for _ in 0..(left - marks.get(i + 1).unwrap_or(&0)) {
                // Wird der Server währenddessen von Hand gestoppt oder die App beendet, startet hier nichts mehr.
                if rt.proc.status() != Status::Running || self.shutting_down.load(Ordering::SeqCst) {
                    return Ok(());
                }
                std::thread::sleep(self.o.second);
            }
        }
        self.stop(id)?;
        self.start(id)
    }

    /// Installiert die Java-Version, die ein Server braucht (oder `major`), und stellt den Server darauf ein.
    pub fn fix_java(&self, id: &str, major: Option<u32>) -> Result<u32, ApiError> {
        let r = self.record(id)?;
        let need = match major {
            Some(m) => m,
            None => install::java_major(&r.loader, &r.mc_version, self.o.http.as_ref())?
                .ok_or_else(|| bad("Dieser Server braucht kein Java."))?,
        };
        self.ensure_java(need, false, &format!("fix-{id}"))?;
        if extra_u32(&r, "javaMajor") != Some(need) {
            self.change(id, |r| drop(r.extra.insert("javaMajor".into(), need.into())))?;
            self.push_status(id);
        }
        Ok(need)
    }

    pub(crate) fn ports_free(&self, r: &ServerRecord) -> Result<(), ApiError> {
        if !port_free(r.port, Self::is_bedrock(r)) {
            return Err(err(
                ErrorCode::Conflict,
                format!(
                    "Port {} ist auf diesem PC bereits belegt. Beende das andere Programm oder ändere den Port des Servers.",
                    r.port
                ),
            ));
        }
        match bedrock_port(r) {
            Some(b) if !port_free(b, true) => Err(err(
                ErrorCode::Conflict,
                format!("Der Bedrock-Port {b} (UDP) ist auf diesem PC bereits belegt."),
            )),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use std::sync::mpsc;

    /// Eine App mit dem Server „a1“, den es nur als Eintrag und Ordner gibt.
    fn app(d: &Path, rt: &tokio::runtime::Runtime) -> Arc<crate::App> {
        let a = crate::tests::app_with(d, rt, MockHttp::default());
        let r = json!({"id":"a1","name":"A","loader":"vanilla","mcVersion":"1.21.4","dir":"a1","port":25565,"ramMb":1024,"javaMajor":21,"launch":{"type":"jar","jar":"server.jar"},"createdAt":"2026-01-01T00:00:00Z"});
        a.servers.add_record(serde_json::from_value(r).unwrap()).unwrap();
        fs::create_dir_all(a.servers.server_dir("a1").join("world")).unwrap();
        fs::write(a.servers.server_dir("a1").join("world/level.dat"), "x").unwrap();
        a
    }

    #[test]
    fn a_stopped_server_can_not_start_during_its_backup() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = app(d.path(), &rt);
        let s = &a.servers;
        s.with_saved("a1", false, || {
            assert_eq!(s.start("a1").unwrap_err().code, ErrorCode::Conflict);
            Ok(())
        })
        .unwrap();
        // Danach ist er wieder frei. Wer ihn schon selbst reserviert hat, kommt trotzdem an sein Backup.
        let held = s.reserve("a1").unwrap();
        assert_eq!(s.backup("a1", None).unwrap_err().code, ErrorCode::Conflict);
        s.backup_held("a1", "vor-update").unwrap();
        drop(held);
        s.backup("a1", None).unwrap();
    }

    #[test]
    fn planned_backups_do_not_pile_up() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = app(d.path(), &rt);
        let s = &a.servers;
        let t = json!({"id":"t","serverId":"a1","name":"B","enabled":true,"spec":{"kind":"interval","everyMinutes":1},"action":{"type":"backup"}});
        let t: Task = serde_json::from_value(t).unwrap();
        let live = s.runtime("a1");
        // Ein langes Backup läuft: Das erste geplante wartet, die nächsten fallen aus.
        let long = lock(&live.save_lock);
        let (tx, rx) = mpsc::channel();
        for _ in 0..3 {
            let (s, t, tx) = (s.clone(), t.clone(), tx.clone());
            std::thread::spawn(move || tx.send(s.run_task(&t).is_ok()));
        }
        let wait = |ms| rx.recv_timeout(Duration::from_millis(ms));
        assert_eq!((wait(5000), wait(5000)), (Ok(true), Ok(true)));
        assert!(wait(200).is_err());
        drop(long);
        assert_eq!(wait(10_000), Ok(true));
        let dir = s.backup_dir(&s.record("a1").unwrap()).unwrap();
        assert_eq!(backups::list(&dir).len(), 1);
        // Das nächste läuft wieder.
        s.run_task(&t).unwrap();
    }
}
