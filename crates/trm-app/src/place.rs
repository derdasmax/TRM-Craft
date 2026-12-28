//! Legt hochgeladene Dateien an ihren Platz im Server-Ordner und macht das rückgängig.
//! Passt eine Datei nicht zum Server, gibt es einen Fehler statt einer stillen Installation.

use crate::install::remove_tree;
use crate::servers::Servers;
use crate::{modpack, mods, paths, worlds, App};
use serde_json::{json, Value};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use trm_core::process::Status;
use trm_core::records::ServerRecord;
use trm_java::archive::extract_zip_file;
use trm_loaders::info;
use trm_remote::uploads::{Placed, Undo};

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Ordner- oder Weltname aus einem Dateinamen.
fn stem(name: &str) -> Result<String, String> {
    let base = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
    let n = paths::file_name(&format!("{base}.x"), &[".x"])?;
    Ok(n[..n.len() - 2].to_string())
}

/// Ordner mit `manifest.json` und ob es ein Ressourcen-Paket ist.
fn bedrock_packs(d: &Path, depth: u8, out: &mut Vec<(PathBuf, bool)>) {
    if let Some(v) = fs::read(d.join("manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok())
    {
        let res = v["modules"].as_array().into_iter().flatten().any(|m| m["type"] == "resources");
        out.push((d.to_path_buf(), res));
        return;
    }
    let Some(depth) = depth.checked_sub(1) else { return };
    let mut subs: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
    subs.sort();
    for p in subs.iter().filter(|p| p.is_dir()) {
        bedrock_packs(p, depth, out);
    }
}

impl App {
    fn live(&self, id: &str) -> bool {
        matches!(self.servers.status_of(id), Status::Running | Status::Starting | Status::Stopping)
    }

    pub(crate) fn place_upload(&self, id: &str, file: &Path, name: &str) -> Result<Placed, String> {
        let r = self.servers.record(id).map_err(|e| e.error)?;
        // Neben der Teil-Datei: gleiches Laufwerk, damit Verschieben ohne Kopieren geht.
        let tmp = file.with_extension("dir");
        remove_tree(&tmp).map_err(text)?;
        fs::create_dir_all(&tmp).map_err(text)?;
        let ext = Path::new(name).extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let done = match ext.as_str() {
            "jar" => self.place_jar(&r, file, name, &tmp),
            "mrpack" => self.place_pack(&r, file),
            "mcpack" | "mcaddon" => self.place_bedrock(&r, file, name, &tmp),
            _ => self.place_zip(&r, file, name),
        };
        let _ = remove_tree(&tmp);
        done
    }

    fn place_jar(&self, r: &ServerRecord, file: &Path, name: &str, tmp: &Path) -> Result<Placed, String> {
        let i = info::get(&r.loader).ok_or("Unbekannte Server-Software.")?;
        let folder = i
            .ext_folder
            .ok_or_else(|| format!("{} unterstützt keine Mods oder Plugins.", i.label))?;
        let kinds = mods::jar_kinds(file)?;
        if !mods::compatible(&r.loader, &kinds) {
            return Err(format!(
                "Die Datei ist für {} gebaut, dieser Server nutzt {}. Sie wurde nicht installiert.",
                kinds.join("/"),
                i.label
            ));
        }
        let name = paths::file_name(name, &[".jar"])?;
        let dest = self.servers.server_dir(&r.id).join(folder).join(&name);
        if dest.exists() || dest.with_file_name(format!("{name}.disabled")).exists() {
            return Err(format!("{name} existiert bereits."));
        }
        let named = tmp.join(&name);
        fs::rename(file, &named).map_err(text)?;
        let add = json!({ "id": r.id, "paths": [named] });
        let out = self
            .mods_cmd("mods.addFiles", &add)
            .ok_or("Interner Fehler.")?
            .map_err(|e| e.error)?;
        let mut warnings: Vec<String> = serde_json::from_value(out["warnings"].clone()).unwrap_or_default();
        if out["installed"].as_array().is_none_or(Vec::is_empty) {
            return Err(warnings
                .pop()
                .unwrap_or_else(|| "Die Datei konnte nicht installiert werden.".into()));
        }
        Ok(Placed {
            kind: if folder == "plugins" { "plugin" } else { "mod" },
            undo: Undo::Files {
                paths: vec![format!("{folder}/{name}")],
            },
            warnings,
        })
    }

    fn place_pack(&self, r: &ServerRecord, file: &Path) -> Result<Placed, String> {
        if info::get(&r.loader).and_then(|i| i.ext_folder) != Some("mods") {
            return Err("Modpacks brauchen einen Fabric-, Quilt-, Forge- oder NeoForge-Server.".into());
        }
        let (pack, loader, mc) = modpack::peek(file)?;
        if loader != r.loader && !(r.loader == "quilt" && loader == "fabric") {
            return Err(format!("Das Modpack ist für {loader}, dein Server nutzt {}.", r.loader));
        }
        if mc != r.mc_version {
            return Err(format!("Das Modpack ist für Minecraft {mc}, dein Server nutzt {}.", r.mc_version));
        }
        let _busy = self
            .servers
            .reserve(&r.id)
            .map_err(|_| "Stoppe den Server, bevor du ein Modpack hochlädst.")?;
        // Vorher sichern: Das ist die Grundlage für „Rückgängig“.
        let b = self.servers.backup_held(&r.id, "vor-modpack").map_err(|e| e.error)?;
        let warnings = self.modpack_apply(file, &pack, &r.id)?;
        // Modpacks bringen oft eine eigene server.properties mit fremdem Port mit.
        Servers::set_props_at(&self.servers.server_dir(&r.id), &Servers::port_props(r)).map_err(|e| e.error)?;
        self.scan_later(&r.id);
        Ok(Placed {
            kind: "modpack",
            undo: Undo::Backup { file: b.file },
            warnings,
        })
    }

    fn place_bedrock(&self, r: &ServerRecord, file: &Path, name: &str, tmp: &Path) -> Result<Placed, String> {
        if r.edition != "bedrock" {
            return Err("Bedrock-Packs (.mcpack, .mcaddon) passen nur zu einem Bedrock-Server.".into());
        }
        let unzip = |f: &Path, to: &Path| extract_zip_file(f, to).map_err(|e| format!("Die Datei lässt sich nicht lesen: {e}"));
        unzip(file, tmp)?;
        // .mcaddon enthält oft weitere .mcpack-Dateien.
        for e in fs::read_dir(tmp).map_err(text)?.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mcpack")) {
                unzip(&p, &p.with_extension(""))?;
                fs::remove_file(&p).map_err(text)?;
            }
        }
        let mut found = vec![];
        bedrock_packs(tmp, 3, &mut found);
        if found.is_empty() {
            return Err("Die Datei enthält kein gültiges Bedrock-Pack (manifest.json fehlt).".into());
        }
        let root = self.servers.server_dir(&r.id);
        // Erst alles prüfen, dann verschieben: Sonst bliebe bei einem Fehler die Hälfte liegen.
        let mut plan = vec![];
        for (dir, res) in found {
            let folder = if res { "resource_packs" } else { "behavior_packs" };
            let n = if dir == tmp {
                name.to_string()
            } else {
                format!("{}.x", dir.file_name().unwrap_or_default().to_string_lossy())
            };
            let rel = format!("{folder}/{}", stem(&n)?);
            let dest = paths::join(&root, &rel)?;
            if dest.exists() || plan.iter().any(|(_, _, x)| *x == rel) {
                return Err(format!("{rel} existiert bereits."));
            }
            fs::create_dir_all(root.join(folder)).map_err(text)?;
            plan.push((dir, dest, rel));
        }
        for (from, to, _) in &plan {
            fs::rename(from, to).map_err(text)?;
        }
        Ok(Placed {
            kind: "bedrock-pack",
            undo: Undo::Files {
                paths: plan.into_iter().map(|p| p.2).collect(),
            },
            warnings: vec![
                "Aktiviere das Pack für deine Welt (world_behavior_packs.json bzw. world_resource_packs.json), damit es wirksam wird."
                    .into(),
            ],
        })
    }

    fn place_zip(&self, r: &ServerRecord, file: &Path, name: &str) -> Result<Placed, String> {
        if r.edition == "bedrock" {
            return Err("Für Bedrock nutze .mcpack/.mcaddon.".into());
        }
        let f = fs::File::open(file).map_err(text)?;
        let z = zip::ZipArchive::new(BufReader::new(f)).map_err(|_| "Ungültige ZIP-Datei.")?;
        let world = z
            .file_names()
            .flatten()
            .any(|n| n == "level.dat" || n.split_once('/').is_some_and(|(_, x)| x == "level.dat"));
        let datapack = z.index_for_name("pack.mcmeta").is_some();
        drop(z);
        let dir = self.servers.server_dir(&r.id);
        if world {
            let _busy = self
                .servers
                .reserve(&r.id)
                .map_err(|_| "Stoppe den Server, bevor du eine Welt hochlädst.")?;
            let want = stem(name).ok().filter(|n| worlds::valid_name(n)).unwrap_or_else(|| "welt".into());
            let w = worlds::import(file, &dir, &want, false)?;
            return Ok(Placed {
                kind: "world",
                warnings: vec![format!("Welt „{w}“ importiert. Aktiviere sie im Tab „Welten“.")],
                undo: Undo::Files { paths: vec![w] },
            });
        }
        if !datapack {
            return Err("Unbekannte ZIP-Datei: weder Welt (level.dat) noch Datapack (pack.mcmeta).".into());
        }
        let name = paths::file_name(name, &[".zip"])?;
        let rel = format!("{}/datapacks/{name}", worlds::active(&dir, false));
        let dest = paths::join(&dir, &rel)?;
        if dest.exists() {
            return Err(format!("{name} existiert bereits."));
        }
        fs::create_dir_all(dest.parent().unwrap_or(&dir)).map_err(text)?;
        fs::rename(file, dest).map_err(text)?;
        Ok(Placed {
            kind: "datapack",
            undo: Undo::Files { paths: vec![rel] },
            warnings: vec!["Führe /reload aus, damit das Datapack geladen wird.".into()],
        })
    }

    pub(crate) fn undo_upload(&self, id: &str, kind: &str, undo: &Undo) -> Result<(), String> {
        if self.live(id) && (kind == "world" || matches!(undo, Undo::Backup { .. })) {
            return Err("Stoppe den Server, um diesen Upload rückgängig zu machen.".into());
        }
        let list = match undo {
            Undo::Backup { file } => {
                let a = json!({ "id": id, "file": file });
                let r = self.servers.handle("backups.restore", a).ok_or("Interner Fehler.")?;
                return r.map(drop).map_err(|e| e.error);
            }
            Undo::Files { paths } => paths,
        };
        let dir = self.servers.server_dir(id);
        for rel in list {
            if matches!(kind, "mod" | "plugin") {
                // Über die Mod-Verwaltung: Sie kennt auch ausgeschaltete Dateien und führt ein Verzeichnis.
                let file = rel.rsplit('/').next().unwrap_or(rel);
                let r = self.mods_cmd("mods.remove", &json!({ "id": id, "file": file }));
                if let Some(Err(e)) = r {
                    if e.code != trm_remote::protocol::ErrorCode::NotFound {
                        return Err(e.error);
                    }
                }
                continue;
            }
            let p = paths::join(&dir, rel)?;
            if p.is_dir() {
                remove_tree(&p).map_err(text)?;
            } else if p.exists() {
                fs::remove_file(&p).map_err(text)?;
            }
        }
        Ok(())
    }
}
