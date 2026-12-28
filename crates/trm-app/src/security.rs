//! Sicherheitscheck für Mods und Plugins: Herkunft (Modrinth, CurseForge), Spuren im Inhalt, Quarantäne.
//! Regeln und Dateiformate sind dieselben wie in der Electron-Version (`packages/servers/security/rules.json`, `.trm/security.json`).

use crate::files::write_atomic;
use crate::http::Http;
use crate::modsources as src;
use crate::servers::{bad, err, internal, lock, now_ms};
use crate::App;
use aho_corasick::AhoCorasick;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use trm_loaders::info;
use trm_platform::Os;
use trm_remote::protocol::{ApiError, ErrorCode};

const BUILTIN: &str = include_str!("../../../packages/servers/security/rules.json");
pub const RULES_URL: &str = "https://raw.githubusercontent.com/derdasmax/TRM-Craft/main/packages/servers/security/rules.json";
const MAX_ENTRY: u64 = 4 * 1024 * 1024;
const MAX_TOTAL: usize = 60 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rule {
    id: String,
    title: String,
    detail: String,
    weight: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    critical: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    vuln: bool,
    any_of: Vec<String>,
    all_of: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    regex: Option<String>,
    entry_names: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    version: String,
    date: String,
    rules: Vec<Rule>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Finding {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub weight: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub critical: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vuln: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Verdict {
    pub file: String,
    pub sha1: String,
    pub verdict: String,
    pub origin: Origin,
    pub findings: Vec<Finding>,
    pub summary: String,
    pub scanned_at: u64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quarantined: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allowed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defender: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    allowed: Vec<String>,
    verdicts: Vec<Verdict>,
}

/// Vergleicht Versionen wie `2.14.1` Zahl für Zahl.
pub(crate) fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    let n = |s: &str| -> Vec<u64> {
        let mut v: Vec<u64> = s.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        while v.last() == Some(&0) {
            v.pop();
        }
        v
    };
    n(a).cmp(&n(b))
}

impl Rules {
    pub fn builtin() -> Rules {
        serde_json::from_str(BUILTIN).unwrap_or_default()
    }

    /// Nur vollständige Regelsätze mit übersetzbaren Mustern; `regex` rechnet garantiert nie endlos.
    fn parse(text: &str) -> Option<Rules> {
        let r: Rules = serde_json::from_str(text).ok()?;
        let good = |x: &Rule| {
            let words = || x.any_of.iter().chain(x.all_of.iter().flatten());
            !x.id.is_empty()
                && !x.title.is_empty()
                && words().all(|w| !w.is_empty())
                && x.regex
                    .as_ref()
                    .is_none_or(|p| p.len() < 600 && regex::bytes::Regex::new(p).is_ok())
        };
        (!r.version.is_empty() && r.rules.len() >= 5 && r.rules.iter().all(good)).then_some(r)
    }

    /// Die gespeicherte Fassung, wenn sie neuer ist als die eingebaute.
    pub fn load(file: &Path) -> Rules {
        let own = Rules::builtin();
        fs::read_to_string(file)
            .ok()
            .and_then(|t| Rules::parse(&t))
            .filter(|r| cmp_version(&r.version, &own.version).is_gt())
            .unwrap_or(own)
    }

    fn info(&self) -> Value {
        let source = if self.version == Rules::builtin().version {
            "eingebaut"
        } else {
            "aktualisiert"
        };
        json!({ "version": self.version, "date": self.date, "count": self.rules.len(), "source": source })
    }
}

/// Lesbarer Inhalt einer JAR.
#[derive(Default)]
struct Content {
    names: Vec<String>,
    chunks: Vec<Vec<u8>>,
    log4j: Option<String>,
}

fn read_jar(path: &Path) -> Result<Content, String> {
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut c = Content::default();
    let mut total = 0;
    for i in 0..z.len() {
        let Ok(e) = z.by_index(i) else { continue };
        // Unlesbare Namen nicht überspringen: Sonst ließe sich eine Datei so vor der Prüfung verstecken.
        let name = String::from_utf8_lossy(e.name_raw()).into_owned();
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let readable = [
            "class",
            "json",
            "properties",
            "yml",
            "yaml",
            "txt",
            "xml",
            "toml",
            "mf",
            "js",
            "bat",
            "cmd",
            "sh",
        ]
        .contains(&ext.as_str());
        c.names.push(name);
        if !readable || total > MAX_TOTAL {
            continue;
        }
        let mut b = Vec::new();
        // Die Größenangabe im Archiv kann gelogen sein, deshalb wird beim Lesen begrenzt.
        if e.take(MAX_ENTRY).read_to_end(&mut b).is_err() {
            continue;
        }
        total += b.len();
        if c.names.last().is_some_and(|n| n.ends_with("log4j-core/pom.properties")) {
            c.log4j = String::from_utf8_lossy(&b)
                .lines()
                .find_map(|l| l.strip_prefix("version=").map(|v| v.trim().to_string()));
        }
        c.chunks.push(b);
    }
    Ok(c)
}

fn apply(c: &Content, rules: &[Rule]) -> Vec<Finding> {
    let words: Vec<&str> = {
        let all = rules.iter().flat_map(|r| r.any_of.iter().chain(r.all_of.iter().flatten()));
        all.map(String::as_str).collect::<HashSet<_>>().into_iter().collect()
    };
    let mut found: HashSet<&str> = HashSet::new();
    if let Ok(ac) = AhoCorasick::new(&words) {
        for t in c.chunks.iter().map(Vec::as_slice).chain(c.names.iter().map(String::as_bytes)) {
            found.extend(ac.find_overlapping_iter(t).map(|m| words[m.pattern().as_usize()]));
        }
    }
    let has = |w: &String| found.contains(w.as_str());
    let mut out: Vec<Finding> = rules
        .iter()
        .filter(|r| {
            let regex = || {
                let rx = r.regex.as_ref().and_then(|p| regex::bytes::Regex::new(p).ok());
                rx.is_some_and(|x| c.chunks.iter().any(|t| x.is_match(t)))
            };
            let old_log4j = || {
                let v = c.log4j.as_deref().unwrap_or("0");
                cmp_version(v, "2.14.1").is_le() && cmp_version(v, "2.0").is_ge()
            };
            r.any_of.iter().any(has)
                || (!r.all_of.is_empty() && r.all_of.iter().all(|g| g.iter().any(has)))
                || c.names
                    .iter()
                    .any(|n| r.entry_names.iter().any(|x| n.to_ascii_lowercase().ends_with(x)))
                || regex()
                || (r.vuln && r.id == "log4j" && old_log4j())
        })
        .map(|r| Finding {
            id: r.id.clone(),
            title: r.title.clone(),
            detail: r.detail.clone(),
            weight: r.weight,
            critical: r.critical,
            vuln: r.vuln,
        })
        .collect();
    let classes: Vec<&str> = c.names.iter().filter_map(|n| n.strip_suffix(".class")).collect();
    let short = classes
        .iter()
        .filter(|n| n.rsplit('/').next().is_some_and(|b| (1..=2).contains(&b.len())))
        .count();
    if classes.len() > 30 && short * 10 > classes.len() * 7 {
        out.push(Finding {
            id: "obfuscated".into(),
            title: "Stark verschleierter Code".into(),
            detail: "Fast alle Klassen haben Ein-Buchstaben-Namen. Das nutzen auch harmlose Programme, um Platz zu sparen, es erschwert aber die Prüfung.".into(),
            weight: 2,
            ..Finding::default()
        });
    }
    out
}

/// Ampel. Bekannte Herkunft mildert schwache Funde, aber nie eine kritische Spur.
fn decide(f: &[Finding], o: &Origin) -> (&'static str, String) {
    let score: u32 = f.iter().filter(|x| !x.vuln).map(|x| x.weight).sum();
    let mut top: Option<&Finding> = None;
    for x in f {
        if top.is_none_or(|t| x.weight > t.weight) {
            top = Some(x);
        }
    }
    let text = |x: &Finding| format!("{}. {}", x.title, x.detail);
    if let Some(c) = f.iter().find(|x| x.critical) {
        return ("red", format!("Gefährlich: {}", text(c)));
    }
    if let Some(t) = top.filter(|_| score >= 8) {
        return ("red", format!("Verdächtig: {}", text(t)));
    }
    if let Some(v) = f.iter().find(|x| x.vuln) {
        return ("yellow", text(v));
    }
    if o.kind != "unbekannt" {
        let who = if o.kind == "modrinth" { "Modrinth" } else { "CurseForge" };
        let v = o.version.as_ref().map(|v| format!(", Version {v}")).unwrap_or_default();
        return ("green", format!("Bekannt ({who}{v}) und unauffällig."));
    }
    if let Some(t) = top.filter(|_| score >= 3) {
        return ("yellow", format!("Unbekannte Herkunft und auffällig: {}", text(t)));
    }
    (
        "yellow",
        "Unbekannte Herkunft: Die Datei ist weder bei Modrinth noch bei CurseForge bekannt. Im Inhalt wurde nichts Auffälliges gefunden."
            .into(),
    )
}

/// Fingerabdruck von CurseForge: MurmurHash2 (Startwert 1) über die Datei ohne Leerraum.
pub fn curse_fingerprint(data: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let d: Vec<u8> = data.iter().copied().filter(|b| ![9, 10, 13, 32].contains(b)).collect();
    let mut h = 1u32 ^ (d.len() as u32);
    let (words, rest) = d.as_chunks::<4>();
    for c in words {
        let mut k = u32::from_le_bytes(*c).wrapping_mul(M);
        k = (k ^ (k >> 24)).wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    if !rest.is_empty() {
        for (i, b) in rest.iter().enumerate() {
            h ^= u32::from(*b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h = (h ^ (h >> 13)).wrapping_mul(M);
    h ^ (h >> 15)
}

fn origins(http: &dyn Http, key: Option<&str>, files: &[(String, u32)]) -> HashMap<String, Origin> {
    let sums: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let mut out = HashMap::new();
    // Ohne Internet bleibt die Herkunft eben „unbekannt“.
    if let Ok(Value::Object(m)) = src::modrinth_known(http, &sums) {
        for (sum, v) in m {
            let s = |k: &str| v[k].as_str().map(str::to_string);
            let o = Origin {
                kind: "modrinth".into(),
                project_id: s("project_id"),
                version: s("version_number"),
            };
            out.insert(sum, o);
        }
    }
    let rest: HashMap<u32, &String> = files.iter().filter(|f| !out.contains_key(&f.0)).map(|f| (f.1, &f.0)).collect();
    if let Some(k) = key.filter(|_| !rest.is_empty()) {
        let prints: Vec<u32> = rest.keys().copied().collect();
        for (p, project, version) in src::curse_known(http, k, &prints).unwrap_or_default() {
            if let Some(sum) = rest.get(&p) {
                let o = Origin {
                    kind: "curseforge".into(),
                    project_id: Some(project),
                    version: Some(version),
                };
                out.insert((*sum).clone(), o);
            }
        }
    }
    out
}

/// Zusätzliche Prüfung durch ClamAV, falls installiert: zuerst über den laufenden Dienst, sonst als einzelner Aufruf.
fn clamav(file: &Path) -> &'static str {
    for (tool, args) in [("clamdscan", vec!["--fdpass", "--no-summary"]), ("clamscan", vec!["--no-summary"])] {
        let mut c = trm_platform::quiet_command(tool);
        c.args(args).arg(file);
        match trm_platform::output_within(c, std::time::Duration::from_secs(120)).map(|o| o.status.code()) {
            Ok(Some(0)) => return "sauber",
            Ok(Some(1)) => return "bedroht",
            _ => {}
        }
    }
    "nicht verfügbar"
}

/// Zusätzliche Prüfung durch Windows Defender, unter Linux durch ClamAV.
fn defender(file: &Path, os: Os) -> &'static str {
    if os != Os::Windows {
        return clamav(file);
    }
    let var = |k: &str, d: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| d.into()));
    let mut exes = vec![var("ProgramFiles", "C:\\Program Files").join("Windows Defender\\MpCmdRun.exe")];
    if let Ok(rd) = fs::read_dir(var("ProgramData", "C:\\ProgramData").join("Microsoft\\Windows Defender\\Platform")) {
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("MpCmdRun.exe")).collect();
        v.sort();
        exes.extend(v.into_iter().rev());
    }
    let Some(exe) = exes.into_iter().find(|p| p.is_file()) else {
        return "nicht verfügbar";
    };
    let mut c = trm_platform::quiet_command(&exe);
    c.args(["-Scan", "-ScanType", "3", "-File"]).arg(file).arg("-DisableRemediation");
    match trm_platform::output_within(c, std::time::Duration::from_secs(120)).map(|o| o.status.code()) {
        Ok(Some(0)) => "sauber",
        Ok(Some(2)) => "bedroht",
        _ => "nicht verfügbar",
    }
}

/// Prüft Dateien (volle Pfade) und liefert je Datei ein Urteil, in derselben Reihenfolge.
pub fn check(
    http: &dyn Http,
    key: Option<&str>,
    rules: &Rules,
    files: &[PathBuf],
    allowed: &[String],
    scan_os: Option<Os>,
) -> Vec<Verdict> {
    let sums: Vec<(String, u32)> = files
        .iter()
        .map(|p| {
            let b = fs::read(p).unwrap_or_default();
            (hex::encode(Sha1::digest(&b)), curse_fingerprint(&b))
        })
        .collect();
    let known = origins(http, key, &sums);
    files
        .iter()
        .zip(&sums)
        .map(|(p, (sum, _))| {
            let origin = known.get(sum).cloned().unwrap_or(Origin {
                kind: "unbekannt".into(),
                ..Origin::default()
            });
            let (findings, (verdict, summary)) = match read_jar(p) {
                Ok(c) => {
                    let f = apply(&c, &rules.rules);
                    let d = decide(&f, &origin);
                    (f, d)
                }
                Err(_) => {
                    let t = "Die Datei ist keine gültige JAR/ZIP-Datei oder beschädigt. Der Server kann sie nicht laden. Lade sie neu herunter.";
                    let f = Finding {
                        id: "corrupt".into(),
                        title: "Beschädigte oder keine JAR-Datei".into(),
                        detail: t.into(),
                        weight: 5,
                        ..Finding::default()
                    };
                    (vec![f], ("yellow", t.to_string()))
                }
            };
            let ok = allowed.contains(sum);
            let mut v = Verdict {
                file: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                sha1: sum.clone(),
                verdict: verdict.into(),
                origin,
                findings,
                summary,
                scanned_at: now_ms(),
                allowed: ok,
                ..Verdict::default()
            };
            if ok && verdict == "red" {
                v.verdict = "yellow".into();
                v.summary = format!("Von dir freigegeben. {}", v.summary);
            }
            if let Some(os) = scan_os {
                let d = defender(p, os);
                if d == "bedroht" && !ok {
                    v.verdict = "red".into();
                    v.summary = format!(
                        "{} meldet eine Bedrohung. {}",
                        if os == Os::Windows { "Windows Defender" } else { "ClamAV" },
                        v.summary
                    );
                }
                v.defender = Some(d.into());
            }
            v
        })
        .collect()
}

fn files_in(dir: &Path) -> Vec<String> {
    let rd = fs::read_dir(dir).into_iter().flatten().flatten();
    rd.filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

impl App {
    fn security_file(&self, id: &str) -> PathBuf {
        self.servers.server_dir(id).join(".trm/security.json")
    }
    fn quarantine(&self, id: &str) -> PathBuf {
        self.servers.server_dir(id).join(".trm/quarantine")
    }
    fn security_load(&self, id: &str) -> Saved {
        let t = fs::read_to_string(self.security_file(id)).unwrap_or_default();
        serde_json::from_str(&t).unwrap_or_default()
    }
    fn security_save(&self, id: &str, s: &Saved) -> Result<(), ApiError> {
        let f = self.security_file(id);
        if let Some(d) = f.parent() {
            fs::create_dir_all(d).map_err(internal)?;
        }
        write_atomic(&f, json!(s).to_string().as_bytes()).map_err(internal)
    }
    fn jars(&self, id: &str) -> Vec<PathBuf> {
        ["mods", "plugins"]
            .iter()
            .map(|d| self.servers.server_dir(id).join(d))
            .flat_map(|d| files_in(&d).into_iter().map(move |f| d.join(f)))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")))
            .collect()
    }

    pub(crate) fn security_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("security.")?;
        let id = a["serverId"].as_str().unwrap_or("");
        Some(match what {
            "rules" => Ok(lock(&self.rules).info()),
            "rules.update" => self.rules_update(),
            "scan" | "list" | "release" => self.servers.record(id).and_then(|_| match what {
                "scan" => self.scan(id, None).map(|v| json!(v)),
                "list" => Ok(json!(self.verdicts(id))),
                _ => self.release(id, a["file"].as_str().unwrap_or("")),
            }),
            _ => return None,
        })
    }

    /// Gespeicherte Urteile plus alles, was in der Quarantäne liegt.
    pub(crate) fn verdicts(&self, id: &str) -> Vec<Verdict> {
        let q = files_in(&self.quarantine(id));
        let mut out = self.security_load(id).verdicts;
        out.retain(|v| !q.contains(&v.file) || v.quarantined);
        for v in &mut out {
            v.quarantined = q.contains(&v.file);
        }
        for f in q {
            if !out.iter().any(|v| v.file == f) {
                out.push(Verdict {
                    file: f,
                    verdict: "red".into(),
                    origin: Origin {
                        kind: "unbekannt".into(),
                        ..Origin::default()
                    },
                    summary: "In der Quarantäne.".into(),
                    quarantined: true,
                    ..Verdict::default()
                });
            }
        }
        out
    }

    /// Prüft alle Mods und Plugins (oder nur `only`). Rote Dateien kommen in die Quarantäne, wenn das eingeschaltet ist.
    pub(crate) fn scan(&self, id: &str, only: Option<&[PathBuf]>) -> Result<Vec<Verdict>, ApiError> {
        let _one = lock(&self.scan_lock);
        let mut saved = self.security_load(id);
        let files = only.map_or_else(|| self.jars(id), <[_]>::to_vec);
        let cfg = self.setting("security");
        let rules = lock(&self.rules).clone();
        let key = self.vault.get("curseforge");
        let os = (cfg["defender"] == true).then_some(self.dirs.os);
        let mut fresh = if files.is_empty() {
            vec![]
        } else {
            check(self.servers.o.http.as_ref(), key.as_deref(), &rules, &files, &saved.allowed, os)
        };
        // Während der Prüfung kann der Server gelöscht worden sein; dann nichts mehr anlegen.
        self.servers.record(id)?;
        if cfg["autoQuarantine"] == true {
            for (v, path) in fresh.iter_mut().zip(&files).filter(|(v, _)| v.verdict == "red") {
                let to = self.quarantine(id);
                if fs::create_dir_all(&to).and_then(|()| fs::rename(path, to.join(&v.file))).is_err() {
                    continue;
                }
                v.quarantined = true;
                self.feed_problems(
                    id,
                    &format!(
                        "[TRM-Craft] Sicherheit: „{}“ ist gefährlich und wurde in die Quarantäne verschoben.",
                        v.file
                    ),
                );
                self.host.notify(
                    "Gefährliche Datei gefunden",
                    &format!("„{}“ wurde in die Quarantäne verschoben und wird nicht geladen.", v.file),
                );
            }
        }
        let new = |o: &Verdict| fresh.iter().any(|v| v.file == o.file);
        saved.verdicts.retain(|o| !new(o) && (only.is_some() || o.quarantined));
        saved.verdicts.append(&mut fresh);
        self.security_save(id, &saved)?;
        Ok(self.verdicts(id))
    }

    /// Prüft im Hintergrund, z. B. nach einer Installation.
    pub(crate) fn scan_later(&self, id: &str) {
        let (me, id) = (self.me.clone(), id.to_string());
        self.servers.o.rt.spawn_blocking(move || {
            if let Some(a) = me.upgrade() {
                if let Err(e) = a.scan(&id, None) {
                    a.warn(&format!("Sicherheitscheck fehlgeschlagen: {}", e.error));
                }
            }
        });
    }

    /// Vor jedem Start: neue oder geänderte Dateien prüfen, damit nichts Gefährliches mitstartet.
    pub(crate) fn guard_start(&self, id: &str) {
        // Gefährliches gilt nie als erledigt, wenn die Quarantäne an ist: Dieselbe Datei kann wieder im Ordner liegen.
        let auto = self.setting("security")["autoQuarantine"] == true;
        let known = self.security_load(id).verdicts.into_iter().filter(|v| !auto || v.verdict != "red");
        let known: HashSet<String> = known.map(|v| v.sha1).collect();
        let sum = |p: &PathBuf| crate::http::file_hash(p, crate::http::Algo::Sha1).ok();
        let fresh: Vec<PathBuf> = self
            .jars(id)
            .into_iter()
            .filter(|p| sum(p).is_some_and(|s| !known.contains(&s)))
            .collect();
        if !fresh.is_empty() {
            if let Err(e) = self.scan(id, Some(&fresh)) {
                self.warn(&format!("Sicherheitscheck vor dem Start fehlgeschlagen: {}", e.error));
            }
        }
    }

    /// Ausdrückliche Freigabe: Die Datei geht zurück in den Ordner und wird nicht wieder rot gemeldet.
    fn release(&self, id: &str, file: &str) -> Result<Value, ApiError> {
        let _one = lock(&self.scan_lock);
        let from = self.quarantine(id).join(file);
        if crate::paths::relative(file).map_or(true, |f| f.contains('/')) || !from.is_file() {
            return Err(err(ErrorCode::NotFound, "Die Datei liegt nicht in der Quarantäne."));
        }
        let rec = self.servers.record(id)?;
        let ext = info::get(&rec.loader).and_then(|i| i.ext_folder).unwrap_or("mods");
        let to = self.servers.server_dir(id).join(ext);
        if to.join(file).exists() {
            return Err(err(
                ErrorCode::Conflict,
                "Im Ordner liegt schon eine Datei mit diesem Namen. Entferne sie zuerst.",
            ));
        }
        let sum = crate::http::file_hash(&from, crate::http::Algo::Sha1).map_err(internal)?;
        let mut s = self.security_load(id);
        if !s.allowed.contains(&sum) {
            s.allowed.push(sum);
        }
        for v in s.verdicts.iter_mut().filter(|v| v.file == file) {
            v.quarantined = false;
            v.allowed = true;
            v.verdict = "yellow".into();
            v.summary = format!("Von dir freigegeben. {}", v.summary);
        }
        fs::create_dir_all(&to)
            .and_then(|()| fs::rename(&from, to.join(file)))
            .map_err(internal)?;
        self.security_save(id, &s)?;
        Ok(Value::Null)
    }

    fn rules_update(&self) -> Result<Value, ApiError> {
        let (code, text) = self.servers.o.http.request("GET", RULES_URL, &[], None).map_err(|e| {
            err(
                ErrorCode::Network,
                format!("Die Sicherheitsregeln konnten nicht geladen werden: {e}"),
            )
        })?;
        if code != 200 {
            return Err(err(
                ErrorCode::Network,
                format!("Die Sicherheitsregeln konnten nicht geladen werden ({code})."),
            ));
        }
        let new = Rules::parse(&text).ok_or_else(|| bad("Die heruntergeladenen Sicherheitsregeln sind ungültig und wurden verworfen."))?;
        let mut cur = lock(&self.rules);
        let updated = cmp_version(&new.version, &cur.version).is_gt();
        if updated {
            write_atomic(&self.dirs.data.join("security-rules.json"), json!(new).to_string().as_bytes()).map_err(internal)?;
            *cur = new;
        }
        Ok(json!({ "updated": updated, "info": cur.info() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use std::io::Write;

    fn jar(d: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let p = d.join(name);
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        for (n, c) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(c).unwrap();
        }
        z.finish().unwrap();
        p
    }
    fn cls(s: &[&str]) -> Vec<u8> {
        let mut v = vec![0xCA, 0xFE, 0xBA, 0xBE];
        for x in s {
            v.push(1);
            v.extend(x.bytes());
            v.push(0);
        }
        v
    }
    fn one(p: &Path, http: &MockHttp, allowed: &[String]) -> Verdict {
        check(http, None, &Rules::builtin(), &[p.to_path_buf()], allowed, None).remove(0)
    }

    #[test]
    fn verdicts_match_the_electron_version() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path();
        let off = MockHttp::default();
        let v = one(
            &jar(
                d,
                "boese.jar",
                &[("a/Main.class", &cls(&["Microsoft Edge\\libWebGL64.jar", "85.217.144.130"]))],
            ),
            &off,
            &[],
        );
        assert_eq!(v.verdict, "red");
        assert!(v.summary.contains("fractureiser") && v.findings[0].critical);
        let v = one(
            &jar(d, "t.jar", &[("T.class", &cls(&["discord", "Local Storage", "leveldb"]))]),
            &off,
            &[],
        );
        assert_eq!(v.verdict, "red");
        let c = cls(&["java/net/URL", "openStream", "java/lang/ProcessBuilder", "powershell", "x.exe"]);
        let v = one(&jar(d, "dl.jar", &[("D.class", &c)]), &off, &[]);
        assert!(v.verdict == "red" && v.findings.iter().any(|f| f.id == "download-and-run"));
        let v = one(
            &jar(d, "ok.jar", &[("M.class", &cls(&["org/bukkit/plugin/java/JavaPlugin"]))]),
            &off,
            &[],
        );
        assert_eq!((v.verdict.as_str(), v.origin.kind.as_str()), ("yellow", "unbekannt"));
        // Kaputt heißt gelb, nicht gefährlich.
        fs::write(d.join("k.jar"), "kein zip").unwrap();
        let v = one(&d.join("k.jar"), &off, &[]);
        assert!(v.verdict == "yellow" && v.summary.contains("beschädigt"));
    }

    #[test]
    fn known_origin_helps_but_never_hides_critical_traces() {
        let d = tempfile::tempdir().unwrap();
        let known = |p: &Path| {
            let sum = hex::encode(Sha1::digest(fs::read(p).unwrap()));
            let mut m = MockHttp::default();
            m.texts.insert(
                "POST https://api.modrinth.com/v2/version_files".into(),
                json!({ sum: { "project_id": "p", "version_number": "0.12.0" } }).to_string(),
            );
            m
        };
        let p = jar(d.path(), "l.jar", &[("L.class", &cls(&["java/net/URL", "openConnection"]))]);
        let v = one(&p, &known(&p), &[]);
        assert_eq!(v.verdict, "green");
        assert!(v.summary.contains("Bekannt (Modrinth, Version 0.12.0)"));
        let p = jar(d.path(), "f.jar", &[("A.class", &cls(&["files-8ie.pages.dev"]))]);
        let v = one(&p, &known(&p), &[]);
        assert_eq!(v.verdict, "red");
        let v = one(&p, &known(&p), &[v.sha1]);
        assert!(v.verdict == "yellow" && v.allowed);
    }

    #[test]
    fn old_log4j_is_a_hole() {
        let d = tempfile::tempdir().unwrap();
        let pom = "META-INF/maven/org.apache.logging.log4j/log4j-core/pom.properties";
        for (v, hit) in [("2.14.1", true), ("2.17.1", false)] {
            let p = jar(d.path(), "x.jar", &[(pom, format!("version={v}\n").as_bytes())]);
            let r = one(&p, &MockHttp::default(), &[]);
            assert_eq!(r.findings.iter().any(|f| f.id == "log4j"), hit, "{v}");
        }
    }

    #[test]
    fn fingerprint_ignores_whitespace() {
        assert_eq!(curse_fingerprint(b"hello world"), curse_fingerprint(b"hello\n  world\t"));
        assert_ne!(curse_fingerprint(b"abc"), curse_fingerprint(b"abd"));
        // Bekannte Werte aus der Electron-Version.
        assert_eq!(curse_fingerprint(b"hello world"), FP_HELLO);
        assert_eq!(curse_fingerprint(b"xyz"), FP_XYZ);
    }
    const FP_HELLO: u32 = 2_824_650_221;
    const FP_XYZ: u32 = 3_242_079_644;

    #[test]
    fn invalid_rule_updates_are_refused() {
        assert!(Rules::parse(BUILTIN).is_some());
        assert!(Rules::parse("{\"version\":\"9\",\"rules\":[]}").is_none());
        assert!(Rules::parse(&BUILTIN.replacen("https?://", "((", 1)).is_none());
        assert!(cmp_version("1.10.0", "1.9").is_gt() && cmp_version("2.0", "2").is_eq());
    }
}
