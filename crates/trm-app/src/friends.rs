//! Modpack für Freunde: baut aus den Mods des Servers eine `.mrpack`-Datei, die Prism Launcher, die Modrinth App und andere öffnen.
//! Nur was ein Spieler braucht, kommt hinein. Ändern sich die Mods, entsteht von selbst eine neue Version.

use crate::files::write_atomic;
use crate::http::{enc, json_request, HttpFetch};
use crate::servers::{bad, err, internal, lock, now_ms, random_hex, Servers};
use crate::{modsources, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha512};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use trm_core::records::ServerRecord;
use trm_loaders::{forge, info};
use trm_remote::protocol::{ApiError, ErrorCode};
use trm_remote::share::Pack;
use zip::write::SimpleFileOptions;

/// Werkzeuge, die nur der Server braucht, bei Modrinth aber als „im Spiel möglich“ stehen.
const SERVER_TOOLS: [&str; 5] = ["chunky", "chunkyborder", "spark", "luckperms", "ledger"];
/// Größer wird die Beschreibung einer Mod nie.
const MAX_INFO: u64 = 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
struct Mod {
    title: String,
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    sha1: String,
    size: u64,
    /// `modrinth` (wird von dort geladen) oder `file` (liegt im Pack).
    from: String,
    included: bool,
    /// `client`, `server` oder `manual`: warum dabei oder nicht.
    why: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Change {
    version: u32,
    at: u64,
    added: Vec<String>,
    removed: Vec<String>,
    updated: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Meta {
    token: String,
    version: u32,
    built: u64,
    file: String,
    size: u64,
    shared: bool,
    loader: String,
    loader_version: String,
    address: Option<String>,
    mods: Vec<Mod>,
    /// Von Hand festgelegt: Datei → dabei oder nicht.
    choice: BTreeMap<String, bool>,
    changes: Vec<Change>,
    /// Woran eine Änderung erkannt wird, ohne jede Datei zu lesen.
    print: String,
    /// Die letzte automatische Fassung ging schief.
    error: Option<String>,
}

fn zipped(jar: &Path, name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(fs::File::open(jar).ok()?).ok()?;
    let mut t = String::new();
    z.by_name(name).ok()?.take(MAX_INFO).read_to_string(&mut t).ok()?;
    Some(t)
}

/// Steht in der Mod selbst, dass nur der Server sie braucht?
fn server_only(jar: &Path) -> bool {
    let env = |file: &str, at: &str| {
        let v: Option<Value> = zipped(jar, file).and_then(|t| serde_json::from_str(&t).ok());
        let e = v.and_then(|v| v.pointer(at)?.as_str().map(str::to_lowercase));
        e.is_some_and(|e| e == "server" || e == "dedicated_server")
    };
    let forge = |file: &str| {
        zipped(jar, file).is_some_and(|t| {
            t.lines().any(|l| {
                let l: String = l.split('#').next().unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect();
                l.starts_with("displayTest=") && l.contains("IGNORE_SERVER_VERSION")
            })
        })
    };
    env("fabric.mod.json", "/environment")
        || env("quilt.mod.json", "/minecraft/environment")
        || forge("META-INF/mods.toml")
        || forge("META-INF/neoforge.mods.toml")
}

/// Die Serverliste von Minecraft mit genau diesem Server (unkomprimiertes NBT).
fn servers_dat(name: &str, ip: &str) -> Vec<u8> {
    let text = |v: &mut Vec<u8>, s: &str| {
        let b: Vec<u8> = s.chars().filter(|c| (*c as u32) < 0x1_0000).collect::<String>().into_bytes();
        let n = b.len().min(200);
        let n = (0..=n).rev().find(|n| std::str::from_utf8(&b[..*n]).is_ok()).unwrap_or(0);
        v.extend((n as u16).to_be_bytes());
        v.extend(&b[..n]);
    };
    // Compound "" { List "servers" [ Compound { String name, String ip } ] }
    let mut v = vec![10, 0, 0, 9];
    text(&mut v, "servers");
    v.push(10);
    v.extend(1i32.to_be_bytes());
    for (k, x) in [("name", name), ("ip", ip)] {
        v.push(8);
        text(&mut v, k);
        text(&mut v, x);
    }
    v.extend([0, 0]);
    v
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Servers {
    fn pack_dir(&self, id: &str) -> PathBuf {
        self.server_dir(id).join(".trm/modpack")
    }
    fn pack_meta(&self, id: &str) -> Option<Meta> {
        serde_json::from_slice(&fs::read(self.pack_dir(id).join("modpack.json")).ok()?).ok()
    }
    fn pack_save(&self, id: &str, m: &Meta) -> Result<(), ApiError> {
        let d = self.pack_dir(id);
        fs::create_dir_all(&d).map_err(internal)?;
        write_atomic(&d.join("modpack.json"), &serde_json::to_vec_pretty(m).map_err(internal)?).map_err(internal)
    }
    fn mods_dir(&self, r: &ServerRecord) -> Option<PathBuf> {
        let ok = matches!(r.loader.as_str(), "fabric" | "quilt" | "forge" | "neoforge");
        let ext = info::get(&r.loader).and_then(|i| i.ext_folder).filter(|_| ok)?;
        Some(self.server_dir(&r.id).join(ext))
    }
    /// Eingeschaltete Mods.
    fn pack_jars(&self, r: &ServerRecord) -> Vec<(String, PathBuf, fs::Metadata)> {
        let mut v: Vec<_> = self
            .mods_dir(r)
            .and_then(|d| fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().into_string().ok().filter(|n| n.ends_with(".jar"))?;
                let m = e.metadata().ok().filter(fs::Metadata::is_file)?;
                Some((n, e.path(), m))
            })
            .collect();
        v.sort_by_key(|x| x.0.to_lowercase());
        v
    }
    fn pack_print(&self, r: &ServerRecord, choice: &BTreeMap<String, bool>) -> String {
        let mut h = Sha1::new();
        for (n, _, m) in self.pack_jars(r) {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            h.update(format!("{n}|{}|{}|{:?};", m.len(), t.map_or(0, |d| d.as_millis()), choice.get(&n)));
        }
        h.update(format!("{}|{}|{:?}|{}", r.loader, r.mc_version, r.extra.get("build"), r.name));
        hex::encode(h.finalize())
    }
}

impl App {
    /// Version des Mod-Loaders. Bei übernommenen Servern steht sie nur im Ordner der Bibliotheken.
    fn pack_loader(&self, r: &ServerRecord) -> Result<String, String> {
        let (lib, http) = (self.servers.server_dir(&r.id).join("libraries"), self.servers.o.http.as_ref());
        let newest = |p: &str| -> Option<String> {
            let dir = fs::read_dir(lib.join(p)).ok()?;
            let mut v: Vec<String> = dir
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            v.sort_by(|a, b| crate::security::cmp_version(a, b));
            v.pop()
        };
        let strip = |v: String| v.strip_prefix(&format!("{}-", r.mc_version)).map_or(v.clone(), str::to_string);
        if let Some(b) = r
            .extra
            .get("build")
            .and_then(|b| b.as_str().map(str::to_string))
            .filter(|b| b.contains('.'))
        {
            return Ok(strip(b));
        }
        let known = match r.loader.as_str() {
            "fabric" => newest("net/fabricmc/fabric-loader"),
            "quilt" => newest("org/quiltmc/quilt-loader"),
            "forge" => newest("net/minecraftforge/forge").map(strip),
            _ => newest("net/neoforged/neoforge"),
        };
        if let Some(v) = known {
            return Ok(v);
        }
        let f = HttpFetch(http);
        match r.loader.as_str() {
            "forge" => forge::resolve_forge(&r.mc_version, None, &f)
                .map(|x| x.version)
                .map_err(|e| e.to_string()),
            "neoforge" => forge::resolve_neoforge(&r.mc_version, None, &f)
                .map(|x| x.version)
                .map_err(|e| e.to_string()),
            l => {
                let url = if l == "quilt" {
                    "https://meta.quiltmc.org/v3/versions/loader"
                } else {
                    "https://meta.fabricmc.net/v2/versions/loader"
                };
                let v = json_request(http, "Mod-Loader", "GET", url, &[], None)?;
                let v = v
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x["version"].as_str())
                    .find(|v| !v.contains("beta"));
                v.map(str::to_string)
                    .ok_or_else(|| "Die Version des Mod-Loaders ist nicht bekannt.".into())
            }
        }
    }

    /// Adresse, mit der Freunde beitreten.
    fn pack_address(&self, r: &ServerRecord) -> Option<String> {
        self.join_info(r)["java"]["address"].as_str().map(str::to_string)
    }

    /// Baut die Datei neu. `false`, wenn sich am Inhalt nichts geändert hat.
    fn pack_build(&self, id: &str) -> Result<bool, ApiError> {
        let s = &self.servers;
        let r = s.record(id)?;
        if s.mods_dir(&r).is_none() {
            return Err(bad("Auf diesem Server brauchen Freunde keine Mods. Es genügt die Adresse."));
        }
        let jars = s.pack_jars(&r);
        let old = s.pack_meta(id).unwrap_or_default();
        let print = s.pack_print(&r, &old.choice);
        let net = |e: String| err(ErrorCode::Network, e);
        let http = s.o.http.as_ref();

        // 1. Prüfsummen; was Modrinth kennt, wird von dort geladen und bläht die Datei nicht auf.
        let mut sums: Vec<(String, String)> = Vec::new();
        for (_, p, _) in &jars {
            let b = fs::read(p).map_err(internal)?;
            sums.push((hex::encode(Sha1::digest(&b)), hex::encode(Sha512::digest(&b))));
        }
        let all: Vec<String> = sums.iter().map(|x| x.0.clone()).collect();
        let known = if all.is_empty() {
            json!({})
        } else {
            modsources::modrinth_known(http, &all).map_err(net)?
        };
        let ids: Vec<&str> = known
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, v)| v["project_id"].as_str())
            .collect();
        let projects = if ids.is_empty() {
            json!([])
        } else {
            modsources::modrinth_projects(http, &ids).map_err(net)?
        };
        let project = |id: &Value| projects.as_array().into_iter().flatten().find(|p| p["id"] == *id);

        // 2. Wer gehört hinein?
        let (mut mods, mut files, mut own) = (Vec::new(), Vec::new(), Vec::new());
        for ((name, path, meta), (sha1, sha512)) in jars.iter().zip(&sums) {
            let hit = &known[sha1.as_str()];
            let p = project(&hit["project_id"]);
            let side = p.and_then(|p| p["client_side"].as_str()).unwrap_or("unknown");
            let tool = side != "required" && p.and_then(|p| p["slug"].as_str()).is_some_and(|s| SERVER_TOOLS.contains(&s));
            let client = match side {
                _ if tool => false,
                "required" | "optional" => true,
                "unsupported" => false,
                _ => !server_only(path),
            };
            let included = old.choice.get(name).copied().unwrap_or(client);
            let source = hit["files"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["hashes"]["sha1"] == sha1.as_str());
            // Die Regeln für `.mrpack` erlauben nur bestimmte Quellen.
            let url = source
                .and_then(|f| f["url"].as_str())
                .filter(|u| u.starts_with("https://cdn.modrinth.com/"));
            if included {
                match url {
                    Some(u) => {
                        let side = |k: &str| {
                            p.and_then(|p| p[k].as_str())
                                .filter(|v| *v != "unknown")
                                .unwrap_or("optional")
                                .to_string()
                        };
                        files.push(json!({
                            "path": format!("mods/{name}"), "hashes": { "sha1": sha1, "sha512": sha512 },
                            "env": { "client": "required", "server": side("server_side") }, "downloads": [u], "fileSize": meta.len(),
                        }));
                    }
                    None => own.push((name.clone(), path.clone())),
                }
            }
            let title = p
                .and_then(|p| p["title"].as_str())
                .map_or_else(|| name.trim_end_matches(".jar").to_string(), str::to_string);
            mods.push(Mod {
                title,
                file: name.clone(),
                version: hit["version_number"].as_str().map(str::to_string),
                sha1: sha1.clone(),
                size: meta.len(),
                from: if url.is_some() { "modrinth" } else { "file" }.into(),
                included,
                why: if old.choice.contains_key(name) {
                    "manual"
                } else if client {
                    "client"
                } else {
                    "server"
                }
                .into(),
            });
        }
        let loader_version = self.pack_loader(&r).map_err(net)?;
        let address = self.pack_address(&r);
        let inside =
            |m: &[Mod]| -> Vec<(String, String)> { m.iter().filter(|m| m.included).map(|m| (m.title.clone(), m.sha1.clone())).collect() };
        let same = old.version > 0
            && inside(&old.mods) == inside(&mods)
            && old.loader_version == loader_version
            && old.loader == r.loader
            // Ohne Internet ist die Adresse kurz unbekannt; das ist keine neue Fassung wert.
            && (address.is_none() || old.address == address)
            && s.pack_dir(id).join(&old.file).is_file();
        if same {
            let m = Meta {
                print,
                mods,
                error: None,
                ..old
            };
            s.pack_save(id, &m)?;
            return Ok(false);
        }

        // 3. Datei schreiben.
        let version = old.version + 1;
        let address = address.or(old.address.clone());
        let key = match r.loader.as_str() {
            "fabric" => "fabric-loader",
            "quilt" => "quilt-loader",
            l => l,
        };
        let mut deps = Map::new();
        deps.insert("minecraft".into(), r.mc_version.clone().into());
        deps.insert(key.into(), loader_version.clone().into());
        let index = json!({
            "formatVersion": 1, "game": "minecraft", "versionId": version.to_string(), "name": r.name,
            "summary": format!("Mods für den Server „{}“, erstellt mit TRM-Craft.", r.name), "files": files, "dependencies": deps,
        });
        let dir = s.pack_dir(id);
        fs::create_dir_all(&dir).map_err(internal)?;
        let file = format!("{}-{version}.mrpack", crate::servers::slug(&r.name));
        let tmp = dir.join("neu.part");
        let write = || -> Result<(), Box<dyn std::error::Error>> {
            let mut z = zip::ZipWriter::new(BufWriter::new(fs::File::create(&tmp)?));
            let o = SimpleFileOptions::default();
            z.start_file("modrinth.index.json", o)?;
            z.write_all(&serde_json::to_vec_pretty(&index)?)?;
            for (n, p) in &own {
                z.start_file(format!("overrides/mods/{n}"), o)?;
                std::io::copy(&mut fs::File::open(p)?, &mut z)?;
            }
            if let Some(a) = &address {
                z.start_file("client-overrides/servers.dat", o)?;
                z.write_all(&servers_dat(&r.name, a))?;
            }
            z.finish()?.flush()?;
            Ok(())
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&tmp);
            return Err(internal(format!("Das Modpack ließ sich nicht schreiben: {e}")));
        }
        fs::rename(&tmp, dir.join(&file)).map_err(internal)?;
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name();
            if n.to_string_lossy().ends_with(".mrpack") && n != file.as_str() {
                let _ = fs::remove_file(e.path());
            }
        }

        // 4. Was ist neu?
        let (a, b) = (inside(&old.mods), inside(&mods));
        let names = |v: &[(String, String)], other: &[(String, String)]| -> Vec<String> {
            v.iter()
                .filter(|x| !other.iter().any(|o| o.0 == x.0))
                .map(|x| x.0.clone())
                .collect()
        };
        let change = Change {
            version,
            at: now_ms(),
            added: if old.version == 0 { vec![] } else { names(&b, &a) },
            removed: names(&a, &b),
            updated: b
                .iter()
                .filter(|x| a.iter().any(|o| o.0 == x.0 && o.1 != x.1))
                .map(|x| x.0.clone())
                .collect(),
        };
        let mut changes = old.changes;
        changes.insert(0, change.clone());
        changes.truncate(20);
        let size = fs::metadata(dir.join(&file)).map_or(0, |m| m.len());
        let m = Meta {
            token: if old.token.is_empty() { random_hex(16) } else { old.token },
            version,
            built: now_ms(),
            file,
            size,
            shared: old.shared,
            loader: r.loader.clone(),
            loader_version,
            address,
            mods,
            choice: old.choice,
            changes,
            print,
            error: None,
        };
        s.pack_save(id, &m)?;
        s.emit(
            "servers.pack",
            json!({ "id": id, "name": r.name, "version": version, "change": change }),
        );
        Ok(true)
    }

    /// Hat sich an den Mods etwas geändert, entsteht eine neue Version. Nur für Server, die schon ein Modpack haben.
    pub(crate) fn pack_tick(&self) {
        let list: Vec<ServerRecord> = lock(&self.servers.file).servers.clone();
        for r in list {
            let Some(mut m) = self.servers.pack_meta(&r.id) else { continue };
            if m.version == 0 || self.servers.pack_print(&r, &m.choice) == m.print {
                continue;
            }
            // Während eine Mod noch geladen wird, entstünde eine halbe Fassung.
            let Ok(_one) = self.mods_lock.try_lock() else { return };
            if let Err(e) = self.pack_build(&r.id) {
                if m.error.as_ref() != Some(&e.error) {
                    self.warn(&format!("Modpack für „{}“ nicht erneuert: {}", r.name, e.error));
                    m.error = Some(e.error);
                    let _ = self.servers.pack_save(&r.id, &m);
                }
            }
        }
    }

    /// Alle Adressen, unter denen Freunde das Modpack bekommen.
    fn pack_links(&self, m: &Meta) -> Vec<Value> {
        let remote = self.setting("remote");
        let path = format!("/pack/{}", m.token);
        let mut v = Vec::new();
        if remote["enabled"] == true && self.remote.server.port().is_some() {
            if let Some(u) = self.remote_status()["publicUrl"].as_str() {
                v.push(json!({ "kind": "tunnel", "url": format!("{u}{path}") }));
            }
        }
        if let Some(p) = self.share.port() {
            for ip in self.sys.local_ips() {
                v.push(json!({ "kind": "lan", "url": format!("http://{ip}:{p}{path}") }));
            }
        }
        v
    }

    fn pack_view(&self, id: &str) -> Result<Value, ApiError> {
        let r = self.servers.record(id)?;
        let mut v = json!({ "supported": self.servers.mods_dir(&r).is_some(), "loader": r.loader, "pack": Value::Null, "links": [], "share": self.share.port(), "shareError": *lock(&self.share_error) });
        if let Some(m) = self.servers.pack_meta(id).filter(|m| m.version > 0) {
            if m.shared {
                let links = self.pack_links(&m);
                v["prism"] = links
                    .first()
                    .and_then(|l| l["url"].as_str())
                    .map(|u| format!("prismlauncher://import?url={}", enc(&format!("{u}/{}", m.file))))
                    .into();
                v["links"] = links.into();
            }
            v["outdated"] = (self.servers.pack_print(&r, &m.choice) != m.print).into();
            let mut p = serde_json::to_value(&m).map_err(internal)?;
            if let Some(o) = p.as_object_mut() {
                o.remove("print");
                o.remove("choice");
                o.remove("token");
            }
            v["pack"] = p;
        }
        Ok(v)
    }

    /// Freigabe ein- und ausschalten, wie es die Einstellungen sagen.
    pub(crate) fn share_sync(&self) {
        let s = self.setting("share");
        let e = if s["enabled"] == true {
            let port = s["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
            let r = self.share.start(&self.servers.o.rt, port, self.remote.side.clone());
            if r.is_err() {
                self.share.stop();
            }
            r.err()
        } else {
            self.share.stop();
            None
        };
        *lock(&self.share_error) = e;
    }

    pub(crate) fn pack_serve(&self, token: &str, file: bool) -> Option<Pack> {
        let ids: Vec<String> = lock(&self.servers.file).servers.iter().map(|r| r.id.clone()).collect();
        let (id, m) = ids
            .into_iter()
            .filter_map(|id| Some((id.clone(), self.servers.pack_meta(&id)?)))
            .find(|(_, m)| m.shared && m.version > 0 && m.token == token)?;
        if file {
            return Some(Pack::File {
                path: self.servers.pack_dir(&id).join(&m.file),
                name: m.file,
            });
        }
        let r = self.servers.record(&id).ok()?;
        Some(Pack::Page(self.pack_page(&r, &m)))
    }

    fn pack_page(&self, r: &ServerRecord, m: &Meta) -> String {
        let en = self.setting("general")["language"] == "en" || self.setting("language") == "en";
        let t = |de: &'static str, eng: &'static str| if en { eng } else { de };
        let base = self
            .pack_links(m)
            .first()
            .and_then(|l| l["url"].as_str().map(str::to_string))
            .unwrap_or_else(|| format!("/pack/{}", m.token));
        let prism = format!("prismlauncher://import?url={}", enc(&format!("{base}/{}", m.file)));
        let file = format!("/pack/{}/{}", m.token, enc(&m.file));
        let label = info::get(&r.loader).map_or(r.loader.as_str(), |i| i.label);
        let list: String = m
            .mods
            .iter()
            .filter(|x| x.included)
            .map(|x| format!("<li>{}<span>{}</span></li>", esc(&x.title), esc(x.version.as_deref().unwrap_or(""))))
            .collect();
        let news = m.changes.first().filter(|c| c.version > 1).map(|c| {
            let line = |a: &str, v: &[String]| {
                if v.is_empty() {
                    String::new()
                } else {
                    format!("<p><b>{a}:</b> {}</p>", esc(&v.join(", ")))
                }
            };
            format!(
                "<section><h2>{}</h2>{}{}{}</section>",
                t("Modpack aktualisiert", "Modpack updated"),
                line(t("Neu", "New"), &c.added),
                line(t("Aktualisiert", "Updated"), &c.updated),
                line(t("Entfernt", "Removed"), &c.removed)
            )
        });
        let addr = m.address.as_deref().map(|a| {
            format!(
                "<section><h2>{}</h2><code>{}</code></section>",
                t("Server-Adresse", "Server address"),
                esc(a)
            )
        });
        format!(
            r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex"><title>{name}</title><style>
:root{{color-scheme:light dark;--bg:#f5f5f7;--card:#fff;--text:#1d1d1f;--muted:#6e6e73;--line:#0000001a;--main:#248a3d}}@media(prefers-color-scheme:dark){{:root{{--bg:#000;--card:#1c1c1e;--text:#f5f5f7;--muted:#98989d;--line:#ffffff1f;--main:#30d158}}}}
*{{box-sizing:border-box}}body{{margin:0;background:var(--bg);color:var(--text);font:16px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}}main{{max-width:560px;margin:0 auto;padding:48px 20px}}h1{{font-size:34px;line-height:1.1;letter-spacing:-.02em;margin:0 0 6px}}h2{{font-size:17px;margin:0 0 6px}}p{{margin:0 0 4px}}.sub{{color:var(--muted);margin-bottom:24px}}
a.b{{display:block;text-align:center;padding:13px 18px;border-radius:12px;text-decoration:none;font-weight:600;margin-bottom:10px;background:var(--main);color:#fff}}@media(prefers-color-scheme:dark){{a.b{{color:#000}}}}a.b.two{{background:var(--card);color:var(--text)}}a.b:active{{opacity:.75}}a.b:focus-visible{{outline:3px solid var(--main);outline-offset:2px}}
section{{background:var(--card);border-radius:16px;padding:16px 18px;margin-top:14px}}ol,ul{{margin:0;padding-left:20px}}ul{{list-style:none;padding:0}}li span{{color:var(--muted);float:right;padding-left:12px}}ul li{{padding:7px 0;border-top:1px solid var(--line);overflow:hidden}}ul li:first-child{{border:0}}code{{font:15px ui-monospace,Consolas,monospace;user-select:all;overflow-wrap:anywhere}}</style></head><body><main>
<h1>{name}</h1><p class="sub">Minecraft {mc} · {label} {lv} · Version {v}</p>
<a class="b" href="{prism}">{open}</a><a class="b two" href="{file}" download>{save}</a>{addr}{news}
<section><h2>{how}</h2><ol><li>{s1}</li><li>{s2}</li><li>{s3}</li></ol></section>
<section><h2>Mods ({n})</h2><ul>{list}</ul></section></main></body></html>"#,
            lang = if en { "en" } else { "de" },
            name = esc(&r.name),
            mc = esc(&r.mc_version),
            lv = esc(&m.loader_version),
            v = m.version,
            prism = esc(&prism),
            open = t("In Prism Launcher öffnen", "Open in Prism Launcher"),
            save = t("Datei herunterladen (.mrpack)", "Download file (.mrpack)"),
            addr = addr.unwrap_or_default(),
            news = news.unwrap_or_default(),
            how = t("So geht’s", "How it works"),
            s1 = t("Installiere Prism Launcher oder die Modrinth App.", "Install Prism Launcher or the Modrinth App."),
            s2 = t("Prism: Tippe oben auf „In Prism Launcher öffnen“. Modrinth App: Lade die Datei herunter und öffne sie dort über „Aus Datei hinzufügen“.", "Prism: use the first button above. Modrinth App: download the file and add it there from a file."),
            s3 = t("Starte das Modpack. Der Server steht schon in der Liste unter „Mehrspieler“.", "Start the modpack. The server is already listed under Multiplayer."),
            n = m.mods.iter().filter(|x| x.included).count(),
        )
    }

    pub(crate) fn friends_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("friends.")?;
        let id = a.as_str().or(a["id"].as_str()).unwrap_or("").to_string();
        let meta = || {
            self.servers
                .pack_meta(&id)
                .filter(|m| m.version > 0)
                .ok_or_else(|| bad("Erstelle zuerst das Modpack."))
        };
        let build = || {
            let _one = lock(&self.mods_lock);
            self.pack_build(&id)
        };
        let r = self.servers.record(&id).and_then(|_| match what {
            "get" => Ok(()),
            "build" => build().map(drop),
            "share" => {
                let mut m = meta()?;
                m.shared = a["on"] == true;
                self.servers.pack_save(&id, &m)
            }
            // Der alte Link gilt danach nicht mehr.
            "newLink" => {
                let mut m = meta()?;
                m.token = random_hex(16);
                self.servers.pack_save(&id, &m)
            }
            "choose" => {
                let mut m = meta()?;
                let f = a["file"].as_str().unwrap_or("");
                if !m.mods.iter().any(|x| x.file == f) {
                    return Err(bad("Diese Mod gibt es nicht."));
                }
                m.choice.insert(f.into(), a["include"] == true);
                self.servers.pack_save(&id, &m)?;
                build().map(drop)
            }
            "export" => {
                let m = meta()?;
                let to = Path::new(a["dest"].as_str().unwrap_or(""));
                if !to.is_absolute() || to.extension().is_none_or(|e| e != "mrpack") {
                    return Err(bad("Wähle einen Speicherort mit der Endung .mrpack."));
                }
                fs::copy(self.servers.pack_dir(&id).join(&m.file), to).map(drop).map_err(internal)
            }
            _ => Err(err(ErrorCode::UnknownCommand, format!("Unbekannter Befehl: {c}"))),
        });
        Some(r.and_then(|()| self.pack_view(&id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;

    fn jar(p: &Path, file: &str, text: &str) -> String {
        let mut z = zip::ZipWriter::new(fs::File::create(p).unwrap());
        z.start_file(file, SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
        z.finish().unwrap();
        hex::encode(Sha1::digest(fs::read(p).unwrap()))
    }

    #[test]
    fn builds_shares_and_renews_the_pack() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let jars = tempfile::tempdir().unwrap();
        let at = |n: &str| jars.path().join(n);
        let sodium = jar(&at("sodium.jar"), "fabric.mod.json", r#"{"environment":"client"}"#);
        let lithium = jar(&at("lithium.jar"), "fabric.mod.json", r#"{"environment":"*"}"#);
        jar(&at("eigen.jar"), "fabric.mod.json", r#"{"id":"eigen","environment":"*"}"#);
        jar(&at("nurserver.jar"), "fabric.mod.json", r#"{"environment":"server"}"#);
        jar(
            &at("neu.jar"),
            "META-INF/neoforge.mods.toml",
            "displayTest = \"IGNORE_SERVER_VERSION\"\n",
        );
        assert!(server_only(&at("nurserver.jar")) && server_only(&at("neu.jar")) && !server_only(&at("eigen.jar")));

        let known = json!({
            &sodium: { "project_id": "S", "version_number": "0.6", "files": [{ "hashes": { "sha1": sodium }, "url": "https://cdn.modrinth.com/data/S/sodium.jar" }] },
            &lithium: { "project_id": "L", "version_number": "0.14", "files": [{ "hashes": { "sha1": lithium }, "url": "https://cdn.modrinth.com/data/L/lithium.jar" }] },
        });
        let mut http = MockHttp::default();
        http.texts
            .insert("POST https://api.modrinth.com/v2/version_files".into(), known.to_string());
        for ids in [["S", "L"], ["L", "S"]] {
            let url = format!("https://api.modrinth.com/v2/projects?ids={}", enc(&json!(ids).to_string()));
            let p = json!([{ "id": "S", "title": "Sodium", "client_side": "required", "server_side": "unsupported" }, { "id": "L", "slug": "ledger", "title": "Ledger", "client_side": "optional", "server_side": "required" }]);
            http.texts.insert(url, p.to_string());
        }
        let a = crate::tests::app_with(d.path(), &rt, http);
        let rec = json!({ "id": "f1", "name": "Mods <3", "loader": "fabric", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "build": "0.16.9", "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let mods = a.servers.server_dir("f1").join("mods");
        fs::create_dir_all(&mods).unwrap();
        for n in ["sodium.jar", "lithium.jar", "eigen.jar", "nurserver.jar"] {
            fs::copy(at(n), mods.join(n)).unwrap();
        }
        assert!(a.handle("friends.share", json!({ "id": "f1", "on": true })).is_err(), "erst bauen");
        let v = a.handle("friends.build", json!("f1")).unwrap();
        let inc = |v: &Value| -> Vec<String> {
            v["pack"]["mods"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["included"] == true)
                .map(|m| m["title"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(inc(&v), ["eigen", "Sodium"]);
        assert!(v["pack"]["token"].is_null() && v["links"] == json!([]));

        let m = a.servers.pack_meta("f1").unwrap();
        let file = a.servers.pack_dir("f1").join(&m.file);
        let idx: Value = serde_json::from_str(&zipped(&file, "modrinth.index.json").unwrap()).unwrap();
        assert_eq!(idx["dependencies"], json!({ "minecraft": "1.21.4", "fabric-loader": "0.16.9" }));
        assert_eq!(
            (idx["files"].as_array().unwrap().len(), idx["files"][0]["path"].as_str()),
            (1, Some("mods/sodium.jar"))
        );
        assert_eq!(idx["files"][0]["hashes"]["sha512"].as_str().unwrap().len(), 128);
        assert!(zip::ZipArchive::new(fs::File::open(&file).unwrap())
            .unwrap()
            .by_name("overrides/mods/eigen.jar")
            .is_ok());

        // Der Link gilt nur, solange er freigegeben ist.
        assert!(a.pack_serve(&m.token, false).is_none());
        a.handle("friends.share", json!({ "id": "f1", "on": true })).unwrap();
        let Some(Pack::Page(html)) = a.pack_serve(&m.token, false) else {
            panic!()
        };
        assert!(
            html.contains("<h1>Mods &lt;3</h1>") && html.contains("prismlauncher://import?url=") && !html.contains("Modpack aktualisiert")
        );
        assert!(matches!(a.pack_serve(&m.token, true), Some(Pack::File { .. })));

        // Nichts geändert: keine neue Version. Mod weg: neue Version mit Hinweis.
        a.pack_tick();
        assert_eq!(a.servers.pack_meta("f1").unwrap().version, 1);
        fs::remove_file(mods.join("eigen.jar")).unwrap();
        a.pack_tick();
        let m2 = a.servers.pack_meta("f1").unwrap();
        assert_eq!(
            (m2.version, m2.changes[0].removed.clone(), m2.token == m.token),
            (2, vec!["eigen".to_string()], true)
        );
        assert!(!file.exists(), "alte Fassung ist weg");
        let Some(Pack::Page(html)) = a.pack_serve(&m.token, false) else {
            panic!()
        };
        assert!(html.contains("Modpack aktualisiert") && html.contains("Version 2"));
        // Eine reine Server-Mod ändert für Freunde nichts.
        fs::remove_file(mods.join("nurserver.jar")).unwrap();
        a.pack_tick();
        assert_eq!(a.servers.pack_meta("f1").unwrap().version, 2);

        let v = a
            .handle("friends.choose", json!({ "id": "f1", "file": "lithium.jar", "include": true }))
            .unwrap();
        assert_eq!(inc(&v), ["Ledger", "Sodium"]);
        a.handle("friends.newLink", json!("f1")).unwrap();
        assert!(a.pack_serve(&m.token, false).is_none());
        let to = d.path().join("x.mrpack");
        a.handle("friends.export", json!({ "id": "f1", "dest": to })).unwrap();
        assert!(to.is_file());
    }

    #[test]
    fn links_work_over_http_and_nothing_else_does() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = crate::tests::app_with(d.path(), &rt, MockHttp::default());
        let rec = json!({ "id": "f1", "name": "F", "loader": "fabric", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let token = "ab".repeat(16);
        fs::create_dir_all(a.servers.pack_dir("f1")).unwrap();
        fs::write(a.servers.pack_dir("f1").join("f-1.mrpack"), "PK").unwrap();
        let m = Meta {
            token: token.clone(),
            version: 1,
            shared: true,
            file: "f-1.mrpack".into(),
            ..Meta::default()
        };
        a.servers.pack_save("f1", &m).unwrap();
        a.share.start(rt.handle(), 0, a.remote.side.clone()).unwrap();
        let base = format!("http://127.0.0.1:{}", a.share.port().unwrap());
        let get = |p: &str| crate::http::Http::bytes(&crate::http::UreqHttp, "GET", &format!("{base}{p}"), &[], None).unwrap();
        assert_eq!(get(&format!("/pack/{token}")).0, 200);
        assert_eq!(get(&format!("/pack/{token}/egal.mrpack")), (200, b"PK".to_vec()));
        for p in [
            "/",
            "/pack",
            "/pack/x",
            "/api/v1/info",
            &format!("/pack/{}", "cd".repeat(16)),
            &format!("/pack/{token}/../../x"),
        ] {
            assert_eq!(get(p).0, 404, "{p}");
        }
        a.share.stop();
    }

    #[test]
    fn server_list_is_valid_nbt() {
        let b = servers_dat("Ü", "a.de:1");
        assert_eq!(&b[..4], [10, 0, 0, 9]);
        assert!(b.windows(6).any(|w| w == b"a.de:1") && b.ends_with(&[0, 0]));
    }
}
