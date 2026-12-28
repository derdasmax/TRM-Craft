//! Test-Server: eine Kopie samt Welt zum Ausprobieren. Zurück in den echten Server kommen nur Mods, Plugins und Einstellungen.

use crate::confdoc::{self, Format};
use crate::configs::{hash, OWN};
use crate::files::write_atomic;
use crate::ops::copy_tree;
use crate::servers::{bad, bedrock_port, chrono_now, err, internal, Claim, Servers};
use crate::{install, properties, worlds, App};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use trm_core::process::Status;
use trm_core::records::ServerRecord;
use trm_loaders::{geyser, info};
use trm_remote::protocol::{ApiError, ErrorCode};

const BASE: &str = ".trm/test-base.json";
const GEYSER: &str = "plugins/Geyser-Spigot/config.yml";
/// Unterordner von `plugins`, in denen Plugins ihre laufenden Daten ablegen, tauchen in der Liste nicht als Vorschlag auf.
const SETTING_NAMES: [&str; 6] = ["config", "settings", "messages", "lang", "options", "permissions"];

/// Prüfsummen aller Mods, Plugins und Einstellungen. Einträge aus `server.properties` stehen einzeln darin.
type Prints = BTreeMap<String, String>;

#[derive(Debug, Clone, Serialize)]
struct Change {
    /// Pfad im Server-Ordner, bei Server-Einstellungen `server.properties#name`.
    path: String,
    area: &'static str,
    /// `added`, `changed` oder `removed`.
    kind: &'static str,
    group: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    /// Auch im echten Server geändert, seit es die Kopie gibt.
    conflict: bool,
    /// Vorausgewählt.
    chosen: bool,
}

fn jars(dir: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let n = e.file_name().into_string().ok()?;
        let base = n.strip_suffix(".disabled").unwrap_or(&n);
        (e.file_type().is_ok_and(|t| t.is_file()) && base.ends_with(".jar")).then_some(n)
    })
}

fn file_hash(p: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p).ok()?, &mut h).ok()?;
    Some(hex::encode(&h.finalize()[..8]))
}

/// Ports in der Konfiguration von Geyser, die TRM-Craft geschrieben hat.
fn geyser_ports(text: &str, bedrock: u16, java: u16) -> Option<String> {
    let c = |a: &str, b: &str, v: u16| (vec![a.to_string(), b.to_string()], json!(v));
    let all = [c("bedrock", "port", bedrock), c("remote", "port", java), c("java", "port", java)];
    let d = confdoc::read(text, Format::Yaml).ok()?;
    let here: Vec<_> = all.into_iter().filter(|x| d.entries.iter().any(|e| e.path == x.0)).collect();
    confdoc::apply(text, Format::Yaml, &here).ok()
}

impl Servers {
    fn ext_of(r: &ServerRecord) -> Option<&'static str> {
        info::get(&r.loader).and_then(|i| i.ext_folder)
    }

    fn prints(&self, id: &str) -> Result<Prints, ApiError> {
        let r = self.record(id)?;
        let dir = self.server_dir(id);
        let mut out = Prints::new();
        if let Some(ext) = Self::ext_of(&r) {
            for n in jars(&dir.join(ext)) {
                if let Some(h) = file_hash(&dir.join(ext).join(&n)) {
                    out.insert(format!("{ext}/{n}"), h);
                }
            }
        }
        for f in self.conf_find(id) {
            let p = dir.join(&f.path);
            if f.path == "server.properties" {
                for (k, v) in properties::parse(&properties::read(&p).map_err(internal)?) {
                    if !OWN.contains(&k.as_str()) {
                        out.insert(format!("server.properties#{k}"), v);
                    }
                }
                continue;
            }
            let Ok(b) = fs::read(&p) else { continue };
            // Ports unterscheiden sich in der Kopie immer und zählen nicht als Änderung.
            let same = (f.path == GEYSER)
                .then(|| geyser_ports(&String::from_utf8_lossy(&b), 1, 1))
                .flatten()
                .map(String::into_bytes);
            out.insert(f.path, hash(&same.unwrap_or(b)));
        }
        Ok(out)
    }

    fn save_base(&self, id: &str, p: &Prints) -> Result<(), ApiError> {
        let f = self.server_dir(id).join(BASE);
        fs::create_dir_all(f.parent().unwrap_or(&f)).map_err(internal)?;
        write_atomic(&f, &serde_json::to_vec(p).map_err(internal)?).map_err(internal)
    }

    /// Der echte Server zu einem Test-Server.
    fn original_of(&self, id: &str) -> Result<String, ApiError> {
        let r = self.record(id)?;
        let o = r
            .extra
            .get("testOf")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("Das ist kein Test-Server."))?;
        self.record(o)
            .map(|r| r.id)
            .map_err(|_| err(ErrorCode::NotFound, "Den echten Server zu dieser Kopie gibt es nicht mehr."))
    }

    fn test_create(self: &Arc<Self>, a: &Value) -> Result<Value, ApiError> {
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("");
        let token = a["token"].as_str().unwrap_or("");
        let r = self.record(id)?;
        let i = info::get(&r.loader).ok_or_else(|| bad("Unbekannte Server-Software."))?;
        if i.proxy {
            return Err(bad("Für einen Proxy gibt es keinen Test-Server, er hat keine Welt."));
        }
        if r.extra.contains_key("testOf") {
            return Err(bad("Das ist schon ein Test-Server."));
        }
        let twin = crate::servers::lock(&self.file)
            .servers
            .iter()
            .find(|x| x.extra.get("testOf").and_then(Value::as_str) == Some(id))
            .map(|x| x.name.clone());
        if let Some(n) = twin {
            return Err(err(
                ErrorCode::Conflict,
                format!("Es gibt schon einen Test-Server: „{n}“. Lösche ihn zuerst, wenn du eine frische Kopie willst."),
            ));
        }
        let (src, bedrock) = (self.server_dir(id), Self::is_bedrock(&r));
        self.progress(token, "Platz wird geprüft …", None);
        let size = worlds::dir_size(&src);
        if fs4::available_space(&self.dirs.data).is_ok_and(|f| f < size + 1024 * 1024 * 1024) {
            let gb = (size as f64 / 1_073_741_824.0 * 10.0).ceil() / 10.0;
            return Err(err(
                ErrorCode::Conflict,
                format!("Für die Kopie sind {gb} GB nötig, so viel ist auf der Festplatte nicht frei."),
            ));
        }
        let port = self.claim_port(r.port.saturating_add(1).max(1024), i.bedrock)?;
        let bport = bedrock_port(&r).map(|b| self.claim_port(b.saturating_add(1), true)).transpose()?;
        let (port, bport) = (port.port(), bport.as_ref().map(Claim::port));
        // 32 Zeichen sind das Limit für Namen.
        let name = format!("{} (Test)", r.name.chars().take(25).collect::<String>().trim_end());
        let (nid, _id) = self.claim_id(&name);
        let _new = self.hold(&nid);
        let dest = self.server_dir(&nid);
        self.progress(token, "Server und Welt werden kopiert …", None);
        let made = self
            .with_saved(id, false, || {
                let skip = |p: &Path| {
                    p.strip_prefix(&src)
                        .is_ok_and(|p| [".trm", "logs", "crash-reports", "backups"].iter().any(|x| p == Path::new(x)))
                };
                copy_tree(&src, &dest, &skip).map_err(|e| format!("Die Kopie ist fehlgeschlagen: {e}"))
            })
            .and_then(|()| {
                let mut n = r.clone();
                (n.id, n.name, n.port) = (nid.clone(), name, port);
                (n.autostart, n.auto_restart) = (false, false);
                n.smart_start.enabled = false;
                let mut set = |k: &str, v: Value| drop(n.extra.insert(k.into(), v));
                set("createdAt", chrono_now().into());
                set("testOf", id.into());
                if let Some(b) = bport {
                    set("bedrockPort", b.into());
                    let conf = dest.join(GEYSER);
                    if let Ok(t) = fs::read_to_string(&conf).map(|t| (t.contains(geyser::CONFIG_MARK), t)) {
                        let new = if t.0 {
                            Some(geyser::config(b, port))
                        } else {
                            geyser_ports(&t.1, b, port)
                        };
                        if let Some(new) = new {
                            fs::write(&conf, new).map_err(internal)?;
                        }
                    }
                }
                Self::set_props_at(&dest, &Self::port_props(&n))?;
                // Herkunft und Versionen der Mods gehören zur Kopie dazu.
                let idx = src.join(".trm/mods.json");
                if idx.is_file() {
                    fs::create_dir_all(dest.join(".trm")).map_err(internal)?;
                    fs::copy(idx, dest.join(".trm/mods.json")).map_err(internal)?;
                }
                let rec = self.add_record(n)?;
                self.save_base(&nid, &self.prints(&nid)?)?;
                Ok(rec)
            });
        if bedrock {
            self.progress(token, "Fertig", Some(100.0));
        }
        self.finish_new(&nid, &dest, made)
    }

    fn test_changes(&self, id: &str) -> Result<Vec<Change>, ApiError> {
        let real = self.original_of(id)?;
        let base: Prints = fs::read(self.server_dir(id).join(BASE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| bad("Zu dieser Kopie fehlt die Liste vom Anfang. Lege einen neuen Test-Server an."))?;
        let (test, real_now) = (self.prints(id)?, self.prints(&real)?);
        let ext = Self::ext_of(&self.record(id)?).unwrap_or("mods");
        let edited = |p: &str| self.conf_history(id, p).is_dir();
        let groups: BTreeMap<String, String> = self.conf_find(id).into_iter().map(|f| (f.path, f.group)).collect();
        let keys: std::collections::BTreeSet<&String> = base.keys().chain(test.keys()).collect();
        let mut out = Vec::new();
        for k in keys {
            let (b, t, r) = (base.get(k), test.get(k), real_now.get(k));
            if t == b || t == r {
                continue;
            }
            let jar = k.starts_with(&format!("{ext}/")) && k.trim_end_matches(".disabled").ends_with(".jar");
            let prop = k.strip_prefix("server.properties#");
            let kind = match (b, t) {
                (None, _) => "added",
                (_, None) => "removed",
                _ => "changed",
            };
            // Eine fehlende Einstellungsdatei hat meist der Server selbst entfernt. Der echte behält sie.
            if kind == "removed" && !jar {
                continue;
            }
            let conflict = r != b;
            let file = k.rsplit('/').next().unwrap_or(k).to_lowercase();
            let setting = k.starts_with("config/")
                || k.contains("/serverconfig/")
                || SETTING_NAMES.iter().any(|n| file.starts_with(n))
                || !k.contains('/');
            let new = kind == "added" && r.is_none();
            out.push(Change {
                area: if jar {
                    ext
                } else if prop.is_some() {
                    "properties"
                } else {
                    "settings"
                },
                kind,
                group: if jar || prop.is_some() {
                    String::new()
                } else {
                    groups.get(k).cloned().unwrap_or_default()
                },
                from: prop.and(r.cloned()),
                to: prop.and(t.cloned()),
                conflict,
                chosen: !conflict && (jar || prop.is_some() || new || setting || edited(k)),
                path: k.clone(),
            });
        }
        out.sort_by_key(|c| {
            (
                if c.area == ext {
                    0
                } else if c.area == "settings" {
                    1
                } else {
                    2
                },
                c.path.to_lowercase(),
            )
        });
        Ok(out)
    }

    fn test_apply(self: &Arc<Self>, a: &Value) -> Result<Value, ApiError> {
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("");
        let real = self.original_of(id)?;
        let mut all = self.test_changes(id)?;
        match a["paths"].as_array() {
            Some(p) => {
                let want: HashSet<&str> = p.iter().filter_map(Value::as_str).collect();
                all.retain(|c| want.contains(c.path.as_str()));
            }
            None => all.retain(|c| c.chosen),
        }
        if all.is_empty() {
            return Err(bad("Es ist keine Änderung ausgewählt."));
        }
        let ran = self.status_of(&real) == Status::Running;
        if ran {
            self.say(&real, "Der Server startet gleich neu, um Änderungen zu übernehmen.")?;
            self.stop(&real)?;
        }
        let r = (|| {
            let _busy = self.reserve(&real)?;
            self.note(&real, "[TRM-Craft] Backup vor der Übernahme aus dem Test-Server …");
            let b = self.backup_held(&real, "vor-uebernahme")?;
            self.apply_files(id, &real, &all)?;
            // Übernommenes ist ab jetzt der gemeinsame Stand.
            let f = self.server_dir(id).join(BASE);
            let mut base: Prints = fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let now = self.prints(id)?;
            for c in &all {
                match now.get(&c.path) {
                    Some(h) => base.insert(c.path.clone(), h.clone()),
                    None => base.remove(&c.path),
                };
            }
            self.save_base(id, &base)?;
            self.note(
                &real,
                &format!("[TRM-Craft] {} Änderungen aus dem Test-Server übernommen.", all.len()),
            );
            Ok(json!({ "applied": all.len(), "backup": b.file, "restarted": ran }))
        })();
        if ran {
            // Auch nach einem Fehler läuft der echte Server wieder.
            let up = self.start(&real);
            if r.is_ok() {
                up?;
            }
        }
        r
    }

    /// Ganz oder gar nicht: Bei einem Fehler liegt danach wieder jede alte Datei an ihrem Platz.
    fn apply_files(&self, test: &str, real: &str, all: &[Change]) -> Result<(), ApiError> {
        let (from, to) = (self.server_dir(test), self.server_dir(real));
        let old = to.join(".trm/uebernahme");
        install::remove_tree(&old).map_err(internal)?;
        fs::create_dir_all(&old).map_err(internal)?;
        let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        let mut put_aside = |p: &Path| -> std::io::Result<()> {
            let keep = old.join(moved.len().to_string());
            let had = p.is_file();
            if had {
                fs::copy(p, &keep)?;
            }
            moved.push((p.to_path_buf(), had.then_some(keep)));
            Ok(())
        };
        let done = (|| -> Result<(), ApiError> {
            let props: Vec<(&str, String)> = all
                .iter()
                .filter_map(|c| Some((c.path.strip_prefix("server.properties#")?, c.to.clone()?)))
                .collect();
            if !props.is_empty() {
                put_aside(&to.join("server.properties")).map_err(internal)?;
                Self::set_props_at(&to, &props)?;
            }
            for c in all.iter().filter(|c| !c.path.starts_with("server.properties#")) {
                let (src, dest) = (from.join(&c.path), to.join(&c.path));
                put_aside(&dest).map_err(internal)?;
                if c.kind == "removed" {
                    fs::remove_file(&dest)
                        .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
                        .map_err(internal)?;
                    continue;
                }
                let mut b = fs::read(&src).map_err(internal)?;
                if c.path == GEYSER {
                    let r = self.record(real)?;
                    if let Some(t) = bedrock_port(&r).and_then(|p| geyser_ports(&String::from_utf8_lossy(&b), p, r.port)) {
                        b = t.into_bytes();
                    }
                }
                fs::create_dir_all(dest.parent().unwrap_or(&to)).map_err(internal)?;
                write_atomic(&dest, &b).map_err(internal)?;
            }
            // Woher die übernommenen Mods stammen, sonst fänden sie keine Updates mehr.
            let read = |d: &Path| -> Value {
                fs::read(d.join(".trm/mods.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or(json!({ "version": 1, "files": {} }))
            };
            let (src, mut dst) = (read(&from), read(&to));
            let files = dst["files"].as_object().cloned().unwrap_or_default();
            let mut files: Map<String, Value> = files;
            for c in all.iter().filter(|c| c.path.trim_end_matches(".disabled").ends_with(".jar")) {
                let n = c.path.trim_end_matches(".disabled").rsplit('/').next().unwrap_or("");
                match src["files"].get(n) {
                    Some(m) => drop(files.insert(n.into(), m.clone())),
                    None if c.kind == "removed" => drop(files.remove(n)),
                    None => {}
                }
            }
            dst["files"] = files.into();
            let idx = to.join(".trm/mods.json");
            put_aside(&idx).map_err(internal)?;
            write_atomic(&idx, dst.to_string().as_bytes()).map_err(internal)
        })();
        if done.is_err() {
            for (p, keep) in moved.iter().rev() {
                let _ = match keep {
                    Some(k) => fs::copy(k, p).map(drop),
                    None => fs::remove_file(p),
                };
            }
        }
        let _ = install::remove_tree(&old);
        done
    }
}

impl App {
    pub(crate) fn test_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let s = &self.servers;
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("");
        Some(match c.strip_prefix("test.")? {
            "create" => s.test_create(a),
            "changes" => (|| {
                let real = s.record(&s.original_of(id)?)?;
                let test = s.record(id)?;
                Ok(json!({
                    "original": { "id": real.id, "name": real.name, "running": s.status_of(&real.id) == Status::Running },
                    // Andere Software oder Version wird nicht übernommen, Mods dafür passen dann vielleicht nicht.
                    "otherVersion": real.mc_version != test.mc_version || real.loader != test.loader,
                    "changes": s.test_changes(id)?,
                }))
            })(),
            "apply" => s.test_apply(a),
            "delete" => (|| {
                if !s.record(id)?.extra.contains_key("testOf") {
                    return Err(bad("Das ist kein Test-Server."));
                }
                if s.status_of(id) != Status::Stopped && s.status_of(id) != Status::Crashed {
                    s.stop(id)?;
                }
                s.delete(id).map(|()| Value::Null)
            })(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;

    #[test]
    fn copies_and_brings_back_only_settings_and_mods() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, MockHttp::default());
        let rec = json!({ "id": "a1", "name": "Überleben", "loader": "paper", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "autostart": true, "launch": { "type": "jar", "jar": "server.jar" }, "bedrockPort": 19132, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let dir = a.servers.server_dir("a1");
        let w = |d: &Path, p: &str, t: &str| {
            let f = d.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, t).unwrap();
        };
        w(&dir, "server.properties", "server-port=25565\npvp=true\nmotd=Hallo\n");
        w(&dir, "world/level.dat", "echte welt");
        w(&dir, "plugins/A.jar", "a1");
        w(&dir, "plugins/B.jar", "b1");
        w(&dir, "plugins/A/config.yml", "x: 1\n");
        w(&dir, "plugins/A/homes.yml", "max: 1\n");
        w(&dir, "plugins/B/config.yml", "y: 1\n");
        w(&dir, GEYSER, "bedrock:\n  port: 19132\nremote:\n  port: 25565\nmotd: a\n");
        w(
            &dir,
            ".trm/mods.json",
            r#"{"version":1,"files":{"A.jar":{"source":"modrinth"},"B.jar":{"source":"modrinth"}}}"#,
        );

        let t = a.handle("test.create", json!({ "id": "a1" })).unwrap();
        let id = t["id"].as_str().unwrap();
        assert_eq!(
            (t["name"].as_str(), t["testOf"].as_str(), t["autostart"].as_bool()),
            (Some("Überleben (Test)"), Some("a1"), Some(false))
        );
        assert_ne!(t["port"], 25565);
        let td = a.servers.server_dir(id);
        assert!(fs::read_to_string(td.join(GEYSER))
            .unwrap()
            .contains(&format!("remote:\n  port: {}\n", t["port"])));
        assert!(a
            .handle("test.create", json!("a1"))
            .unwrap_err()
            .error
            .contains("schon einen Test-Server"));
        assert!(a.handle("test.create", json!(id)).is_err());
        let changes = || a.handle("test.changes", json!(id)).unwrap()["changes"].as_array().unwrap().clone();
        assert!(changes().is_empty(), "Ports allein sind keine Änderung: {:?}", changes());

        w(&td, "world/level.dat", "test welt");
        w(&td, "ops.json", "[1]");
        w(&td, "plugins/A.jar", "a2");
        fs::remove_file(td.join("plugins/B.jar")).unwrap();
        w(&td, "plugins/C.jar", "c1");
        w(&td, "plugins/A/config.yml", "x: 2\n");
        w(&td, "plugins/A/homes.yml", "max: 9\n");
        w(&td, "plugins/B/config.yml", "y: 2\n");
        w(&dir, "plugins/B/config.yml", "y: 3\n");
        w(&td, "server.properties", "server-port=1\npvp=false\nmotd=Hallo\n");
        w(
            &td,
            ".trm/mods.json",
            r#"{"version":1,"files":{"A.jar":{"source":"modrinth","version":"2"},"C.jar":{"source":"hangar"}}}"#,
        );
        let c = changes();
        let of = |p: &str| c.iter().find(|x| x["path"] == p).unwrap_or(&Value::Null).clone();
        assert_eq!(c.len(), 7, "{c:?}");
        assert_eq!(
            (of("plugins/B.jar")["kind"].as_str(), of("plugins/C.jar")["kind"].as_str()),
            (Some("removed"), Some("added"))
        );
        assert_eq!(
            (
                of("plugins/A/homes.yml")["chosen"].as_bool(),
                of("plugins/A/config.yml")["chosen"].as_bool()
            ),
            (Some(false), Some(true))
        );
        assert_eq!(
            (
                of("plugins/B/config.yml")["conflict"].as_bool(),
                of("plugins/B/config.yml")["chosen"].as_bool()
            ),
            (Some(true), Some(false))
        );
        assert_eq!(of("server.properties#pvp")["to"], "false");

        let r = a.handle("test.apply", json!({ "id": id })).unwrap();
        assert_eq!(r["applied"], 5);
        let read = |p: &str| fs::read_to_string(dir.join(p)).unwrap();
        assert_eq!(
            (
                read("world/level.dat").as_str(),
                read("plugins/A.jar").as_str(),
                read("plugins/A/homes.yml").as_str()
            ),
            ("echte welt", "a2", "max: 1\n")
        );
        assert_eq!(read("server.properties"), "server-port=25565\npvp=false\nmotd=Hallo\n");
        assert!(!dir.join("plugins/B.jar").exists() && !dir.join("ops.json").exists() && !dir.join(".trm/uebernahme").exists());
        let idx: Value = serde_json::from_str(&read(".trm/mods.json")).unwrap();
        assert!(idx["files"]["B.jar"].is_null() && idx["files"]["C.jar"]["source"] == "hangar" && idx["files"]["A.jar"]["version"] == "2");
        assert_eq!(changes().len(), 2, "Übernommenes ist erledigt");
        assert!(a.handle("backups.list", json!("a1")).unwrap()[0]["file"]
            .as_str()
            .unwrap()
            .contains("vor-uebernahme"));

        assert!(a.handle("test.delete", json!("a1")).is_err(), "der echte Server ist sicher");
        a.handle("test.delete", json!(id)).unwrap();
        assert!(!td.exists() && dir.exists());
    }
}
