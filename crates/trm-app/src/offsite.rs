//! Zweites Backup-Ziel: verschlüsselt, ohne Doppeltes, nach Zeitplan. Lässt sich mit dem Schlüssel auf jedem PC wiederherstellen.
//!
//! Aufbau am Ziel: `repo.json` (Kennung), `data/xx/…` (Blöcke), `snaps/….kopf` (Kurzfassung) und `snaps/….liste` (alle Dateien).
//! Große Dateien werden in Blöcke zu 1 MB geteilt, kleine zu Bündeln gepackt. Jeder Block liegt nur einmal da.

use crate::backups::EXCLUDE;
use crate::files::write_atomic;
use crate::offsite_store::{clean_key, new_key, Crypt, Folder, Store, WebDav, S3};
use crate::phone::Kind;
use crate::servers::{bad, bedrock_port, err, internal, lock, now_ms, random_hex, Claim, Servers};
use crate::{install, paths, App};
use chrono::{DateTime, Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use trm_core::process::Status;
use trm_core::records::ServerRecord;
use trm_loaders::info;
use trm_remote::protocol::{ApiError, ErrorCode};

const KEY: &str = "offsite-key";
const ACCESS: &str = "offsite-access";
const BLOCK: usize = 1024 * 1024;
/// Kleinere Dateien kommen zusammen in ein Bündel.
const SMALL: u64 = 128 * 1024;
const LOCK_MS: u64 = 30 * 60_000;
const CHECK_EVERY_MS: u64 = 7 * 24 * 3_600_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    repo: Option<String>,
    /// Für welches Ziel `repo` gilt.
    target: String,
    last_try: u64,
    last_ok: u64,
    error: Option<String>,
    checked: u64,
    check_error: Option<String>,
    /// Zuletzt neu übertragene Bytes.
    sent: u64,
}

#[derive(Default)]
pub(crate) struct Offsite {
    job: Mutex<Option<Value>>,
    busy: AtomicBool,
    stop: AtomicBool,
}

#[derive(Serialize, Deserialize)]
struct RepoFile {
    version: u32,
    id: String,
    salt: String,
    check: String,
}

struct Repo {
    id: String,
    store: Box<dyn Store>,
    crypt: Crypt,
}

enum Fault {
    /// Am Ziel liegt eine Sicherung, aber der Schlüssel fehlt oder passt nicht.
    NeedKey,
    Empty,
    Other(String),
}

impl From<String> for Fault {
    fn from(s: String) -> Self {
        Fault::Other(s)
    }
}

/// Eine Datei: Pfad, Größe, Änderungszeit, Blöcke, bei Bündeln die Stelle darin.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Item {
    p: String,
    s: u64,
    m: u64,
    c: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    o: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    #[serde(default)]
    id: String,
    server_id: String,
    name: String,
    loader: String,
    mc_version: String,
    host: String,
    at: u64,
    size: u64,
    files: usize,
}

#[derive(Serialize, Deserialize)]
struct Body {
    server: ServerRecord,
    files: Vec<Item>,
}

/// Was von der letzten Sicherung noch gilt, damit unveränderte Dateien nicht einmal gelesen werden.
struct Job<'a> {
    app: &'a App,
    label: String,
    total: AtomicU64,
    done: AtomicU64,
    shown: Mutex<u64>,
}

impl Job<'_> {
    fn step(&self, bytes: u64) -> Result<(), String> {
        let d = self.done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if self.app.offsite.stop.load(Ordering::SeqCst) {
            return Err("Abgebrochen.".into());
        }
        let now = now_ms();
        let mut s = lock(&self.shown);
        if now.saturating_sub(*s) > 400 {
            *s = now;
            let t = self.total.load(Ordering::Relaxed).max(1);
            self.app.offsite_show(&self.label, Some(d as f64 / t as f64 * 100.0));
        }
        Ok(())
    }
}

const OWN_DATA: [&str; 2] = ["mods.json", "statistik.json"];

fn file(p: &Path, rel: String, out: &mut Vec<Item>) {
    // Zwischen Auflisten und Lesen verschwunden: gehört nicht mehr dazu.
    let Some(m) = fs::metadata(p).ok().filter(fs::Metadata::is_file) else {
        return;
    };
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    out.push(Item {
        p: rel,
        s: m.len(),
        m: time.map_or(0, |d| d.as_millis() as u64),
        c: vec![],
        o: None,
    });
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<Item>) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let t = e.file_type()?;
        let p = e.path();
        let Ok(rel) = p.strip_prefix(root) else { continue };
        let Some(rel) = rel.to_str().map(|r| r.replace('\\', "/")) else {
            continue;
        };
        if rel == ".trm" {
            // Herkunft der Mods und die Statistik ziehen mit um, der Rest gilt nur für diesen PC.
            for x in OWN_DATA {
                file(&p.join(x), format!(".trm/{x}"), out);
            }
            continue;
        }
        if EXCLUDE.contains(&rel.as_str()) || e.file_name() == "session.lock" {
            continue;
        }
        if t.is_dir() {
            walk(root, &p, out)?;
        } else if t.is_file() {
            file(&p, rel, out);
        }
    }
    Ok(())
}

/// Bündel aus kleinen Dateien. Die Grenzen hängen nur an den Namen: Eine neue Datei verschiebt höchstens ihr eigenes Bündel.
fn bundles(small: &[usize], all: &[Item]) -> Vec<Vec<usize>> {
    let (mut out, mut cur, mut size) = (Vec::new(), Vec::new(), 0u64);
    for &i in small {
        let cut = all[i].p.bytes().fold(17u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 48 == 0;
        if !cur.is_empty() && (cut || size + all[i].s > 2 * BLOCK as u64) {
            out.push(std::mem::take(&mut cur));
            size = 0;
        }
        size += all[i].s;
        cur.push(i);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn block_path(id: &str) -> String {
    format!("data/{}/{id}", id.get(..2).unwrap_or("00"))
}

/// Der letzte geplante Zeitpunkt bis `now`.
fn due(now: DateTime<Local>, time: &str, weekly: bool, last: u64) -> bool {
    let Ok(t) = chrono::NaiveTime::parse_from_str(time, "%H:%M") else {
        return false;
    };
    let mut day = now.date_naive();
    if now.time() < t {
        day = day.pred_opt().unwrap_or(day);
    }
    let Some(at) = Local.from_local_datetime(&day.and_time(t)).earliest() else {
        return false;
    };
    let at = at.timestamp_millis().max(0) as u64;
    last < at.saturating_sub(if weekly { 6 * 24 * 3_600_000 } else { 0 })
}

impl App {
    fn offsite_dir(&self) -> PathBuf {
        self.dirs.data.join("offsite")
    }
    fn offsite_saved(&self) -> Saved {
        fs::read(self.offsite_dir().join("state.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn offsite_save(&self, f: impl FnOnce(&mut Saved)) {
        let mut s = self.offsite_saved();
        f(&mut s);
        let _ = fs::create_dir_all(self.offsite_dir());
        if let Ok(b) = serde_json::to_vec_pretty(&s) {
            if let Err(e) = write_atomic(&self.offsite_dir().join("state.json"), &b) {
                self.warn(&format!("Stand der Sicherung nicht gespeichert: {e}"));
            }
        }
    }
    fn offsite_show(&self, label: &str, percent: Option<f64>) {
        *lock(&self.offsite.job) = Some(json!({ "label": label, "percent": percent }));
        self.servers.emit("offsite.state", self.offsite_state());
    }

    fn offsite_store(&self, set: &Value) -> Result<Box<dyn Store>, String> {
        let s = |k: &str| set[k].as_str().unwrap_or("").trim().to_string();
        let http = self.servers.o.http.clone();
        let access = || {
            self.vault
                .look(ACCESS)?
                .ok_or_else(|| "Trage zuerst das Passwort oder den geheimen Schlüssel ein.".to_string())
        };
        let web = || {
            let u = s("url");
            if crate::http::lan_url(&u) || u.starts_with("https://") || u.starts_with("http://127.0.0.1:") {
                Ok(u)
            } else {
                Err("Die Adresse muss mit https:// beginnen. Nur Geräte im Heimnetz dürfen http:// benutzen.".to_string())
            }
        };
        Ok(match s("kind").as_str() {
            "folder" => Box::new(Folder::new(&s("path"))?),
            "webdav" => Box::new(WebDav::new(http, &web()?, &s("user"), &access()?)),
            "s3" => {
                if s("bucket").is_empty() {
                    return Err("Trage den Namen des Buckets ein.".into());
                }
                Box::new(S3 {
                    http,
                    endpoint: web()?,
                    bucket: s("bucket"),
                    region: s("region"),
                    key: s("user"),
                    secret: access()?,
                })
            }
            _ => return Err("Es ist noch kein zweites Backup-Ziel eingerichtet.".into()),
        })
    }

    fn offsite_target(set: &Value) -> String {
        ["kind", "path", "url", "bucket"].map(|k| set[k].as_str().unwrap_or("")).join("|")
    }

    fn offsite_open(&self, key: Option<&str>) -> Result<Repo, Fault> {
        let set = self.setting("offsite");
        let store = self.offsite_store(&set)?;
        let Some(b) = store.get("repo.json")? else {
            let s = self.offsite_saved();
            if s.repo.is_some() && s.target == Self::offsite_target(&set) {
                return Err(Fault::Other(
                    "Am Ziel liegt die Sicherung nicht mehr. Ist das richtige Laufwerk angeschlossen?".into(),
                ));
            }
            return Err(Fault::Empty);
        };
        let r: RepoFile = serde_json::from_slice(&b).map_err(|_| "Die Kenndatei der Sicherung ist beschädigt.".to_string())?;
        if r.version > 1 {
            return Err(Fault::Other(
                "Diese Sicherung stammt von einer neueren TRM-Craft-Version. Aktualisiere die App zuerst.".into(),
            ));
        }
        let key = match key {
            Some(k) => Some(k.to_string()),
            None => self.vault.look(KEY)?,
        };
        let crypt = Crypt::new(&key.ok_or(Fault::NeedKey)?, &r.salt)?;
        let check = hex::decode(&r.check).map_err(|e| e.to_string())?;
        crypt.open("repo", &check).map_err(|_| Fault::NeedKey)?;
        Ok(Repo { id: r.id, store, crypt })
    }

    fn offsite_ready(&self) -> Result<Repo, String> {
        self.offsite_open(None).map_err(|f| match f {
            Fault::NeedKey => {
                "Für diese Sicherung fehlt der Wiederherstellungs-Schlüssel. Trage ihn in den Einstellungen unter „Backups“ ein.".into()
            }
            Fault::Empty => "Verbinde das zweite Backup-Ziel zuerst in den Einstellungen.".into(),
            Fault::Other(e) => e,
        })
    }

    /// Verbindet das Ziel oder richtet es neu ein.
    fn offsite_connect(&self, a: &Value) -> Result<Value, ApiError> {
        let given = match a["key"].as_str().filter(|k| !k.trim().is_empty()) {
            Some(k) => Some(clean_key(k).ok_or_else(|| bad("Der Schlüssel hat 30 Zeichen in sechs Gruppen. Prüfe, ob etwas fehlt."))?),
            None => None,
        };
        let set = self.setting("offsite");
        let mut new = None;
        let repo = match self.offsite_open(given.as_deref()) {
            Ok(r) => r,
            Err(Fault::NeedKey) if given.is_some() => return Err(bad("Dieser Schlüssel passt nicht zu der Sicherung an diesem Ort.")),
            Err(Fault::NeedKey) => return Ok(json!({ "needKey": true })),
            Err(Fault::Other(e)) if a["fresh"] != true => return Err(err(ErrorCode::Conflict, e)),
            Err(_) => {
                // Ein Schlüssel für alle Ziele: Wer ihn schon notiert hat, muss es nicht noch einmal tun.
                let key = match given.clone().or(self.vault.look(KEY).map_err(internal)?) {
                    Some(k) => k,
                    None => new_key().map_err(internal)?,
                };
                let (id, salt) = (random_hex(8), random_hex(16));
                let store = self.offsite_store(&set).map_err(|e| err(ErrorCode::Conflict, e))?;
                let crypt = Crypt::new(&key, &salt).map_err(internal)?;
                let check = hex::encode(crypt.seal("repo", b"trm-craft").map_err(internal)?);
                // Erst sicher aufheben, dann verwenden.
                self.vault.set(KEY, &key).map_err(internal)?;
                let f = RepoFile {
                    version: 1,
                    id: id.clone(),
                    salt,
                    check,
                };
                let b = serde_json::to_vec_pretty(&f).map_err(internal)?;
                store.put("repo.json", &b).map_err(|e| err(ErrorCode::Conflict, e))?;
                new = Some(key);
                Repo { id, store, crypt }
            }
        };
        if let Some(k) = given {
            self.vault.set(KEY, &k).map_err(internal)?;
        }
        self.offsite_save(|s| {
            if s.repo.as_ref() != Some(&repo.id) {
                *s = Saved::default();
            }
            (s.repo, s.target, s.error) = (Some(repo.id.clone()), Self::offsite_target(&set), None);
        });
        let mut v = self.offsite_state();
        v["newKey"] = json!(new);
        self.servers.emit("offsite.state", self.offsite_state());
        Ok(v)
    }

    fn offsite_state(&self) -> Value {
        let (s, set) = (self.offsite_saved(), self.setting("offsite"));
        let ready = s.repo.is_some() && s.target == Self::offsite_target(&set) && set["kind"] != "none";
        json!({
            "ready": ready, "job": *lock(&self.offsite.job), "lastTry": s.last_try, "lastOk": s.last_ok, "error": s.error,
            "checked": s.checked, "checkError": s.check_error, "sent": s.sent,
        })
    }

    // ---------- Sperre am Ziel ----------

    /// Zwei PCs dürfen nicht gleichzeitig aufräumen und sichern.
    fn offsite_lock(repo: &Repo, own: &str) -> Result<(), String> {
        let host = sysinfo::System::host_name().unwrap_or_else(|| "PC".into());
        if let Some(l) = repo
            .store
            .get("sperre.json")?
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        {
            if l["own"] != own && now_ms().saturating_sub(l["at"].as_u64().unwrap_or(0)) < LOCK_MS && l["host"] != json!(host) {
                return Err(format!(
                    "Gerade sichert „{}“ an denselben Ort. Versuche es später noch einmal.",
                    l["host"].as_str().unwrap_or("ein anderer PC")
                ));
            }
        }
        repo.store.put(
            "sperre.json",
            json!({ "own": own, "host": host, "at": now_ms() }).to_string().as_bytes(),
        )
    }

    // ---------- Sichern ----------

    fn offsite_cache(&self, repo: &Repo, server: &str) -> PathBuf {
        self.offsite_dir().join(&repo.id).join(format!("{server}.json"))
    }

    fn offsite_one(&self, repo: &Repo, known: &mut HashSet<String>, id: &str) -> Result<u64, String> {
        let s = &self.servers;
        let rec = s.record(id).map_err(|e| e.error)?;
        let label = format!("„{}“ wird gesichert", rec.name);
        self.offsite_show(&label, None);
        let cache = self.offsite_cache(repo, id);
        let prev: Vec<Item> = fs::read(&cache)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let old: HashMap<&str, &Item> = prev.iter().map(|i| (i.p.as_str(), i)).collect();
        let mut members: HashMap<&str, Vec<&str>> = HashMap::new();
        for i in prev.iter().filter(|i| i.o.is_some()) {
            members.entry(i.c[0].as_str()).or_default().push(&i.p);
        }
        let (src, stage) = (s.server_dir(id), self.offsite_dir().join(format!("stage-{id}")));
        install::remove_tree(&stage).map_err(|e| e.to_string())?;
        fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        // Nur das Geänderte kurz zur Seite kopieren: So ist das Speichern der Welt höchstens Sekunden aus, nicht den ganzen Upload lang.
        let made = s.with_saved(id, false, || {
            let mut all = Vec::new();
            walk(&src, &src, &mut all).map_err(|e| format!("Der Server-Ordner ist nicht lesbar: {e}"))?;
            all.sort_by(|a, b| a.p.cmp(&b.p));
            let same = |i: &Item| {
                old.get(i.p.as_str())
                    .filter(|o| o.s == i.s && o.m == i.m && o.c.iter().all(|c| known.contains(c)))
                    .copied()
            };
            let mut copy: Vec<usize> = Vec::new();
            let mut packs: Vec<Vec<usize>> = Vec::new();
            for (i, x) in all.iter_mut().enumerate().filter(|(_, x)| x.s >= SMALL) {
                match same(x).filter(|o| o.o.is_none()) {
                    Some(o) => x.c.clone_from(&o.c),
                    None => copy.push(i),
                }
            }
            let small: Vec<usize> = (0..all.len()).filter(|i| all[*i].s < SMALL).collect();
            for b in bundles(&small, &all) {
                let kept: Option<Vec<&Item>> = b.iter().map(|i| same(&all[*i]).filter(|o| o.o.is_some())).collect();
                let whole = kept.filter(|k| {
                    let c = &k[0].c[0];
                    k.iter().all(|x| x.c[0] == *c) && members.get(c.as_str()).is_some_and(|m| m.len() == k.len())
                });
                match whole {
                    Some(k) => {
                        let k: Vec<(Vec<String>, Option<u64>)> = k.iter().map(|x| (x.c.clone(), x.o)).collect();
                        for (i, x) in b.iter().zip(k) {
                            (all[*i].c, all[*i].o) = x;
                        }
                    }
                    None => {
                        copy.extend(&b);
                        packs.push(b);
                    }
                }
            }
            let need: u64 = copy.iter().map(|i| all[*i].s).sum();
            if fs4::available_space(&stage).is_ok_and(|f| f < need + 512 * 1024 * 1024) {
                return Err("Auf dieser Festplatte ist zu wenig Platz, um die Sicherung vorzubereiten.".into());
            }
            let mut lost = HashSet::new();
            for i in &copy {
                let (from, to) = (src.join(&all[*i].p), stage.join(&all[*i].p));
                fs::create_dir_all(to.parent().unwrap_or(&stage)).map_err(|e| e.to_string())?;
                match fs::copy(&from, &to) {
                    Ok(n) => all[*i].s = n,
                    // Eine gesperrte Datei darf nicht die ganze Sicherung verhindern.
                    Err(e) => {
                        self.warn(&format!("Zweites Backup: {} fehlt ({e})", all[*i].p));
                        lost.insert(*i);
                    }
                }
            }
            Ok((all, packs, lost))
        });
        let r = made
            .map_err(|e| e.error)
            .and_then(|(all, packs, lost)| self.offsite_upload(repo, known, &label, &stage, all, &packs, &lost));
        let _ = install::remove_tree(&stage);
        let (files, sent) = r?;
        if files.is_empty() {
            return Err(format!("„{}“ hat keine Dateien.", rec.name));
        }
        let now = now_ms();
        let name = format!("{now}-{}", random_hex(4));
        let head = Head {
            id: String::new(),
            server_id: rec.id.clone(),
            name: rec.name.clone(),
            loader: rec.loader.clone(),
            mc_version: rec.mc_version.clone(),
            host: sysinfo::System::host_name().unwrap_or_default(),
            at: now,
            size: files.iter().map(|f| f.s).sum(),
            files: files.len(),
        };
        let body = Body { server: rec, files };
        // Der Kopf kommt zuletzt: Erst damit gilt der Stand als vollständig.
        for (ext, b) in [("liste", serde_json::to_vec(&body)), ("kopf", serde_json::to_vec(&head))] {
            let n = format!("snaps/{name}.{ext}");
            repo.store.put(&n, &repo.crypt.seal(&n, &b.map_err(|e| e.to_string())?)?)?;
        }
        fs::create_dir_all(cache.parent().unwrap_or(&cache)).map_err(|e| e.to_string())?;
        write_atomic(&cache, &serde_json::to_vec(&body.files).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Ok(sent)
    }

    #[allow(clippy::too_many_arguments)]
    fn offsite_upload(
        &self,
        repo: &Repo,
        known: &mut HashSet<String>,
        label: &str,
        stage: &Path,
        mut all: Vec<Item>,
        packs: &[Vec<usize>],
        lost: &HashSet<usize>,
    ) -> Result<(Vec<Item>, u64), String> {
        let todo: u64 = all.iter().filter(|i| i.c.is_empty()).map(|i| i.s).sum();
        let job = Job {
            app: self,
            label: label.to_string(),
            total: AtomicU64::new(todo),
            done: AtomicU64::new(0),
            shown: Mutex::new(0),
        };
        let (fail, sent) = (Mutex::new(None::<String>), AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel::<(String, Vec<u8>)>(4);
        let rx = Mutex::new(rx);
        let r = std::thread::scope(|sc| -> Result<(), String> {
            let (rx, fail, sent) = (&rx, &fail, &sent);
            for _ in 0..4 {
                sc.spawn(move || loop {
                    let next = lock(rx).recv();
                    let Ok((id, plain)) = next else { return };
                    // Nach dem ersten Fehler nur noch leeren, sonst wartet der Leser ewig.
                    if lock(fail).is_some() {
                        continue;
                    }
                    let n = block_path(&id);
                    let r = repo.crypt.seal(&n, &plain).and_then(|b| {
                        sent.fetch_add(b.len() as u64, Ordering::Relaxed);
                        repo.store.put(&n, &b)
                    });
                    if let Err(e) = r {
                        lock(fail).get_or_insert(e);
                    }
                });
            }
            let mut send = |plain: Vec<u8>| -> Result<String, String> {
                let id = repo.crypt.name(&plain);
                let n = plain.len() as u64;
                if known.insert(id.clone()) {
                    tx.send((id.clone(), plain)).map_err(|e| e.to_string())?;
                }
                if let Some(e) = lock(fail).clone() {
                    return Err(e);
                }
                job.step(n).map(|()| id)
            };
            for pack in packs {
                let mut buf = Vec::new();
                let mut at = Vec::new();
                for &i in pack.iter().filter(|i| !lost.contains(i)) {
                    let b = fs::read(stage.join(&all[i].p)).map_err(|e| e.to_string())?;
                    at.push((i, buf.len() as u64));
                    all[i].s = b.len() as u64;
                    buf.extend(b);
                }
                if at.is_empty() {
                    continue;
                }
                let id = send(buf)?;
                for (i, o) in at {
                    (all[i].c, all[i].o) = (vec![id.clone()], Some(o));
                }
            }
            for (i, x) in all.iter_mut().enumerate() {
                // Bündel sind hier schon fertig. Übrig sind große Dateien, auch wenn sie bis zum Kopieren geschrumpft sind.
                if !x.c.is_empty() || lost.contains(&i) {
                    continue;
                }
                let mut f = fs::File::open(stage.join(&x.p)).map_err(|e| e.to_string())?;
                loop {
                    let mut b = Vec::with_capacity(BLOCK);
                    Read::by_ref(&mut f)
                        .take(BLOCK as u64)
                        .read_to_end(&mut b)
                        .map_err(|e| e.to_string())?;
                    if b.is_empty() && !x.c.is_empty() {
                        break;
                    }
                    let id = send(b)?;
                    x.c.push(id);
                }
            }
            drop(tx);
            Ok(())
        });
        // Der erste Fehler beim Hochladen ist die eigentliche Ursache.
        let failed = lock(&fail).take();
        if let Some(e) = failed.or(r.err()) {
            // Nicht alles ist angekommen: Die Liste der bekannten Blöcke stimmt nicht mehr.
            known.clear();
            return Err(e);
        }
        all.retain(|i| !i.c.is_empty());
        Ok((all, sent.load(Ordering::Relaxed)))
    }

    fn offsite_heads(&self, repo: &Repo) -> Result<Vec<Head>, String> {
        let file = self.offsite_dir().join(&repo.id).join("koepfe.json");
        let mut seen: BTreeMap<String, Head> = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let names: Vec<String> = repo
            .store
            .list("snaps")?
            .into_iter()
            .filter_map(|(n, _)| n.strip_suffix(".kopf").map(str::to_string))
            .collect();
        let (before, mut out) = (seen.len(), Vec::new());
        seen.retain(|n, _| names.contains(n));
        let mut new = seen.len() != before;
        for n in names {
            if let Some(h) = seen.get(&n) {
                out.push(h.clone());
                continue;
            }
            let p = format!("snaps/{n}.kopf");
            let Some(b) = repo.store.get(&p)? else { continue };
            let mut h: Head = serde_json::from_slice(&repo.crypt.open(&p, &b)?).map_err(|e| e.to_string())?;
            h.id.clone_from(&n);
            out.push(h.clone());
            seen.insert(n, h);
            new = true;
        }
        if new {
            let _ = fs::create_dir_all(file.parent().unwrap_or(&file));
            let _ = write_atomic(&file, &serde_json::to_vec(&seen).unwrap_or_default());
        }
        out.sort_by_key(|h| std::cmp::Reverse(h.at));
        Ok(out)
    }

    fn offsite_body(repo: &Repo, snap: &str) -> Result<Body, String> {
        let p = format!("snaps/{snap}.liste");
        let b = repo.store.get(&p)?.ok_or("Die Dateiliste dieses Stands fehlt.")?;
        serde_json::from_slice(&repo.crypt.open(&p, &b)?).map_err(|e| e.to_string())
    }

    /// Löscht überzählige Stände und danach Blöcke, die kein Stand mehr braucht.
    fn offsite_prune(&self, repo: &Repo, keep: usize, also: Option<&str>) -> Result<(), String> {
        let mut count: HashMap<String, usize> = HashMap::new();
        let heads = self.offsite_heads(repo)?;
        let drop: Vec<&Head> = heads
            .iter()
            .filter(|h| {
                if also.is_some() {
                    return also == Some(&h.id);
                }
                let n = count.entry(h.server_id.clone()).or_default();
                *n += 1;
                *n > keep
            })
            .collect();
        if drop.is_empty() {
            return Ok(());
        }
        self.offsite_show("Alte Stände werden aufgeräumt", None);
        // Erst alles lesen: Ist eine Liste nicht lesbar, wird nichts gelöscht.
        let mut used = HashSet::new();
        for h in heads.iter().filter(|h| !drop.iter().any(|d| d.id == h.id)) {
            used.extend(Self::offsite_body(repo, &h.id)?.files.into_iter().flat_map(|f| f.c));
        }
        for h in &drop {
            repo.store.delete(&format!("snaps/{}.kopf", h.id))?;
            repo.store.delete(&format!("snaps/{}.liste", h.id))?;
        }
        for (b, _) in repo.store.blocks()? {
            if !used.contains(&b) {
                repo.store.delete(&block_path(&b))?;
            }
        }
        Ok(())
    }

    fn offsite_backup(&self, ids: &[String]) -> Result<(), String> {
        let repo = self.offsite_ready()?;
        let own = random_hex(8);
        Self::offsite_lock(&repo, &own)?;
        let r = (|| {
            self.offsite_show("Vorhandene Sicherung wird gelesen", None);
            let blocks = |r: &Repo| -> Result<HashSet<String>, String> {
                Ok(r.store.blocks()?.into_iter().filter(|b| b.1 > 12).map(|b| b.0).collect())
            };
            let mut known = blocks(&repo)?;
            let (mut sent, mut errors) = (0, Vec::new());
            for id in ids {
                if self.offsite.stop.load(Ordering::SeqCst) {
                    return Err("Abgebrochen.".into());
                }
                if known.is_empty() {
                    known = blocks(&repo)?;
                }
                match self.offsite_one(&repo, &mut known, id) {
                    Ok(n) => sent += n,
                    Err(e) => errors.push(e),
                }
                Self::offsite_lock(&repo, &own)?;
            }
            self.offsite_save(|s| s.sent = sent);
            // Nach einem Fehler nichts löschen.
            if let Some(e) = errors.into_iter().next() {
                return Err(e);
            }
            self.offsite_prune(&repo, self.setting("offsite")["keep"].as_u64().unwrap_or(14) as usize, None)
        })();
        let _ = repo.store.delete("sperre.json");
        r
    }

    /// Stichprobe oder alles: Jeder geprüfte Block wird geholt, entschlüsselt und mit seinem Namen verglichen.
    fn offsite_check(&self, full: bool) -> Result<(), String> {
        let repo = self.offsite_ready()?;
        let have: HashSet<String> = repo.store.blocks()?.into_iter().map(|b| b.0).collect();
        let mut need = HashSet::new();
        for h in self.offsite_heads(&repo)? {
            let b = Self::offsite_body(&repo, &h.id).map_err(|e| format!("Stand von „{}“: {e}", h.name))?;
            for f in b.files {
                if let Some(c) = f.c.iter().find(|c| !have.contains(*c)) {
                    return Err(format!("In der Sicherung von „{}“ fehlen Daten ({}, Block {c}).", h.name, f.p));
                }
                need.extend(f.c);
            }
        }
        let mut need: Vec<String> = need.into_iter().collect();
        if !full {
            // Reihenfolge einer Menge ist jedes Mal anders, das genügt als Zufall.
            need.truncate(64);
        }
        let job = Job {
            app: self,
            label: "Sicherung wird geprüft".into(),
            total: AtomicU64::new(need.len() as u64),
            done: AtomicU64::new(0),
            shown: Mutex::new(0),
        };
        for c in &need {
            Self::offsite_block(&repo, c)?;
            job.step(1)?;
        }
        Ok(())
    }

    fn offsite_block(repo: &Repo, id: &str) -> Result<Vec<u8>, String> {
        let n = block_path(id);
        let b = repo.store.get(&n)?.ok_or("In der Sicherung fehlen Daten.")?;
        let plain = repo.crypt.open(&n, &b)?;
        if repo.crypt.name(&plain) == id {
            Ok(plain)
        } else {
            Err("Die Sicherung ist beschädigt.".into())
        }
    }

    // ---------- Wiederherstellen ----------

    fn offsite_fetch(&self, repo: &Repo, body: &Body, dest: &Path, label: &str) -> Result<(), String> {
        let size: u64 = body.files.iter().map(|f| f.s).sum();
        let _ = install::remove_tree(dest);
        fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        if fs4::available_space(dest).is_ok_and(|f| f < size + 512 * 1024 * 1024) {
            return Err("Für diesen Server ist auf der Festplatte nicht genug Platz frei.".into());
        }
        let job = Job {
            app: self,
            label: label.into(),
            total: AtomicU64::new(size),
            done: AtomicU64::new(0),
            shown: Mutex::new(0),
        };
        let mut last: (String, Vec<u8>) = (String::new(), vec![]);
        for f in &body.files {
            // Die Liste kommt von außen: Sie darf nicht aus dem Ordner hinausführen.
            let to = dest.join(paths::relative(&f.p)?);
            fs::create_dir_all(to.parent().unwrap_or(dest)).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(&to).map_err(|e| format!("{}: {e}", f.p))?;
            if let (Some(o), Some(c)) = (f.o, f.c.first()) {
                if last.0 != *c {
                    last = (c.clone(), Self::offsite_block(repo, c)?);
                }
                let (a, b) = (o as usize, o.saturating_add(f.s) as usize);
                out.write_all(last.1.get(a..b).ok_or("Die Sicherung ist beschädigt.")?)
                    .map_err(|e| e.to_string())?;
            } else {
                for c in &f.c {
                    out.write_all(&Self::offsite_block(repo, c)?).map_err(|e| e.to_string())?;
                }
            }
            let _ = out.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(f.m));
            job.step(f.s)?;
        }
        Ok(())
    }

    fn offsite_restore(&self, snap: &str, replace: bool) -> Result<String, String> {
        let repo = self.offsite_ready()?;
        self.offsite_show("Sicherung wird geladen", None);
        let body = Self::offsite_body(&repo, snap)?;
        let s = &self.servers;
        let label = format!("„{}“ wird wiederhergestellt", body.server.name);
        let mut rec = body.server.clone();
        if replace {
            let id = rec.id.clone();
            let _busy = s.reserve(&id).map_err(|e| e.error)?;
            let dir = s.server_dir(&id);
            let (new, old) = (dir.with_file_name(format!(".neu-{id}")), dir.with_file_name(format!(".alt-{id}")));
            let r = self.offsite_fetch(&repo, &body, &new, &label).and_then(|()| {
                self.offsite_show("Backup des jetzigen Stands", None);
                s.backup_held(&id, "vor-wiederherstellung").map_err(|e| e.error)?;
                fs::rename(&dir, &old).map_err(|e| format!("Der Server-Ordner ist noch in Benutzung: {e}"))?;
                if let Err(e) = fs::rename(&new, &dir) {
                    let _ = fs::rename(&old, &dir);
                    return Err(e.to_string());
                }
                // Was nie mitgesichert wird (Statistik, Protokolle), bleibt vom jetzigen Stand.
                let stay = |a: &Path, b: &Path| {
                    if a.exists() && !b.exists() {
                        let _ = fs::rename(a, b);
                    }
                };
                for x in EXCLUDE {
                    stay(&old.join(x), &dir.join(x));
                }
                for e in fs::read_dir(old.join(".trm")).into_iter().flatten().flatten() {
                    stay(&e.path(), &dir.join(".trm").join(e.file_name()));
                }
                let now = s.record(&id).map_err(|e| e.error)?;
                let _ = Servers::set_props_at(&dir, &Servers::port_props(&now));
                // Software und Version gehören zu den Dateien.
                s.change(&id, |r| {
                    (r.loader, r.mc_version, r.launch) = (rec.loader.clone(), rec.mc_version.clone(), rec.launch.clone());
                    for k in ["build", "javaMajor", "phpVersion"] {
                        match rec.extra.get(k) {
                            Some(v) => drop(r.extra.insert(k.into(), v.clone())),
                            None => drop(r.extra.remove(k)),
                        }
                    }
                })
                .map_err(|e| e.error)
            });
            let _ = install::remove_tree(&new);
            if r.is_ok() {
                let _ = install::remove_tree(&old);
                s.push_status(&id);
            }
            return r.map(|()| id);
        }
        let i = info::get(&rec.loader).ok_or("Unbekannte Server-Software.")?;
        let taken = s.record(&rec.id).is_ok() || s.server_dir(&rec.id).exists();
        let e = |e: ApiError| e.error;
        let port = s.claim_port(rec.port, i.bedrock).map_err(e)?;
        let bport = bedrock_port(&rec).map(|b| s.claim_port(b, true)).transpose().map_err(e)?;
        let (port, bport) = (port.port(), bport.as_ref().map(Claim::port));
        let (nid, _claim) = s.claim_id(&rec.name);
        if taken {
            rec.id = nid;
            rec.name = format!("{} (Sicherung)", rec.name.chars().take(20).collect::<String>().trim_end());
            rec.autostart = false;
        }
        let _new = s.hold(&rec.id);
        rec.port = port;
        if let Some(b) = bport {
            rec.extra.insert("bedrockPort".into(), b.into());
        }
        // Der Backup-Ordner des alten PCs gilt hier nicht.
        let foreign = rec
            .extra
            .get("backup")
            .and_then(|b| b["dir"].as_str())
            .is_some_and(|d| !d.is_empty() && !Path::new(d).is_dir());
        if foreign {
            if let Some(b) = rec.extra.get_mut("backup").and_then(Value::as_object_mut) {
                b.remove("dir");
            }
        }
        let dir = s.server_dir(&rec.id);
        let id = rec.id.clone();
        let r = self.offsite_fetch(&repo, &body, &dir, &label).and_then(|()| {
            if !i.proxy {
                Servers::set_props_at(&dir, &Servers::port_props(&rec)).map_err(e)?;
            }
            s.add_record(rec).map(drop).map_err(e)
        });
        if r.is_err() {
            let _ = install::remove_tree(&dir);
        } else {
            s.push_status(&id);
        }
        r.map(|()| id)
    }

    // ---------- Ablauf ----------

    /// Führt eine Arbeit im Hintergrund aus. Es läuft immer nur eine.
    fn offsite_spawn(&self, work: impl FnOnce(&App) -> Result<Value, String> + Send + 'static) -> Result<Value, ApiError> {
        let Some(me) = self.me.upgrade() else {
            return Err(internal("Die App wird beendet."));
        };
        if self.offsite.busy.swap(true, Ordering::SeqCst) {
            return Err(err(ErrorCode::Conflict, "Das zweite Backup-Ziel ist gerade beschäftigt."));
        }
        self.offsite.stop.store(false, Ordering::SeqCst);
        self.offsite_show("Verbindung wird hergestellt", None);
        self.servers.o.rt.spawn_blocking(move || {
            let r = work(&me);
            *lock(&me.offsite.job) = None;
            me.offsite.busy.store(false, Ordering::SeqCst);
            let done = match r {
                Ok(v) => json!({ "ok": true, "result": v }),
                Err(e) => json!({ "ok": false, "error": e }),
            };
            me.servers.emit("offsite.done", done);
            me.servers.emit("offsite.state", me.offsite_state());
        });
        Ok(self.offsite_state())
    }

    fn offsite_run(&self, only: Option<String>, planned: bool) -> Result<Value, ApiError> {
        let skip = self.setting("offsite")["skip"].clone();
        let skip: Vec<&str> = skip.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let ids: Vec<String> = match only {
            Some(id) => vec![self.servers.record(&id)?.id],
            None => lock(&self.servers.file)
                .servers
                .iter()
                .filter(|r| !skip.contains(&r.id.as_str()) && !r.extra.contains_key("testOf"))
                .map(|r| r.id.clone())
                .collect(),
        };
        if ids.is_empty() {
            return Err(bad("Es gibt keinen Server zum Sichern."));
        }
        self.offsite_spawn(move |me| {
            me.offsite_save(|s| s.last_try = now_ms());
            let r = me.offsite_backup(&ids);
            let stopped = me.offsite.stop.load(Ordering::SeqCst);
            me.offsite_save(|s| {
                s.error = r.as_ref().err().filter(|_| !stopped).cloned();
                if r.is_ok() {
                    s.last_ok = now_ms();
                }
            });
            if let Err(e) = r {
                if !stopped {
                    me.offsite_failed(&format!("Das zweite Backup ist fehlgeschlagen: {e}"));
                }
                return Err(e);
            }
            if planned && now_ms().saturating_sub(me.offsite_saved().checked) > CHECK_EVERY_MS {
                me.offsite_checked(false)?;
            }
            Ok(json!({ "servers": ids.len() }))
        })
    }

    fn offsite_checked(&self, full: bool) -> Result<(), String> {
        let r = self.offsite_check(full);
        if self.offsite.stop.load(Ordering::SeqCst) {
            return r;
        }
        self.offsite_save(|s| (s.checked, s.check_error) = (now_ms(), r.as_ref().err().cloned()));
        if let Err(e) = &r {
            self.offsite_failed(&format!("Die Sicherung lässt sich nicht vollständig wiederherstellen: {e}"));
        }
        r
    }

    fn offsite_failed(&self, text: &str) {
        self.warn(text);
        self.phone(Kind::Backup, "Zweites Backup-Ziel", text);
        if self.setting("notifications")["desktop"] == true {
            self.host.notify("TRM-Craft", text);
        }
    }

    /// Alle 20 Sekunden: Ist eine Sicherung fällig? Nach einem Fehler frühestens in einer Stunde wieder.
    pub(crate) fn offsite_tick(&self, now: DateTime<Local>) {
        let set = self.setting("offsite");
        let weekly = set["schedule"] == "weekly";
        if set["kind"] == "none" || !weekly && set["schedule"] != "daily" || self.offsite.busy.load(Ordering::SeqCst) {
            return;
        }
        let s = self.offsite_saved();
        if s.repo.is_none() || s.target != Self::offsite_target(&set) || now_ms().saturating_sub(s.last_try) < 3_600_000 {
            return;
        }
        if due(now, set["time"].as_str().unwrap_or("03:30"), weekly, s.last_ok) {
            let _ = self.offsite_run(None, true);
        }
    }

    pub(crate) fn offsite_stop(&self) {
        self.offsite.stop.store(true, Ordering::SeqCst);
    }

    /// Wurde die App mitten im Tausch beendet, liegt der alte Server noch daneben.
    pub(crate) fn offsite_recover(&self) {
        let ids: Vec<String> = lock(&self.servers.file).servers.iter().map(|r| r.id.clone()).collect();
        for id in ids {
            let dir = self.servers.server_dir(&id);
            let (new, old) = (dir.with_file_name(format!(".neu-{id}")), dir.with_file_name(format!(".alt-{id}")));
            if old.is_dir() && !dir.exists() {
                let _ = fs::rename(&old, &dir);
            }
            let _ = install::remove_tree(&new);
            let _ = install::remove_tree(&old);
            let _ = install::remove_tree(&self.offsite_dir().join(format!("stage-{id}")));
        }
    }

    pub(crate) fn offsite_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let snap = a.as_str().or(a["snapshot"].as_str()).unwrap_or("").to_string();
        let heads = || {
            self.offsite_ready()
                .and_then(|r| self.offsite_heads(&r))
                .map_err(|e| err(ErrorCode::Conflict, e))
        };
        let known = |s: &str| -> Result<Head, ApiError> {
            let h = heads()?.into_iter().find(|h| h.id == s);
            h.ok_or_else(|| err(ErrorCode::NotFound, "Diesen Stand gibt es nicht mehr."))
        };
        Some(match c.strip_prefix("offsite.")? {
            "state" => Ok(self.offsite_state()),
            "connect" => self.offsite_connect(a),
            "key" => self.vault.look(KEY).map(|k| json!(k)).map_err(internal),
            "list" => heads().map(|h| json!(h)),
            "run" => self.offsite_run(a.as_str().or(a["serverId"].as_str()).map(str::to_string), false),
            "cancel" => {
                self.offsite_stop();
                Ok(Value::Null)
            }
            "check" => {
                let full = a["full"] == true;
                self.offsite_spawn(move |me| me.offsite_checked(full).map(|()| json!({ "checked": true })))
            }
            "restore" => (|| {
                let h = known(&snap)?;
                let replace = a["mode"] == "replace";
                if replace {
                    self.servers.record(&h.server_id)?;
                    if !matches!(self.servers.status_of(&h.server_id), Status::Stopped | Status::Crashed) {
                        return Err(err(ErrorCode::Conflict, "Stoppe den Server zuerst."));
                    }
                }
                self.offsite_spawn(move |me| me.offsite_restore(&snap, replace).map(|id| json!({ "serverId": id })))
            })(),
            "delete" => (|| {
                known(&snap)?;
                self.offsite_spawn(move |me| {
                    let repo = me.offsite_ready()?;
                    let own = random_hex(8);
                    Self::offsite_lock(&repo, &own)?;
                    let r = me.offsite_prune(&repo, usize::MAX, Some(&snap));
                    let _ = repo.store.delete("sperre.json");
                    r.map(|()| Value::Null)
                })
            })(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use std::sync::Arc;

    fn wait(a: &App) {
        for _ in 0..400 {
            if !a.offsite.busy.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("dauert zu lange");
    }

    fn app(d: &Path, rt: &tokio::runtime::Runtime, set: Value) -> Arc<App> {
        let a = crate::tests::app_with(d, rt, MockHttp::default());
        a.handle("settings.update", json!({ "offsite": set })).unwrap();
        a
    }

    fn round(set: &Value, secret: bool) {
        let (d, d2, rt) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tokio::runtime::Runtime::new().unwrap(),
        );
        let a = app(d.path(), &rt, set.clone());
        if secret {
            a.handle("secrets.set", json!({ "name": "offsite-access", "value": "geheim" }))
                .unwrap();
        }
        let rec = json!({ "id": "a1", "name": "Überleben", "loader": "paper", "mcVersion": "1.21.4", "port": 25601, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        let dir = a.servers.server_dir("a1");
        fs::create_dir_all(dir.join("world/region")).unwrap();
        let mut x = 88_172_645_463_325_252u64;
        let mut big: Vec<u8> = std::iter::repeat_with(|| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .take(2_600_000)
        .collect();
        fs::write(dir.join("world/region/r.0.0.mca"), &big).unwrap();
        for i in 0..200 {
            fs::write(dir.join(format!("world/{i}.json")), format!("Datei {i}")).unwrap();
        }
        fs::write(dir.join("server.properties"), "server-port=25601\nmotd=eins\n").unwrap();
        fs::write(dir.join("leer.txt"), "").unwrap();
        fs::create_dir_all(dir.join("logs")).unwrap();
        fs::write(dir.join("logs/latest.log"), "x").unwrap();

        let run = |a: &App| {
            a.handle("offsite.run", Value::Null).unwrap();
            wait(a);
            let s = a.offsite_saved();
            assert_eq!(s.error, None);
            s.sent
        };
        assert!(a.handle("offsite.list", Value::Null).is_err());
        let v = a.handle("offsite.connect", json!({})).unwrap();
        let key = v["newKey"].as_str().unwrap().to_string();
        let first = run(&a);
        assert!(first > 2_000_000, "{first}");
        assert_eq!(run(&a), 0, "nichts Neues, nichts zu übertragen");
        big[5] ^= 1;
        fs::write(dir.join("world/region/r.0.0.mca"), &big).unwrap();
        fs::write(dir.join("world/7.json"), "neu!").unwrap();
        let second = run(&a);
        assert!(second > 900_000 && second < 1_200_000, "nur der geänderte Block: {second}");
        let list = a.handle("offsite.list", Value::Null).unwrap();
        assert_eq!(
            (list.as_array().unwrap().len(), list[0]["name"].as_str(), list[0]["files"].as_u64()),
            (3, Some("Überleben"), Some(203))
        );

        // Zu ersetzen: ein älterer Stand über den jetzigen.
        a.handle("offsite.restore", json!({ "snapshot": list[2]["id"], "mode": "replace" }))
            .unwrap();
        wait(&a);
        assert_eq!(fs::read_to_string(dir.join("world/7.json")).unwrap(), "Datei 7");
        assert!(dir.join("logs/latest.log").is_file(), "Protokolle bleiben");
        assert!(a.handle("backups.list", json!("a1")).unwrap()[0]["file"]
            .as_str()
            .unwrap()
            .contains("vor-wiederherstellung"));

        // Neuer PC: Nur Ziel und Schlüssel sind bekannt.
        let b = app(d2.path(), &rt, set.clone());
        if secret {
            b.handle("secrets.set", json!({ "name": "offsite-access", "value": "geheim" }))
                .unwrap();
        }
        assert_eq!(b.handle("offsite.connect", json!({})).unwrap()["needKey"], true);
        assert!(b.handle("offsite.connect", json!({ "key": new_key().unwrap() })).is_err());
        b.handle("offsite.connect", json!({ "key": key.to_lowercase() })).unwrap();
        b.handle("offsite.restore", json!({ "snapshot": list[0]["id"] })).unwrap();
        wait(&b);
        let there = b.servers.server_dir("a1");
        assert_eq!(fs::read(there.join("world/region/r.0.0.mca")).unwrap(), big);
        assert_eq!(fs::read_to_string(there.join("world/7.json")).unwrap(), "neu!");
        assert!(there.join("leer.txt").is_file());
        assert_eq!(b.servers.record("a1").unwrap().name, "Überleben");

        a.handle("offsite.check", json!({ "full": true })).unwrap();
        wait(&a);
        let s = a.offsite_saved();
        assert!(s.checked > 0 && s.check_error.is_none(), "{:?}", s.check_error);
        // Aufräumen lässt die übrigen Stände heil.
        a.handle("settings.update", json!({ "offsite": { "keep": 1 } })).unwrap();
        run(&a);
        assert_eq!(a.handle("offsite.list", Value::Null).unwrap().as_array().unwrap().len(), 1);
        a.handle("offsite.check", json!({ "full": true })).unwrap();
        wait(&a);
        assert_eq!(a.offsite_saved().check_error, None);
    }

    #[test]
    fn folder_from_backup_to_new_pc() {
        let t = tempfile::tempdir().unwrap();
        round(&json!({ "kind": "folder", "path": t.path() }), false);
        // Beschädigte Daten fallen auf.
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let a = app(d.path(), &rt, json!({ "kind": "folder", "path": t.path() }));
        assert_eq!(a.handle("offsite.connect", json!({})).unwrap()["needKey"], true);
        let gone = t.path().join("weg");
        a.handle("settings.update", json!({ "offsite": { "path": gone } })).unwrap();
        assert!(a.handle("offsite.connect", json!({})).unwrap_err().error.contains("angeschlossen"));
        assert!(!gone.exists(), "nie selbst anlegen");
    }

    #[test]
    fn webdav_and_s3_round_trip() {
        let (url, files) = crate::offsite_store::tests::serve();
        round(&json!({ "kind": "webdav", "url": url, "user": "max" }), true);
        assert!(files.lock().unwrap().iter().all(|(_, v)| !v
            .windows(9)
            .any(|w| w == b"Datei 100" || w == "Überleben".as_bytes().get(..9).unwrap())));
        round(
            &json!({ "kind": "s3", "url": url, "user": "k", "bucket": "b", "region": "r" }),
            true,
        );
    }

    /// Gegen einen echten Speicher: `TRM_OFFSITE='{"kind":"s3",…}'`, Passwort „geheim“.
    #[test]
    #[ignore = "braucht einen laufenden S3- oder WebDAV-Server"]
    fn against_a_real_store() {
        let set = std::env::var("TRM_OFFSITE").unwrap();
        round(&serde_json::from_str(&set).unwrap(), true);
    }

    /// Zwischen Auflisten und Kopieren darf eine große Datei klein oder leer werden, ohne aus der Sicherung zu fallen.
    #[test]
    fn a_shrinking_file_stays_in_the_backup() {
        let (t, d, rt) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tokio::runtime::Runtime::new().unwrap(),
        );
        let a = app(d.path(), &rt, json!({ "kind": "folder", "path": t.path() }));
        a.handle("offsite.connect", json!({})).unwrap();
        let repo = a.offsite_ready().unwrap();
        fs::write(d.path().join("klein"), "rest").unwrap();
        fs::write(d.path().join("leer"), "").unwrap();
        let all: Vec<Item> = [("klein", 4), ("leer", 0)]
            .iter()
            .map(|(p, s)| serde_json::from_value(json!({ "p": p, "s": s, "m": 1, "c": [] })).unwrap())
            .collect();
        let (files, _) = a
            .offsite_upload(&repo, &mut HashSet::new(), "x", d.path(), all, &[], &HashSet::new())
            .unwrap();
        let body: Vec<Vec<u8>> = files.iter().map(|f| App::offsite_block(&repo, &f.c[0]).unwrap()).collect();
        assert_eq!(body, [b"rest".to_vec(), vec![]]);
    }

    #[test]
    fn broken_data_is_noticed() {
        let (t, d, rt) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tokio::runtime::Runtime::new().unwrap(),
        );
        let a = app(d.path(), &rt, json!({ "kind": "folder", "path": t.path() }));
        let rec = json!({ "id": "a1", "name": "a1", "loader": "paper", "mcVersion": "1.21.4", "port": 25602, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
        a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();
        fs::create_dir_all(a.servers.server_dir("a1")).unwrap();
        fs::write(a.servers.server_dir("a1").join("x"), "hallo").unwrap();
        a.handle("offsite.connect", json!({})).unwrap();
        a.handle("offsite.run", json!("a1")).unwrap();
        wait(&a);
        let f = fs::read_dir(t.path().join(crate::offsite_store::ROOT).join("data"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let f = fs::read_dir(f).unwrap().next().unwrap().unwrap().path();
        fs::write(&f, [0u8; 40]).unwrap();
        a.handle("offsite.check", json!({})).unwrap();
        wait(&a);
        assert!(a.offsite_saved().check_error.unwrap().contains("beschädigt"));
        fs::remove_dir_all(t.path().join(crate::offsite_store::ROOT)).unwrap();
        a.handle("offsite.run", Value::Null).unwrap();
        wait(&a);
        assert!(
            a.offsite_saved().error.unwrap().contains("richtige Laufwerk"),
            "leerer Einhängepunkt wird nicht neu eingerichtet"
        );
    }

    #[test]
    fn knows_when_a_backup_is_due() {
        let t = |s: &str| {
            Local
                .from_local_datetime(&chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap())
                .unwrap()
        };
        let ms = |s: &str| t(s).timestamp_millis() as u64;
        assert!(due(t("2026-05-02 03:31"), "03:30", false, ms("2026-05-01 03:31")));
        assert!(!due(t("2026-05-02 03:29"), "03:30", false, ms("2026-05-01 03:31")));
        assert!(
            due(t("2026-05-02 18:00"), "03:30", false, ms("2026-05-01 03:31")),
            "PC war nachts aus"
        );
        assert!(!due(t("2026-05-05 18:00"), "03:30", true, ms("2026-05-01 03:31")));
        assert!(due(t("2026-05-08 18:00"), "03:30", true, ms("2026-05-01 03:31")));
    }
}
