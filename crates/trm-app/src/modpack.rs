//! Modpacks: Modrinth (`.mrpack`) und CurseForge (`manifest.json`) als neuer Server.

use crate::http::Algo;
use crate::mods::download;
use crate::modsources::{self as src, Download};
use crate::servers::{bad, err, internal};
use crate::{install, paths, App};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use trm_remote::protocol::{ApiError, ErrorCode};

const MAX_TOTAL: u64 = 8 * 1024 * 1024 * 1024;
const MAX_MANIFEST: u64 = 8 * 1024 * 1024;
/// Die einzigen Quellen, die das Modrinth-Format erlaubt.
const HOSTS: [&str; 4] = [
    "https://cdn.modrinth.com/",
    "https://github.com/",
    "https://raw.githubusercontent.com/",
    "https://gitlab.com/",
];

type Zip = zip::ZipArchive<BufReader<fs::File>>;

fn open(p: &Path) -> Result<Zip, String> {
    let f = fs::File::open(p).map_err(|_| "Die Modpack-Datei wurde nicht gefunden.")?;
    zip::ZipArchive::new(BufReader::new(f)).map_err(|_| "Keine gültige ZIP-Datei.".into())
}

fn entry(z: &mut Zip, name: &str) -> Result<Option<Value>, String> {
    let Ok(f) = z.by_name(name) else { return Ok(None) };
    let mut b = Vec::new();
    f.take(MAX_MANIFEST + 1).read_to_end(&mut b).map_err(|e| e.to_string())?;
    if b.len() as u64 > MAX_MANIFEST {
        return Err("Die Beschreibung des Modpacks ist zu groß.".into());
    }
    serde_json::from_slice(&b).map(Some).map_err(|_| format!("{name} ist beschädigt."))
}

/// Entpackt alles unter `prefix/` in den Server-Ordner.
fn extract(z: &mut Zip, prefix: &str, dest: &Path) -> Result<(), String> {
    let pre = format!("{}/", prefix.trim_matches('/'));
    let mut left = MAX_TOTAL;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.replace('\\', "/");
        let Some(rel) = name.strip_prefix(&pre).filter(|r| !r.is_empty() && !r.ends_with('/')) else {
            continue;
        };
        let to = paths::join(dest, rel)?;
        if let Some(p) = to.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(to).map_err(|e| e.to_string())?;
        // Gezählt wird, was wirklich herauskommt: Die Größenangabe im Archiv kann gelogen sein.
        let n = std::io::copy(&mut f.take(left + 1), &mut out).map_err(|e| e.to_string())?;
        left = left.checked_sub(n).ok_or("Das Modpack ist zu groß.")?;
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
struct Target {
    name: String,
    mc: String,
    loader: String,
    loader_version: String,
}

pub(crate) enum Pack {
    Modrinth(Value),
    Curse(Value),
}

impl Pack {
    fn read(z: &mut Zip) -> Result<Pack, String> {
        if let Some(v) = entry(z, "modrinth.index.json")? {
            return Ok(Pack::Modrinth(v));
        }
        entry(z, "manifest.json")?
            .map(Pack::Curse)
            .ok_or_else(|| "Das ist kein Modpack (modrinth.index.json oder manifest.json fehlt).".into())
    }

    fn target(&self) -> Result<Target, String> {
        const NONE: &str = "Das Modpack nutzt keinen unterstützten Loader (Fabric, Quilt, Forge, NeoForge).";
        let (v, mc, loader) = match self {
            Pack::Modrinth(v) => {
                let d = &v["dependencies"];
                let l = [
                    ("fabric-loader", "fabric"),
                    ("quilt-loader", "quilt"),
                    ("forge", "forge"),
                    ("neoforge", "neoforge"),
                ]
                .into_iter()
                .find_map(|(k, n)| Some((n.to_string(), d[k].as_str()?.to_string())));
                (v, &d["minecraft"], l)
            }
            Pack::Curse(v) => {
                let list = v["minecraft"]["modLoaders"].as_array().map_or(&[][..], Vec::as_slice);
                let l = list
                    .iter()
                    .find(|x| x["primary"] == true)
                    .or(list.first())
                    .and_then(|x| x["id"].as_str()?.split_once('-'))
                    .filter(|x| ["forge", "fabric", "neoforge", "quilt"].contains(&x.0))
                    .map(|x| (x.0.to_string(), x.1.to_string()));
                (v, &v["minecraft"]["version"], l)
            }
        };
        let mc = mc.as_str().ok_or("Das Modpack nennt keine Minecraft-Version.")?;
        let (loader, loader_version) = loader.ok_or(NONE)?;
        // NeoForge für 1.20.1 nennt sich in CurseForge-Packs „1.20.1-47.1.x“; Forge erwartet nur den hinteren Teil.
        let loader_version = loader_version
            .strip_prefix(&format!("{mc}-"))
            .unwrap_or(&loader_version)
            .to_string();
        Ok(Target {
            name: v["name"].as_str().unwrap_or("Modpack").to_string(),
            mc: mc.into(),
            loader,
            loader_version,
        })
    }
}

/// Liest, für welche Software und Minecraft-Version ein Modpack gebaut ist.
pub(crate) fn peek(file: &Path) -> Result<(Pack, String, String), String> {
    let pack = Pack::read(&mut open(file)?)?;
    let t = pack.target()?;
    Ok((pack, t.loader, t.mc))
}

impl App {
    /// Spielt ein Modpack in einen vorhandenen Server ein.
    pub(crate) fn modpack_apply(&self, file: &Path, pack: &Pack, id: &str) -> Result<Vec<String>, String> {
        let key = self.vault.get("curseforge").unwrap_or_default();
        self.apply(&mut open(file)?, pack, &self.servers.server_dir(id), "", &key)
    }

    pub(crate) fn modpack_install(&self, a: &Value) -> Result<Value, ApiError> {
        crate::create::eula(a)?;
        let token = a["token"].as_str().unwrap_or("").to_string();
        let tmp = self.dirs.cache.join(format!("modpack-{}", crate::servers::random_hex(4)));
        fs::create_dir_all(&tmp).map_err(internal)?;
        let r = self.modpack_from(a, &token, &tmp);
        let _ = install::remove_tree(&tmp);
        r
    }

    fn modpack_from(&self, a: &Value, token: &str, tmp: &Path) -> Result<Value, ApiError> {
        let http = self.servers.o.http.as_ref();
        let net = |e: String| err(ErrorCode::Network, e);
        let s = &a["source"];
        let file = match s["type"].as_str() {
            Some("file") => PathBuf::from(s["path"].as_str().ok_or_else(|| bad("Es fehlt die Modpack-Datei."))?),
            Some("modrinth") => {
                self.servers.progress(token, "Modpack wird gesucht …", None);
                let id = s["projectId"].as_str().ok_or_else(|| bad("Es fehlt das Modpack."))?;
                let d = src::modrinth_version(http, id, &[], None)
                    .map_err(net)?
                    .ok_or_else(|| net("Keine Modpack-Version gefunden.".into()))?;
                let dest = tmp.join("pack.mrpack");
                let sum = d.sum.as_ref().map(|(x, h)| (*x, h.as_str()));
                install::fetch_file(http, &d.url, &dest, sum, "Modpack wird geladen …", &|l, p| {
                    self.servers.progress(token, l, p)
                })?;
                dest
            }
            _ => {
                return Err(bad(
                    "CurseForge-Modpacks bitte als ZIP-Datei von curseforge.com herunterladen und hier auswählen.",
                ))
            }
        };
        let mut z = open(&file).map_err(bad)?;
        let pack = Pack::read(&mut z).map_err(bad)?;
        let t = pack.target().map_err(bad)?;
        let key = self.vault.get("curseforge");
        if matches!(pack, Pack::Curse(_)) && key.is_none() {
            return Err(bad("Für CurseForge-Modpacks ist ein API-Key nötig."));
        }
        let given = a["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&t.name);
        let name: String = given.chars().take(40).collect();
        // Erst wenn alles da ist, darf er starten: Sonst entstünde eine Welt ohne die Mods.
        let (rec, held) = self.servers.create_held(&json!({ "token": token, "input": {
            "name": name, "loader": t.loader, "mcVersion": t.mc, "loaderVersion": t.loader_version, "ramMb": a["ramMb"], "acceptEula": true } }))?;
        let id = rec["id"].as_str().unwrap_or("").to_string();
        let dir = self.servers.server_dir(&id);
        match self.apply(&mut z, &pack, &dir, token, key.as_deref().unwrap_or("")) {
            Ok(warnings) => {
                // Overrides bringen oft eine eigene server.properties mit fremdem Port mit.
                let port = rec["port"].as_u64().unwrap_or(25565).to_string();
                crate::servers::Servers::set_props_at(&dir, &[("server-port", port)])?;
                self.scan_later(&id);
                Ok(json!({ "record": rec, "warnings": warnings }))
            }
            Err(e) => {
                drop(held);
                let _ = self.servers.delete(&id);
                Err(net(e))
            }
        }
    }

    fn apply(&self, z: &mut Zip, pack: &Pack, dir: &Path, token: &str, key: &str) -> Result<Vec<String>, String> {
        let http = self.servers.o.http.as_ref();
        let mut warnings = Vec::new();
        let step = |i: usize, n: usize| {
            let pc = (i * 100 / n.max(1)) as f64;
            self.servers
                .progress(token, &format!("Modpack-Dateien werden geladen ({i}/{n}) …"), Some(pc));
        };
        match pack {
            Pack::Modrinth(v) => {
                let files: Vec<&Value> = v["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|f| f["env"]["server"] != "unsupported")
                    .collect();
                for (i, f) in files.iter().enumerate() {
                    step(i + 1, files.len());
                    let rel = f["path"].as_str().unwrap_or("");
                    let dest = paths::join(dir, rel)?;
                    let sum = |k: &str| f["hashes"][k].as_str().map(str::to_string);
                    let sum = sum("sha512")
                        .map(|h| (Algo::Sha512, h))
                        .or_else(|| sum("sha1").map(|h| (Algo::Sha1, h)));
                    let ok = sum.is_some()
                        && f["downloads"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .filter(|u| HOSTS.iter().any(|h| u.starts_with(h)))
                            .any(|url| {
                                let d = Download {
                                    url: url.into(),
                                    sum: sum.clone(),
                                    ..Download::default()
                                };
                                download(http, &d, &dest).is_ok()
                            });
                    if !ok {
                        warnings.push(format!("Konnte {rel} nicht laden."));
                    }
                }
            }
            Pack::Curse(v) => {
                let ids: Vec<u64> = v["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f["fileID"].as_u64())
                    .collect();
                let files = if ids.is_empty() {
                    vec![]
                } else {
                    src::curse_files(http, key, &ids)?
                };
                for (i, d) in files.iter().enumerate() {
                    step(i + 1, files.len());
                    if d.url.is_empty() {
                        warnings.push(format!(
                            "{}: Der Autor erlaubt keinen automatischen Download. Bitte manuell hinzufügen.",
                            d.version
                        ));
                        continue;
                    }
                    // Ressourcenpakete und Shader sind ZIP-Dateien und gehören nicht auf einen Server.
                    let Ok(name) = paths::file_name(&d.name, &[".jar"]) else { continue };
                    if download(http, d, &dir.join("mods").join(name)).is_err() {
                        warnings.push(format!("Konnte {} nicht laden.", d.version));
                    }
                }
            }
        }
        self.servers.progress(token, "Zusatzdateien werden entpackt …", None);
        match pack {
            Pack::Modrinth(_) => {
                extract(z, "overrides", dir)?;
                extract(z, "server-overrides", dir)?;
            }
            Pack::Curse(v) => extract(z, v["overrides"].as_str().unwrap_or("overrides"), dir)?,
        }
        Ok(warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = |v: Value| Pack::Modrinth(v).target();
        let r = t(json!({"name":"P","dependencies":{"minecraft":"1.20.1","fabric-loader":"0.15.11"}})).unwrap();
        assert_eq!((r.loader.as_str(), r.loader_version.as_str()), ("fabric", "0.15.11"));
        assert!(t(json!({"name":"P","dependencies":{"minecraft":"1.20.1"}}))
            .unwrap_err()
            .contains("Loader"));
        let c =
            |id: &str| Pack::Curse(json!({"name":"C","minecraft":{"version":"1.20.1","modLoaders":[{"id":id,"primary":true}]}})).target();
        assert_eq!(c("forge-47.2.0").unwrap().loader_version, "47.2.0");
        assert_eq!(c("neoforge-1.20.1-47.1.106").unwrap().loader_version, "47.1.106");
        assert!(c("rift-1").is_err());
    }
}
