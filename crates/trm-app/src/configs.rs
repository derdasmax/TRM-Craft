//! Einstellungen von Mods und Plugins: Dateien finden, als Formular oder Text bearbeiten, jede Änderung rückgängig machen.

use crate::confdoc::{self, Format};
use crate::files::{write_atomic, ServerFiles};
use crate::servers::{bad, err, internal, now_ms, Servers};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use trm_loaders::info;
use trm_remote::protocol::{ApiError, ErrorCode};

const MAX_SIZE: u64 = 1024 * 1024;
const MAX_FILES: usize = 800;
const KEEP: usize = 30;
/// Das sind Listen und Spielstände, keine Einstellungen.
const NOT_FILES: [&str; 13] = [
    "ops.json",
    "whitelist.json",
    "allowlist.json",
    "permissions.json",
    "banned-players.json",
    "banned-ips.json",
    "usercache.json",
    "usernamecache.json",
    "version_history.json",
    ".fabric-api.json",
    "eula.txt",
    "help.yml",
    "resource_packs.json",
];
const NOT_DIRS: [&str; 19] = [
    "tasks",
    "logs",
    "crash-reports",
    "libraries",
    "versions",
    "cache",
    "world",
    "userdata",
    "playerdata",
    "players",
    "data",
    "backups",
    "libs",
    "web",
    "tmp",
    "stats",
    "advancements",
    "schematics",
    "node_modules",
];
/// Diese Werte setzt TRM-Craft bei jedem Start selbst.
pub(crate) const OWN: [&str; 8] = [
    "server-port",
    "server-portv6",
    "query.port",
    "enable-rcon",
    "rcon.port",
    "rcon.password",
    "broadcast-rcon-to-ops",
    "level-name",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Version {
    id: String,
    at: u64,
    size: u64,
}

pub(crate) fn hash(b: &[u8]) -> String {
    hex::encode(&Sha256::digest(b)[..8])
}

pub(crate) struct Found {
    pub(crate) path: String,
    pub(crate) group: String,
    size: u64,
    modified: u64,
    format: Format,
}

fn walk(dir: &Path, rel: &str, group: &str, depth: usize, out: &mut Vec<Found>) {
    let mut list: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    list.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in list {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let low = name.to_lowercase();
        let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        // Verknüpfungen könnten aus dem Server-Ordner hinausführen.
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if depth > 0 && !low.starts_with('.') && !low.starts_with("tmp") && !NOT_DIRS.contains(&low.as_str()) {
                // In `plugins/<Name>` gehört alles zu diesem Plugin; in `config/<Name>` genauso.
                let g = if matches!(rel, "plugins" | "config" | "mods") {
                    name.as_str()
                } else {
                    group
                };
                walk(&e.path(), &path, g, depth - 1, out);
            }
        } else if t.is_file() && !NOT_FILES.contains(&low.as_str()) {
            let (Some(format), Ok(m)) = (confdoc::format_of(&low), e.metadata()) else {
                continue;
            };
            if m.len() > MAX_SIZE || low == "server.jar" || (rel.is_empty() && format == Format::Text) {
                continue;
            }
            let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            // `config/create-common.toml` und `config/create-client.toml` gehören zusammen.
            let g = if rel == "config" {
                let base = name.rsplit_once('.').map_or(name.as_str(), |x| x.0);
                ["-common", "-server", "-client", "_common", "_server"]
                    .iter()
                    .find_map(|s| base.strip_suffix(s))
                    .unwrap_or(base)
                    .to_string()
            } else {
                group.to_string()
            };
            out.push(Found {
                path,
                group: g,
                size: m.len(),
                modified: modified.map_or(0, |d| d.as_millis() as u64),
                format,
            });
        }
    }
}

impl Servers {
    pub(crate) fn conf_find(&self, id: &str) -> Vec<Found> {
        let dir = self.server_dir(id);
        let mut v = Vec::new();
        walk(&dir, "", "Server", 0, &mut v);
        for d in ["config", "plugins", "mods", "defaultconfigs"] {
            walk(&dir.join(d), d, d, 4, &mut v);
        }
        // Forge legt manche Einstellungen in die Welt.
        let t = crate::properties::read(&dir.join("server.properties")).unwrap_or_default();
        let world = crate::properties::parse(&t)
            .get("level-name")
            .cloned()
            .unwrap_or_else(|| "world".into());
        let w = format!("{world}/serverconfig");
        if crate::paths::relative(&w).is_ok() {
            walk(&dir.join(&w), &w, "Welt", 1, &mut v);
        }
        v
    }

    /// Pfad auf der Platte. Nur Einstellungsdateien, nie etwas anderes aus dem Server-Ordner.
    fn conf_path(&self, id: &str, rel: &str) -> Result<(PathBuf, Format), ApiError> {
        self.record(id)?;
        let p = ServerFiles::new(self.server_dir(id)).path(rel).map_err(bad)?;
        let f = confdoc::format_of(rel).ok_or_else(|| bad("Das ist keine Einstellungsdatei."))?;
        let m = std::fs::metadata(&p).map_err(|_| err(ErrorCode::NotFound, "Die Datei gibt es nicht mehr."))?;
        if !m.is_file() || m.len() > MAX_SIZE {
            return Err(bad("Die Datei ist zu groß für diese Ansicht."));
        }
        Ok((p, f))
    }

    pub(crate) fn conf_history(&self, id: &str, rel: &str) -> PathBuf {
        let name = rel.replace('\\', "/").trim_matches('/').to_string();
        self.server_dir(id).join(".trm/config-verlauf").join(hash(name.as_bytes()))
    }

    fn conf_versions(dir: &Path) -> Vec<Version> {
        let mut v: Vec<Version> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                Some(Version {
                    at: n.strip_suffix(".alt")?.split('-').next()?.parse().ok()?,
                    size: e.metadata().ok()?.len(),
                    id: n,
                })
            })
            .collect();
        v.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        v
    }

    /// Hebt den jetzigen Inhalt auf, bevor er sich ändert.
    fn conf_keep(&self, id: &str, rel: &str, old: &[u8]) -> Result<(), ApiError> {
        let dir = self.conf_history(id, rel);
        std::fs::create_dir_all(&dir).map_err(internal)?;
        let mut at = now_ms();
        while dir.join(format!("{at}.alt")).exists() {
            at += 1;
        }
        write_atomic(&dir.join(format!("{at}.alt")), old).map_err(internal)?;
        for v in Self::conf_versions(&dir).iter().skip(KEEP) {
            let _ = std::fs::remove_file(dir.join(&v.id));
        }
        Ok(())
    }

    fn conf_text(p: &Path) -> Result<(String, String), ApiError> {
        let b = std::fs::read(p).map_err(internal)?;
        let h = hash(&b);
        // Alte Latin-1-Dateien würden beim Speichern beschädigt.
        let t = String::from_utf8(b)
            .map_err(|_| bad("Die Datei ist nicht in UTF-8 gespeichert. Bearbeite sie unter „Dateien“ oder in einem Editor."))?;
        Ok((t, h))
    }

    fn conf_view(self: &Arc<Self>, id: &str, rel: &str) -> Result<Value, ApiError> {
        let (p, f) = self.conf_path(id, rel)?;
        let (text, h) = Self::conf_text(&p)?;
        let mut v = json!({
            "path": rel, "format": f, "text": text, "hash": h, "entries": [], "more": false,
            "history": Self::conf_versions(&self.conf_history(id, rel)),
            "running": self.status_of(id) != trm_core::process::Status::Stopped,
        });
        match confdoc::read(&text, f) {
            Ok(d) => {
                v["entries"] = confdoc::to_json(&d);
                v["more"] = d.more.into();
                if rel == "server.properties" {
                    for e in v["entries"].as_array_mut().into_iter().flatten() {
                        if e["path"][0].as_str().is_some_and(|k| OWN.contains(&k)) {
                            e["fixed"] = true.into();
                            e["comment"] = "Diesen Wert verwaltet TRM-Craft. Du änderst ihn in den Server-Einstellungen.".into();
                            if e["path"][0] == "rcon.password" {
                                e["value"] = "•••".into();
                            }
                        }
                    }
                }
            }
            Err(p) => v["problem"] = json!(p),
        }
        Ok(v)
    }

    fn conf_check(text: &str, old: &str, f: Format) -> Value {
        match confdoc::read(text, f) {
            Ok(_) => json!({ "ok": true, "moved": confdoc::moved(old, text, f) }),
            Err(p) => json!({ "ok": false, "problem": p, "moved": [] }),
        }
    }

    fn conf_save(self: &Arc<Self>, id: &str, rel: &str, a: &Value) -> Result<Value, ApiError> {
        let (p, f) = self.conf_path(id, rel)?;
        let (old, h) = Self::conf_text(&p)?;
        if a["hash"].as_str().is_some_and(|x| x != h) {
            return Err(err(
                ErrorCode::Conflict,
                "Die Datei wurde inzwischen anderswo geändert, zum Beispiel vom Server. Lade sie neu und trage deine Änderung noch einmal ein.",
            ));
        }
        let new = if let Some(t) = a["text"].as_str() {
            if t.len() as u64 > MAX_SIZE {
                return Err(bad("Der Text ist zu lang."));
            }
            if let Err(p) = confdoc::read(t, f) {
                return Err(bad(format!(
                    "Zeile {}: {}{}",
                    p.line,
                    p.message,
                    p.hint.map(|h| format!(" {h}")).unwrap_or_default()
                )));
            }
            t.to_string()
        } else {
            #[derive(Deserialize)]
            struct Change {
                path: Vec<String>,
                value: Value,
            }
            let c: Vec<Change> = serde_json::from_value(a["changes"].clone()).map_err(|_| bad("Erwartet eine Liste von Änderungen."))?;
            if rel == "server.properties" && c.iter().any(|c| c.path.first().is_some_and(|k| OWN.contains(&k.as_str()))) {
                return Err(bad("Diesen Wert verwaltet TRM-Craft. Du änderst ihn in den Server-Einstellungen."));
            }
            let c: Vec<_> = c.into_iter().map(|c| (c.path, c.value)).collect();
            confdoc::apply(&old, f, &c).map_err(bad)?
        };
        if new != old {
            self.conf_keep(id, rel, old.as_bytes())?;
            write_atomic(&p, new.as_bytes()).map_err(internal)?;
            self.note(id, &format!("[TRM-Craft] {rel} geändert."));
        }
        self.conf_view(id, rel)
    }

    pub(crate) fn conf_cmd(self: &Arc<Self>, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("configs.")?;
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("");
        let rel = a["path"].as_str().unwrap_or("");
        Some(match what {
            "list" => self.record(id).map(|r| {
                let files = self.conf_find(id);
                let full = files.len() >= MAX_FILES;
                let ext = info::get(&r.loader).and_then(|i| i.ext_folder);
                json!({ "more": full, "folder": ext, "files": files.iter().map(|f| json!({ "path": f.path, "group": f.group, "size": f.size, "modified": f.modified, "format": f.format })).collect::<Vec<_>>() })
            }),
            "read" => self.conf_view(id, rel),
            "check" => (|| {
                let (p, f) = self.conf_path(id, rel)?;
                let old = Self::conf_text(&p)?.0;
                Ok(Self::conf_check(a["text"].as_str().unwrap_or(""), &old, f))
            })(),
            "save" => self.conf_save(id, rel, a),
            // Ohne `version`: die letzte Änderung zurücknehmen.
            "undo" => (|| {
                let (p, _) = self.conf_path(id, rel)?;
                let dir = self.conf_history(id, rel);
                let all = Self::conf_versions(&dir);
                let want = a["version"].as_str();
                let v = all
                    .iter()
                    .find(|v| want.is_none_or(|w| v.id == w))
                    .ok_or_else(|| err(ErrorCode::NotFound, "Es gibt keine ältere Fassung mehr."))?;
                let old = std::fs::read(dir.join(&v.id)).map_err(internal)?;
                if want.is_some() {
                    let now = std::fs::read(&p).map_err(internal)?;
                    self.conf_keep(id, rel, &now)?;
                }
                write_atomic(&p, &old).map_err(internal)?;
                if want.is_none() {
                    let _ = std::fs::remove_file(dir.join(&v.id));
                }
                self.note(id, &format!("[TRM-Craft] {rel}: frühere Fassung wiederhergestellt."));
                self.conf_view(id, rel)
            })(),
            "search" => self.record(id).and_then(|_| {
                let q = a["query"].as_str().unwrap_or("").trim().to_lowercase();
                if q.len() < 2 {
                    return Err(bad("Gib mindestens zwei Zeichen ein."));
                }
                let mut hits = Vec::new();
                for f in self.conf_find(id) {
                    let Ok((t, _)) = Self::conf_text(&self.server_dir(id).join(&f.path)) else { continue };
                    // Die meisten Dateien enthalten das Wort gar nicht; dann entfällt das Auswerten.
                    if !t.to_lowercase().contains(&q) {
                        continue;
                    }
                    let Ok(d) = confdoc::read(&t, f.format) else { continue };
                    for e in d.entries {
                        let v = e.value.as_str().map_or_else(|| e.value.to_string(), str::to_string);
                        let secret = f.path == "server.properties" && e.path[0] == "rcon.password";
                        if !secret && (e.path.join(".").to_lowercase().contains(&q) || v.to_lowercase().contains(&q) || e.comment.to_lowercase().contains(&q)) {
                            let v: String = v.chars().take(120).collect();
                            hits.push(json!({ "path": f.path, "group": f.group, "key": e.path, "value": v, "line": e.line }));
                        }
                        if hits.len() >= 200 {
                            return Ok(json!(hits));
                        }
                    }
                }
                Ok(json!(hits))
            }),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;

    #[test]
    fn finds_saves_and_undoes() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, MockHttp::default());
        let rec = json!({ "id": "a1", "name": "a1", "loader": "paper", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let dir = a.servers.server_dir("a1");
        let w = |p: &str, t: &str| {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        };
        w("server.properties", "server-port=25565\nrcon.password=geheim\npvp=true\n");
        w("ops.json", "[]");
        w(
            "plugins/EssentialsX/config.yml",
            "# Farbe\nops-name-color: 'none'\nspawn:\n  delay: 3\n",
        );
        w("plugins/EssentialsX/userdata/1.yml", "a: 1\n");
        w("plugins/Chunky/tasks/world.properties", "cancelled=false\n");
        w("plugins/spark/tmp-client/about.txt", "x");
        w("config/create-common.toml", "[a]\nb = 1\n");
        let l = a.handle("configs.list", json!("a1")).unwrap();
        let names: Vec<_> = l["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["path"].as_str().unwrap(), f["group"].as_str().unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                ("server.properties", "Server"),
                ("config/create-common.toml", "create"),
                ("plugins/EssentialsX/config.yml", "EssentialsX")
            ]
        );

        let p = "plugins/EssentialsX/config.yml";
        let v = a.handle("configs.read", json!({ "id": "a1", "path": p })).unwrap();
        assert_eq!(
            (v["entries"][0]["comment"].as_str(), v["history"].as_array().map(Vec::len)),
            (Some("Farbe"), Some(0))
        );
        let change = json!({ "id": "a1", "path": p, "hash": v["hash"], "changes": [{ "path": ["spawn", "delay"], "value": 5 }] });
        let n = a.handle("configs.save", change.clone()).unwrap();
        assert!(n["text"].as_str().unwrap().contains("  delay: 5\n") && n["history"].as_array().unwrap().len() == 1);
        assert_eq!(
            a.handle("configs.save", change).unwrap_err().code,
            ErrorCode::Conflict,
            "Datei ist inzwischen eine andere"
        );

        let broken = "spawn:\n    delay: 3\n  x: 1\n";
        let c = a.handle("configs.check", json!({ "id": "a1", "path": p, "text": broken })).unwrap();
        assert_eq!((c["ok"].as_bool(), c["problem"]["line"].as_u64()), (Some(false), Some(3)));
        let e = a
            .handle("configs.save", json!({ "id": "a1", "path": p, "text": broken }))
            .unwrap_err();
        assert!(e.error.starts_with("Zeile 3:"), "{}", e.error);

        let u = a.handle("configs.undo", json!({ "id": "a1", "path": p })).unwrap();
        assert!(u["text"].as_str().unwrap().contains("delay: 3") && u["history"].as_array().unwrap().is_empty());
        assert!(a.handle("configs.undo", json!({ "id": "a1", "path": p })).is_err());

        let s = a.handle("configs.search", json!({ "id": "a1", "query": "DELAY" })).unwrap();
        assert_eq!((s.as_array().unwrap().len(), s[0]["key"][1].as_str()), (1, Some("delay")));
        assert_eq!(
            a.handle("configs.search", json!({ "id": "a1", "query": "geheim" })).unwrap(),
            json!([])
        );
        let own = json!({ "id": "a1", "path": "server.properties", "changes": [{ "path": ["server-port"], "value": 1 }] });
        assert!(a.handle("configs.save", own).is_err());
        for bad in ["../x.yml", ".trm/mods.json", "server.jar"] {
            assert!(a.handle("configs.read", json!({ "id": "a1", "path": bad })).is_err(), "{bad}");
        }
    }
}
