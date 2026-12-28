//! Modrinth, CurseForge und Hangar: suchen, passende Version finden, Prüfsummen.

use crate::http::{enc, json_request, Algo, Http};
use serde_json::{json, Value};

const MODRINTH: &str = "https://api.modrinth.com/v2";
const CURSE: &str = "https://api.curseforge.com/v1";
const HANGAR: &str = "https://hangar.papermc.io/api/v1";

type Res<T> = Result<T, String>;

/// Eine herunterladbare Datei mit allem, was für Installation und spätere Updates nötig ist.
#[derive(Debug, Clone, Default)]
pub struct Download {
    pub name: String,
    pub url: String,
    pub sum: Option<(Algo, String)>,
    pub sha1: Option<String>,
    pub version_id: String,
    pub version: String,
    /// Benötigte weitere Projekte bzw. (bei Hangar) Plugin-Namen.
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub incompatible: Vec<String>,
}

pub struct Query<'a> {
    pub text: &'a str,
    pub kind: &'a str,
    pub loader: Option<&'a str>,
    pub mc: Option<&'a str>,
    pub category: Option<&'a str>,
    pub offset: u64,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// Welche Modrinth-Kategorien ein Server akzeptiert.
pub fn modrinth_loaders(loader: &str) -> &'static [&'static str] {
    match loader {
        "fabric" => &["fabric"],
        "quilt" => &["quilt", "fabric"],
        "forge" => &["forge"],
        "neoforge" => &["neoforge"],
        "paper" => &["paper", "spigot", "bukkit"],
        "purpur" => &["purpur", "paper", "spigot", "bukkit"],
        "folia" => &["folia"],
        "spigot" => &["spigot", "bukkit"],
        "velocity" => &["velocity"],
        "waterfall" | "bungeecord" => &["bungeecord", "waterfall"],
        _ => &[],
    }
}

pub fn hangar_platform(loader: &str) -> Option<&'static str> {
    match loader {
        "paper" | "purpur" | "folia" | "spigot" => Some("PAPER"),
        "velocity" => Some("VELOCITY"),
        "waterfall" | "bungeecord" => Some("WATERFALL"),
        _ => None,
    }
}

/// CurseForge: 1 Forge, 4 Fabric, 5 Quilt, 6 NeoForge.
fn curse_loader(loader: &str) -> Option<u8> {
    match loader {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

// ---------- Modrinth ----------
fn mr(http: &dyn Http, path: &str) -> Res<Value> {
    json_request(http, "Modrinth", "GET", &format!("{MODRINTH}{path}"), &[], None)
}

pub fn search_modrinth(http: &dyn Http, q: &Query) -> Res<Value> {
    let mut facets = vec![vec![format!("project_type:{}", q.kind)]];
    let loaders = q.loader.map_or(&[][..], modrinth_loaders);
    if !loaders.is_empty() {
        facets.push(loaders.iter().map(|l| format!("categories:{l}")).collect());
    }
    if let Some(v) = q.mc {
        facets.push(vec![format!("versions:{v}")]);
    }
    if let Some(c) = q.category {
        facets.push(vec![format!("categories:{c}")]);
    }
    let index = if q.text.is_empty() { "downloads" } else { "relevance" };
    let r = mr(
        http,
        &format!(
            "/search?query={}&facets={}&limit=20&offset={}&index={index}",
            enc(q.text),
            enc(&json!(facets).to_string()),
            q.offset
        ),
    )?;
    let hits: Vec<Value> = arr(&r["hits"])
        .iter()
        .map(|h| {
            json!({ "source": "modrinth", "id": h["project_id"], "slug": h["slug"], "title": h["title"], "description": h["description"],
                "iconUrl": h["icon_url"], "downloads": h["downloads"], "author": h["author"], "categories": arr(&h["categories"]) })
        })
        .collect();
    Ok(json!({ "hits": hits, "total": r["total_hits"].as_u64().unwrap_or(0) }))
}

fn mr_download(v: &Value) -> Res<Download> {
    let files = arr(&v["files"]);
    let f = files
        .iter()
        .find(|f| f["primary"] == true)
        .or(files.first())
        .ok_or("Die Version enthält keine Datei.")?;
    let sha512 = f["hashes"]["sha512"].as_str().ok_or("Modrinth nennt keine Prüfsumme.")?;
    let mut d = Download {
        name: s(&f["filename"]),
        url: s(&f["url"]),
        sum: Some((Algo::Sha512, sha512.into())),
        sha1: f["hashes"]["sha1"].as_str().map(str::to_string),
        version_id: s(&v["id"]),
        version: s(&v["version_number"]),
        ..Download::default()
    };
    for dep in arr(&v["dependencies"]) {
        let list = match dep["dependency_type"].as_str() {
            Some("required") => &mut d.required,
            Some("optional") => &mut d.optional,
            Some("incompatible") => &mut d.incompatible,
            _ => continue,
        };
        // Manche Abhängigkeiten nennen nur eine Version; „version:“ löst der Aufrufer über [`modrinth_project_of`] auf.
        if let Some(p) = dep["project_id"].as_str() {
            list.push(p.into());
        } else if let Some(v) = dep["version_id"].as_str() {
            list.push(format!("version:{v}"));
        }
    }
    Ok(d)
}

/// Neueste passende Version, Release vor Beta/Alpha.
pub fn modrinth_version(http: &dyn Http, project: &str, loaders: &[&str], mc: Option<&str>) -> Res<Option<Download>> {
    let mut p = Vec::new();
    if !loaders.is_empty() {
        p.push(format!("loaders={}", enc(&json!(loaders).to_string())));
    }
    if let Some(m) = mc {
        p.push(format!("game_versions={}", enc(&json!([m]).to_string())));
    }
    let tail = if p.is_empty() { String::new() } else { format!("?{}", p.join("&")) };
    let r = mr(http, &format!("/project/{}/version{tail}", enc(project)))?;
    let list = arr(&r);
    list.iter()
        .find(|v| v["version_type"] == "release")
        .or(list.first())
        .map(mr_download)
        .transpose()
}

pub fn modrinth_project_of(http: &dyn Http, version: &str) -> Res<String> {
    Ok(s(&mr(http, &format!("/version/{}", enc(version)))?["project_id"]))
}

/// Titel und Symbol eines Projekts.
pub fn modrinth_info(http: &dyn Http, project: &str) -> Res<(String, Option<String>)> {
    let r = mr(http, &format!("/project/{}", enc(project)))?;
    let title = r["title"].as_str().ok_or("Die Antwort von Modrinth ist nicht lesbar.")?;
    Ok((title.into(), r["icon_url"].as_str().map(str::to_string)))
}

/// Neueste passende Version je installierter Datei (nach SHA-1).
pub fn modrinth_latest(http: &dyn Http, sha1s: &[String], loaders: &[&str], mc: &str) -> Res<Value> {
    if sha1s.is_empty() {
        return Ok(json!({}));
    }
    let b = json!({ "hashes": sha1s, "algorithm": "sha1", "loaders": loaders, "game_versions": [mc] });
    json_request(http, "Modrinth", "POST", &format!("{MODRINTH}/version_files/update"), &[], Some(&b))
}

/// Bekannte Dateien (nach SHA-1) mit Projekt und Version.
pub fn modrinth_known(http: &dyn Http, sha1s: &[String]) -> Res<Value> {
    let b = json!({ "hashes": sha1s, "algorithm": "sha1" });
    json_request(http, "Modrinth", "POST", &format!("{MODRINTH}/version_files"), &[], Some(&b))
}

/// Mehrere Projekte auf einmal, unter anderem mit `client_side` und `server_side`.
pub fn modrinth_projects(http: &dyn Http, ids: &[&str]) -> Res<Value> {
    let list = crate::http::enc(&json!(ids).to_string());
    json_request(http, "Modrinth", "GET", &format!("{MODRINTH}/projects?ids={list}"), &[], None)
}

// ---------- CurseForge ----------
fn cf(http: &dyn Http, key: &str, path: &str, body: Option<&Value>) -> Res<Value> {
    let method = if body.is_some() { "POST" } else { "GET" };
    json_request(http, "CurseForge", method, &format!("{CURSE}{path}"), &[("x-api-key", key)], body).map_err(|e| {
        if e.contains("(401)") || e.contains("(403)") {
            "CurseForge hat den API-Key abgelehnt. Prüfe ihn in den Einstellungen.".into()
        } else {
            e
        }
    })
}

pub fn search_curse(http: &dyn Http, key: &str, q: &Query) -> Res<Value> {
    let class = match q.kind {
        "plugin" => 5,
        "modpack" => 4471,
        _ => 6,
    };
    let sort = if q.text.is_empty() { 6 } else { 2 };
    let mut p = format!(
        "gameId=432&classId={class}&searchFilter={}&pageSize=20&index={}&sortField={sort}&sortOrder=desc",
        enc(q.text),
        q.offset
    );
    if let Some(m) = q.mc {
        p += &format!("&gameVersion={}", enc(m));
    }
    if let Some(t) = q.loader.and_then(curse_loader).filter(|_| q.kind == "mod") {
        p += &format!("&modLoaderType={t}");
    }
    let r = cf(http, key, &format!("/mods/search?{p}"), None)?;
    let hits: Vec<Value> = arr(&r["data"])
        .iter()
        .map(|m| {
            json!({ "source": "curseforge", "id": m["id"].to_string(), "slug": m["slug"], "title": m["name"], "description": m["summary"],
                "iconUrl": m["logo"]["thumbnailUrl"], "downloads": m["downloadCount"], "author": m["authors"][0]["name"], "categories": [] })
        })
        .collect();
    Ok(json!({ "hits": hits, "total": r["pagination"]["totalCount"].as_u64().unwrap_or(0) }))
}

/// Eine Datei von CurseForge. Die Adresse fehlt (leer), wenn der Autor fremde Programme ausschließt.
fn cf_download(f: &Value) -> Download {
    let sha1 = arr(&f["hashes"]).iter().find(|h| h["algo"] == 1).map(|h| s(&h["value"]));
    Download {
        name: s(&f["fileName"]),
        url: s(&f["downloadUrl"]),
        sum: sha1.clone().map(|h| (Algo::Sha1, h)),
        sha1,
        version_id: f["id"].to_string(),
        version: s(&f["displayName"]),
        required: arr(&f["dependencies"])
            .iter()
            .filter(|d| d["relationType"] == 3)
            .map(|d| d["modId"].to_string())
            .collect(),
        ..Download::default()
    }
}

pub fn curse_file(http: &dyn Http, key: &str, project: &str, mc: &str, loader: &str) -> Res<Option<Download>> {
    let l = curse_loader(loader).map(|t| format!("&modLoaderType={t}")).unwrap_or_default();
    let r = cf(
        http,
        key,
        &format!("/mods/{}/files?gameVersion={}&pageSize=5{l}", enc(project), enc(mc)),
        None,
    )?;
    Ok(arr(&r["data"]).first().map(cf_download))
}

pub fn curse_files(http: &dyn Http, key: &str, ids: &[u64]) -> Res<Vec<Download>> {
    let r = cf(http, key, "/mods/files", Some(&json!({ "fileIds": ids })))?;
    Ok(arr(&r["data"]).iter().map(cf_download).collect())
}

pub fn curse_info(http: &dyn Http, key: &str, project: &str) -> Res<(String, Option<String>)> {
    let r = cf(http, key, &format!("/mods/{}", enc(project)), None)?;
    let d = &r["data"];
    Ok((s(&d["name"]), d["logo"]["thumbnailUrl"].as_str().map(str::to_string)))
}

/// Treffer nach CurseForge-Fingerabdruck: `(Fingerabdruck, Projekt, Version)`.
pub fn curse_known(http: &dyn Http, key: &str, prints: &[u32]) -> Res<Vec<(u32, String, String)>> {
    let r = cf(http, key, "/fingerprints", Some(&json!({ "fingerprints": prints })))?;
    Ok(arr(&r["data"]["exactMatches"])
        .iter()
        .filter_map(|m| {
            let p = u32::try_from(m["file"]["fileFingerprint"].as_u64()?).ok()?;
            Some((p, m["id"].to_string(), s(&m["file"]["displayName"])))
        })
        .collect())
}

// ---------- Hangar ----------
fn hangar(http: &dyn Http, path: &str) -> Res<Value> {
    json_request(http, "Hangar", "GET", &format!("{HANGAR}{path}"), &[], None)
}

pub fn search_hangar(http: &dyn Http, q: &Query, platform: &str) -> Res<Value> {
    let v =
        q.mc.filter(|_| platform == "PAPER")
            .map(|m| format!("&version={}", enc(m)))
            .unwrap_or_default();
    let r = hangar(
        http,
        &format!(
            "/projects?q={}&limit=20&offset={}&platform={platform}{v}&sort=-downloads",
            enc(q.text),
            q.offset
        ),
    )?;
    let hits: Vec<Value> = arr(&r["result"])
        .iter()
        .map(|p| {
            let (owner, slug) = (s(&p["namespace"]["owner"]), s(&p["namespace"]["slug"]));
            json!({ "source": "hangar", "id": format!("{owner}/{slug}"), "slug": slug, "title": p["name"], "description": s(&p["description"]),
                "iconUrl": p["avatarUrl"], "downloads": p["stats"]["downloads"].as_u64().unwrap_or(0), "author": owner,
                "categories": p["category"].as_str().into_iter().collect::<Vec<_>>() })
        })
        .collect();
    Ok(json!({ "hits": hits, "total": r["pagination"]["count"].as_u64().unwrap_or(0) }))
}

pub fn hangar_file(http: &dyn Http, slug: &str, platform: &str, mc: &str) -> Res<Option<Download>> {
    let v = if platform == "PAPER" {
        format!("&platformVersion={}", enc(mc))
    } else {
        String::new()
    };
    let r = hangar(http, &format!("/projects/{}/versions?limit=1&platform={platform}{v}", enc(slug)))?;
    let Some(v) = arr(&r["result"]).first() else { return Ok(None) };
    let f = &v["downloads"][platform]["fileInfo"];
    let (Some(name), Some(sum)) = (f["name"].as_str(), f["sha256Hash"].as_str()) else {
        return Err("Dieses Plugin wird extern gehostet und kann nicht automatisch installiert werden.".into());
    };
    let version = s(&v["name"]);
    Ok(Some(Download {
        name: name.into(),
        url: format!("{HANGAR}/projects/{}/versions/{}/{platform}/download", enc(slug), enc(&version)),
        sum: Some((Algo::Sha256, sum.into())),
        version_id: version.clone(),
        version,
        required: arr(&v["pluginDependencies"][platform])
            .iter()
            .filter(|d| d["required"] == true)
            .map(|d| s(&d["name"]))
            .collect(),
        ..Download::default()
    }))
}
