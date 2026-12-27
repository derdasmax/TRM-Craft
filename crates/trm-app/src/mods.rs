//! Mods und Plugins: suchen, installieren (mit Abhängigkeiten), ein- und ausschalten, aktualisieren. Verzeichnis in `.trm/mods.json`.

use crate::files::write_atomic;
use crate::http::{file_hash, Algo, Http};
use crate::install::fetch_file;
use crate::modsources::{self as src, Download, Query};
use crate::servers::{bad, err, internal};
use crate::{paths, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use trm_core::records::ServerRecord;
use trm_loaders::info;
use trm_remote::protocol::{ApiError, ErrorCode};

const DISABLED: &str = ".disabled";
const MAX_FILE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Meta {
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha1: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    version: u32,
    files: BTreeMap<String, Meta>,
}

#[derive(Default, Serialize)]
struct Report {
    installed: Vec<Value>,
    warnings: Vec<String>,
}

/// Wofür eine JAR gebaut ist, erkannt an ihren Beschreibungsdateien. Leer = nicht erkennbar.
pub fn jar_kinds(path: &Path) -> Result<Vec<&'static str>, String> {
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    let z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|_| "Keine gültige JAR-Datei.")?;
    let table = [
        ("fabric.mod.json", "fabric"),
        ("quilt.mod.json", "quilt"),
        ("META-INF/neoforge.mods.toml", "neoforge"),
        ("META-INF/mods.toml", "forge"),
        ("mcmod.info", "forge"),
        ("paper-plugin.yml", "paper"),
        ("plugin.yml", "bukkit"),
        ("velocity-plugin.json", "velocity"),
        ("bungee.yml", "bungeecord"),
    ];
    let mut v: Vec<&str> = table.iter().filter(|t| z.index_for_name(t.0).is_some()).map(|t| t.1).collect();
    v.dedup();
    Ok(v)
}

pub fn compatible(loader: &str, kinds: &[&str]) -> bool {
    let ok: &[&str] = match loader {
        "fabric" => &["fabric"],
        "quilt" => &["quilt", "fabric"],
        "forge" => &["forge"],
        "neoforge" => &["neoforge", "forge"],
        "paper" | "purpur" | "folia" => &["paper", "bukkit"],
        "spigot" => &["bukkit"],
        "velocity" => &["velocity"],
        "waterfall" | "bungeecord" => &["bungeecord"],
        _ => &[],
    };
    // Nicht erkennbar: Es wird nur gewarnt, nicht abgelehnt.
    kinds.is_empty() || kinds.iter().any(|k| ok.contains(k))
}

/// Der Erweiterungs-Ordner eines Servers samt Verzeichnis.
struct Folder {
    dir: PathBuf,
    idx_file: PathBuf,
    idx: Index,
    rec: ServerRecord,
}

impl Folder {
    fn save(&mut self) -> Result<(), String> {
        self.idx.version = 1;
        if let Some(d) = self.idx_file.parent() {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let t = serde_json::to_vec_pretty(&self.idx).map_err(|e| e.to_string())?;
        write_atomic(&self.idx_file, &t).map_err(|e| e.to_string())
    }

    fn off(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}{DISABLED}"))
    }

    /// Ort auf der Festplatte und ob die Datei eingeschaltet ist.
    fn find(&self, file: &str) -> Result<(String, PathBuf, bool), String> {
        let name = paths::file_name(file, &[".jar"])?;
        // Von Hand abgelegte Dateien können Zeichen enthalten, die beim Installieren ersetzt würden.
        let name = if paths::relative(file).is_ok_and(|f| !f.contains('/')) {
            file.to_string()
        } else {
            name
        };
        let on = self.dir.join(&name);
        if on.is_file() {
            return Ok((name, on, true));
        }
        let off = self.off(&name);
        if off.is_file() {
            return Ok((name, off, false));
        }
        Err("Datei nicht gefunden.".into())
    }

    fn has(&self, source: &str, project: &str) -> bool {
        self.idx
            .files
            .values()
            .any(|m| m.source == source && m.project_id.as_deref() == Some(project))
    }

    fn list(&self) -> Result<Vec<Value>, String> {
        let mut v = Vec::new();
        for e in fs::read_dir(&self.dir).map_err(|e| e.to_string())?.flatten() {
            let Ok(n) = e.file_name().into_string() else { continue };
            let (base, enabled) = n.strip_suffix(DISABLED).map_or((n.as_str(), true), |b| (b, false));
            let Some(size) = e.metadata().ok().filter(|m| m.is_file() && base.ends_with(".jar")).map(|m| m.len()) else {
                continue;
            };
            let m = self.idx.files.get(base).cloned().unwrap_or_else(|| Meta {
                source: "manual".into(),
                ..Meta::default()
            });
            let sort = m.title.clone().unwrap_or_else(|| base.into()).to_lowercase();
            v.push((sort, json!({ "file": base, "enabled": enabled, "size": size, "source": m.source, "projectId": m.project_id, "title": m.title, "iconUrl": m.icon_url, "version": m.version })));
        }
        v.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(v.into_iter().map(|x| strip_null(x.1)).collect())
    }
}

/// Fehlende Angaben weglassen statt `null` zu schicken (so kennt es die Oberfläche).
pub(crate) fn strip_null(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, x| !x.is_null());
    }
    v
}

struct Installer<'a> {
    http: &'a dyn Http,
    key: Option<String>,
    f: &'a mut Folder,
    out: Report,
    seen: HashSet<String>,
}

impl Installer<'_> {
    fn add(&mut self, source: &str, project: &str, dep: bool) -> Result<(), String> {
        if !self.seen.insert(project.to_string()) || self.f.has(source, project) {
            return Ok(());
        }
        let (loader, mc) = (self.f.rec.loader.clone(), self.f.rec.mc_version.clone());
        let key = self.key.clone().unwrap_or_default();
        let found = match source {
            "modrinth" => src::modrinth_version(self.http, project, src::modrinth_loaders(&loader), Some(&mc))?,
            "curseforge" => src::curse_file(self.http, &key, project, &mc, &loader)?,
            _ => {
                let platform = src::hangar_platform(&loader).ok_or("Hangar unterstützt diesen Server-Typ nicht.")?;
                let (_, slug) = project.split_once('/').ok_or("Ungültige Hangar-Projekt-ID.")?;
                src::hangar_file(self.http, slug, platform, &mc)?
            }
        };
        let Some(d) = found else {
            if dep {
                self.out
                    .warnings
                    .push(format!("Eine benötigte Abhängigkeit ({project}) ist nicht für {mc} verfügbar."));
                return Ok(());
            }
            return Err(format!("Keine Version für {loader} {mc} gefunden."));
        };
        if d.url.is_empty() {
            return Err("Der Autor erlaubt keinen Download außerhalb von CurseForge. Lade die Datei dort manuell herunter und ziehe sie ins Fenster.".into());
        }
        self.dependencies(source, &d)?;
        let name = paths::file_name(&d.name, &[".jar"])?;
        download(self.http, &d, &self.f.dir.join(&name))?;
        // Eine ausgeschaltete ältere Fassung mit gleichem Namen wäre sonst doppelt vorhanden.
        let _ = fs::remove_file(self.f.off(&name));
        let info = match source {
            "modrinth" => src::modrinth_info(self.http, project).ok(),
            "curseforge" => src::curse_info(self.http, &key, project).ok(),
            _ => project.split_once('/').map(|p| (p.1.to_string(), None)),
        };
        let (title, icon_url) = info.unwrap_or_else(|| (d.version.clone(), None));
        self.out.installed.push(json!({ "title": title, "file": name }));
        self.f.idx.files.insert(
            name,
            Meta {
                source: source.into(),
                project_id: Some(project.into()),
                version_id: Some(d.version_id),
                title: Some(title),
                icon_url,
                version: Some(d.version),
                sha1: d.sha1,
            },
        );
        Ok(())
    }

    fn dependencies(&mut self, source: &str, d: &Download) -> Result<(), String> {
        let project = |id: &str| match id.strip_prefix("version:") {
            Some(v) => src::modrinth_project_of(self.http, v),
            None => Ok(id.to_string()),
        };
        let (inc, opt, req): (Vec<_>, Vec<_>, Vec<_>) = (
            d.incompatible.iter().map(|x| project(x)).collect::<Result<_, _>>()?,
            d.optional.iter().map(|x| project(x)).collect::<Result<_, _>>()?,
            d.required.iter().map(|x| project(x)).collect::<Result<_, _>>()?,
        );
        for p in inc.iter().filter(|p| self.f.has(source, p)) {
            self.out
                .warnings
                .push(format!("{} ist nicht mit einem installierten Mod kompatibel ({p}).", d.name));
        }
        for p in opt {
            self.out.warnings.push(format!("Optionale Ergänzung verfügbar: {p}"));
        }
        for p in req {
            if source == "hangar" {
                self.out
                    .warnings
                    .push(format!("Benötigt zusätzlich das Plugin „{p}“. Installiere es separat."));
            } else {
                self.add(source, &p, true)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn download(http: &dyn Http, d: &Download, dest: &Path) -> Result<(), String> {
    let sum = d.sum.as_ref().map(|(a, h)| (*a, h.as_str()));
    fetch_file(http, &d.url, dest, sum, "", &|_, _| {}).map_err(|e| e.error)
}

fn text<'a>(a: &'a Value, k: &str) -> Result<&'a str, ApiError> {
    a[k].as_str().ok_or_else(|| bad(format!("Es fehlt die Angabe „{k}“.")))
}

impl App {
    fn folder(&self, id: &str) -> Result<Folder, ApiError> {
        let rec = self.servers.record(id)?;
        let i = info::get(&rec.loader).ok_or_else(|| bad("Unbekannte Server-Software."))?;
        let ext = i
            .ext_folder
            .ok_or_else(|| bad(format!("{} unterstützt keine Mods oder Plugins.", i.label)))?;
        let root = self.servers.server_dir(id);
        let dir = root.join(ext);
        fs::create_dir_all(&dir).map_err(internal)?;
        let idx_file = root.join(".trm/mods.json");
        let idx = fs::read_to_string(&idx_file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Ok(Folder { dir, idx_file, idx, rec })
    }

    pub(crate) fn mods_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("mods.")?;
        // Zwei gleichzeitige Änderungen würden sich gegenseitig das Verzeichnis überschreiben.
        let _one = matches!(what, "install" | "addFiles" | "toggle" | "remove" | "update").then(|| crate::servers::lock(&self.mods_lock));
        Some(match what {
            "search" => self.mods_search(a),
            "installed" => a
                .as_str()
                .ok_or_else(|| bad("Erwartet eine Server-ID."))
                .and_then(|i| self.mods_installed(i)),
            "install" => (|| self.mods_install(text(a, "id")?, text(a, "source")?, text(a, "projectId")?))(),
            "addFiles" => self.mods_add(a),
            "toggle" => (|| self.mods_toggle(text(a, "id")?, text(a, "file")?, a["enabled"] == true))(),
            "remove" => (|| {
                let mut f = self.folder(text(a, "id")?)?;
                let (name, path, _) = f.find(text(a, "file")?).map_err(|e| err(ErrorCode::NotFound, e))?;
                fs::remove_file(path).map_err(in_use)?;
                f.idx.files.remove(&name);
                f.save().map_err(internal)?;
                Ok(Value::Null)
            })(),
            "checkUpdates" => a
                .as_str()
                .ok_or_else(|| bad("Erwartet eine Server-ID."))
                .and_then(|i| self.mods_updates(i)),
            "update" => (|| self.mods_update(text(a, "id")?, text(a, "file")?))(),
            _ => return None,
        })
    }

    fn mods_search(&self, a: &Value) -> Result<Value, ApiError> {
        let rec = a["serverId"].as_str().map(|i| self.servers.record(i)).transpose()?;
        let kind = a["kind"]
            .as_str()
            .filter(|k| ["mod", "plugin", "modpack"].contains(k))
            .ok_or_else(|| bad("Unbekannte Art der Suche."))?;
        let q = Query {
            text: a["query"].as_str().unwrap_or(""),
            kind,
            loader: rec.as_ref().map(|r| r.loader.as_str()),
            mc: rec.as_ref().map(|r| r.mc_version.as_str()).filter(|v| *v != "latest"),
            category: a["category"].as_str().filter(|c| !c.is_empty()),
            offset: a["offset"].as_u64().unwrap_or(0),
        };
        let http = self.servers.o.http.as_ref();
        match a["source"].as_str() {
            Some("modrinth") => src::search_modrinth(http, &q),
            Some("hangar") => match q.loader.map_or(Some("PAPER"), src::hangar_platform) {
                Some(p) => src::search_hangar(http, &q, p),
                None => return Err(bad("Hangar bietet nur Plugins für Paper, Velocity und Waterfall.")),
            },
            Some("curseforge") => match self.vault.get("curseforge") {
                Some(k) => src::search_curse(http, &k, &q),
                None => return Err(bad("Für CurseForge ist ein API-Key nötig. Trage ihn in den Einstellungen ein.")),
            },
            _ => return Err(bad("Unbekannte Quelle.")),
        }
        .map(|mut v| {
            if let Some(h) = v["hits"].as_array_mut() {
                h.iter_mut().for_each(|x| *x = strip_null(x.take()));
            }
            v
        })
        .map_err(|e| err(ErrorCode::Network, e))
    }

    pub(crate) fn mods_installed(&self, id: &str) -> Result<Value, ApiError> {
        self.folder(id)?.list().map(Value::Array).map_err(internal)
    }

    pub(crate) fn mods_install(&self, id: &str, source: &str, project: &str) -> Result<Value, ApiError> {
        if !["modrinth", "curseforge", "hangar"].contains(&source) {
            return Err(bad("Unbekannte Quelle."));
        }
        let key = self.vault.get("curseforge");
        if source == "curseforge" && key.is_none() {
            return Err(bad("Für CurseForge ist ein API-Key nötig."));
        }
        let mut f = self.folder(id)?;
        let mut i = Installer {
            http: self.servers.o.http.as_ref(),
            key,
            f: &mut f,
            out: Report::default(),
            seen: HashSet::new(),
        };
        let done = i.add(source, project, false);
        let out = i.out;
        // Auch nach einem Fehler merken, welche Abhängigkeiten schon installiert sind.
        f.save().map_err(internal)?;
        done.map_err(|e| err(ErrorCode::Network, e))?;
        self.scan_later(id);
        Ok(json!(out))
    }

    fn mods_add(&self, a: &Value) -> Result<Value, ApiError> {
        let mut f = self.folder(text(a, "id")?)?;
        let list: Vec<PathBuf> = serde_json::from_value(a["paths"].clone()).map_err(|_| bad("Erwartet eine Liste von Dateien."))?;
        let mut out = Report::default();
        let label = info::get(&f.rec.loader).map_or("", |i| i.label);
        for p in &list {
            let shown = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let one = (|| -> Result<Option<String>, String> {
                let name = paths::file_name(&shown, &[".jar"])?;
                let m = fs::metadata(p).map_err(|_| "Die Datei wurde nicht gefunden.")?;
                if !m.is_file() || m.len() > MAX_FILE {
                    return Err("Datei ist zu groß oder keine Datei.".into());
                }
                let kinds = jar_kinds(p)?;
                if !compatible(&f.rec.loader, &kinds) && a["force"] != true {
                    return Err(format!(
                        "Die Datei ist für {} gebaut, dein Server nutzt {label}. Nicht installiert.",
                        kinds.join("/")
                    ));
                }
                let dest = f.dir.join(&name);
                if dest.exists() || f.off(&name).exists() {
                    return Err("Die Datei existiert bereits.".into());
                }
                fs::copy(p, &dest).map_err(|e| e.to_string())?;
                let meta = Meta {
                    source: "manual".into(),
                    title: Some(name[..name.len() - 4].to_string()),
                    sha1: Some(file_hash(&dest, Algo::Sha1)?),
                    ..Meta::default()
                };
                f.idx.files.insert(name.clone(), meta);
                out.installed.push(json!({ "title": name, "file": name }));
                Ok(kinds
                    .is_empty()
                    .then(|| "Der Typ konnte nicht erkannt werden. Prüfe, ob die Datei zu deinem Server passt.".into()))
            })();
            if let Some(w) = one.unwrap_or_else(Some) {
                out.warnings.push(format!("{shown}: {w}"));
            }
        }
        f.save().map_err(internal)?;
        if !out.installed.is_empty() {
            self.scan_later(text(a, "id")?);
        }
        Ok(json!(out))
    }

    pub(crate) fn mods_toggle(&self, id: &str, file: &str, on: bool) -> Result<Value, ApiError> {
        let f = self.folder(id)?;
        let (name, path, enabled) = f.find(file).map_err(|e| err(ErrorCode::NotFound, e))?;
        if enabled != on {
            let to = if on { f.dir.join(&name) } else { f.off(&name) };
            fs::rename(path, to).map_err(in_use)?;
        }
        Ok(Value::Null)
    }

    pub(crate) fn mods_updates(&self, id: &str) -> Result<Value, ApiError> {
        let f = self.folder(id)?;
        let tracked: Vec<(&String, &Meta, &String)> = f
            .idx
            .files
            .iter()
            .filter(|(n, m)| m.source == "modrinth" && f.find(n).is_ok())
            .filter_map(|(n, m)| Some((n, m, m.sha1.as_ref()?)))
            .collect();
        let sums: Vec<String> = tracked.iter().map(|t| t.2.clone()).collect();
        let latest = src::modrinth_latest(
            self.servers.o.http.as_ref(),
            &sums,
            src::modrinth_loaders(&f.rec.loader),
            &f.rec.mc_version,
        )
        .map_err(|e| err(ErrorCode::Network, e))?;
        Ok(tracked
            .iter()
            .filter_map(|(file, m, sum)| {
                let v = &latest[sum.as_str()];
                let newer = v["id"].is_string() && v["id"].as_str() != m.version_id.as_deref();
                newer.then(|| {
                    json!({ "file": file, "title": m.title.as_ref().unwrap_or(file), "from": m.version.as_deref().unwrap_or("?"), "to": v["version_number"] })
                })
            })
            .collect())
    }

    fn mods_update(&self, id: &str, file: &str) -> Result<Value, ApiError> {
        let mut f = self.folder(id)?;
        let (name, old, enabled) = f.find(file).map_err(|e| err(ErrorCode::NotFound, e))?;
        let m = f.idx.files.get(&name).cloned().unwrap_or_default();
        let project = m
            .project_id
            .clone()
            .filter(|_| m.source == "modrinth")
            .ok_or_else(|| bad("Für diese Datei sind keine automatischen Updates möglich."))?;
        let http = self.servers.o.http.as_ref();
        let net = |e: String| err(ErrorCode::Network, e);
        let d = src::modrinth_version(http, &project, src::modrinth_loaders(&f.rec.loader), Some(&f.rec.mc_version))
            .map_err(net)?
            .ok_or_else(|| net("Keine neuere Version gefunden.".into()))?;
        // Vor jedem Mod-Update ein Backup, damit sich der Stand wiederherstellen lässt.
        self.servers.backup(id, Some("vor-mod-update"))?;
        let new = paths::file_name(&d.name, &[".jar"]).map_err(bad)?;
        // Erst vollständig laden und prüfen, dann austauschen.
        let tmp = f.dir.join(format!(".{new}.neu"));
        download(http, &d, &tmp).map_err(net)?;
        let dest = if enabled { f.dir.join(&new) } else { f.off(&new) };
        if old != dest {
            fs::remove_file(&old).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                in_use(e)
            })?;
        }
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            in_use(e)
        })?;
        f.idx.files.remove(&name);
        let meta = Meta {
            version_id: Some(d.version_id),
            version: Some(d.version),
            sha1: d.sha1,
            ..m
        };
        f.idx.files.insert(new, meta);
        f.save().map_err(internal)?;
        self.scan_later(id);
        Ok(Value::Null)
    }
}

/// Unter Windows sperrt ein laufender Server seine Mods.
fn in_use(e: std::io::Error) -> ApiError {
    err(
        ErrorCode::Conflict,
        format!("Die Datei lässt sich gerade nicht ändern. Stoppe den Server und versuche es erneut. ({e})"),
    )
}
