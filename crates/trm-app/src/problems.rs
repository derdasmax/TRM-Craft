//! Error-Assistent: Probleme je Server merken, lösen, berichten; Vorab-Prüfung und Mod-Doktor.

use crate::files::write_atomic;
use crate::http::{json_request, Http};
use crate::security::cmp_version;
use crate::servers::{bad, err, extra_u32, internal, lock, now_ms, port_free, PROXIES};
use crate::{modsources, App};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use trm_core::process::Status;
use trm_errors::{builtin_db, known_db, parse_error_db, Detector, ErrorDb, Evidence, Fix, Severity};
use trm_loaders::info;
use trm_remote::protocol::{ApiError, ErrorCode};

const DB_URL: &str = "https://raw.githubusercontent.com/derdasmax/TRM-Craft/main/packages/servers/errors/db.json";
const MAX_KEEP: usize = 200;
/// Probleme der App selbst, ohne Server.
pub const APP: &str = "_app";
const AI_MODEL: &str = "claude-haiku-5-5";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub key: String,
    pub server_id: String,
    pub def_id: String,
    pub category: String,
    pub title: String,
    pub severity: Severity,
    pub explain: String,
    pub cause: String,
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    pub first_seen: u64,
    pub last_seen: u64,
    pub count: u32,
    pub status: String,
}

/// Erkennt Fehler in Logzeilen und merkt sie sich (offen, behoben, ignoriert).
pub struct Store {
    detector: Arc<Detector>,
    version: String,
    date: String,
    updated: bool,
    lists: HashMap<String, Vec<Problem>>,
}

impl Store {
    pub fn open(db_file: &Path) -> Result<Store, String> {
        let own = builtin_db().map_err(|e| e.to_string())?;
        let newer = fs::read_to_string(db_file)
            .ok()
            // Geprüft wurde sie beim Herunterladen.
            .and_then(|t| known_db(&t).ok())
            .filter(|d| cmp_version(&d.version, &own.version).is_gt());
        let updated = newer.is_some();
        Ok(Store::with(newer.unwrap_or(own), updated))
    }

    fn with(db: ErrorDb, updated: bool) -> Store {
        Store {
            version: db.version.clone(),
            date: db.date.clone(),
            detector: Arc::new(Detector::new(db)),
            updated,
            lists: HashMap::new(),
        }
    }

    fn info(&self) -> Value {
        json!({ "version": self.version, "date": self.date, "count": self.detector.entry_count(),
            "source": if self.updated { "aktualisiert" } else { "eingebaut" } })
    }

    /// Trägt Funde ein. Ein gleicher Fehler wird nicht doppelt gemeldet; nach „behoben“ wird er wieder geöffnet.
    /// Liefert die neuen Probleme und ob sich etwas geändert hat.
    fn merge(list: &mut Vec<Problem>, found: Vec<Problem>, now: u64) -> (Vec<Problem>, bool) {
        let (mut fresh, mut changed) = (Vec::new(), false);
        for p in found {
            let Some(old) = list.iter_mut().find(|x| x.key == p.key) else {
                list.push(p.clone());
                fresh.push(p);
                changed = true;
                continue;
            };
            let gap = now.saturating_sub(old.last_seen);
            if old.status == "fixed" && gap > 3000 {
                *old = Problem {
                    first_seen: old.first_seen,
                    count: old.count + 1,
                    ..p
                };
                fresh.push(old.clone());
                changed = true;
            } else if old.status == "open" && gap > 30_000 {
                old.count += 1;
                old.last_seen = now;
                old.evidence = p.evidence;
                changed = true;
            }
        }
        if list.len() > MAX_KEEP {
            list.drain(..list.len() - MAX_KEEP);
        }
        (fresh, changed)
    }
}

/// Neuester Crash-Bericht und JVM-Absturzdateien, die seit `since` entstanden sind.
fn crash_files(dir: &Path, since: SystemTime) -> Vec<String> {
    let files = |d: &Path, ok: &dyn Fn(&str) -> bool| -> Vec<(SystemTime, PathBuf)> {
        let rd = fs::read_dir(d).into_iter().flatten().flatten();
        let mut v: Vec<_> = rd
            .filter(|e| ok(&e.file_name().to_string_lossy()))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .filter(|x| x.0 >= since)
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v
    };
    let mut all = files(&dir.join("crash-reports"), &|n| n.ends_with(".txt"));
    all.truncate(1);
    all.extend(files(dir, &|n| n.starts_with("hs_err_pid") && n.ends_with(".log")));
    all.iter()
        .filter_map(|x| fs::read(&x.1).ok())
        .flat_map(|b| {
            let t = String::from_utf8_lossy(&b);
            t.lines().take(400).map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

fn sub(t: &str, pattern: &str, with: &str) -> String {
    Regex::new(pattern).map_or_else(|_| t.to_string(), |r| r.replace_all(t, with).into_owned())
}

/// Entfernt Persönliches, bevor ein Text geteilt wird: Namen in Pfaden, Adressen, Schlüssel, Webhooks.
pub fn sanitize(text: &str, home: Option<&Path>, user: &str) -> String {
    let mut t = text.to_string();
    if let Some(h) = home.map(|h| h.to_string_lossy().into_owned()).filter(|h| h.len() > 3) {
        t = t.replace(&h, "<Benutzerordner>").replace(&h.replace('\\', "/"), "<Benutzerordner>");
    }
    t = sub(&t, r#"(?i)([A-Z]:[\\/]Users[\\/])[^\\/\s"']+"#, "${1}<Benutzer>");
    t = sub(&t, r#"(/(?:home|Users)/)[^/\s"']+"#, "${1}<Benutzer>");
    if user.chars().count() > 2 {
        t = sub(&t, &format!(r"(?i)\b{}\b", regex::escape(user)), "<Benutzer>");
    }
    t = sub(&t, r"(?i)https://discord(?:app)?\.com/api/webhooks/\S+", "<Discord-Webhook>");
    t = sub(&t, r"\b[\w.+-]+@[\w-]+\.[\w.-]+\b", "<E-Mail>");
    if let Ok(r) = Regex::new(r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b") {
        t = r
            .replace_all(&t, |c: &regex::Captures| {
                let ip = &c[0];
                let harmless = ["127.", "0.", "255."].iter().any(|p| ip.starts_with(p));
                if harmless {
                    ip.to_string()
                } else {
                    "<IP>".into()
                }
            })
            .into_owned();
    }
    t = sub(&t, r"(?i)\b(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{1,4}\b", "<IPv6>");
    t = sub(
        &t,
        r"(?i)(rcon\.password|password|passwort|secret(?:_key)?|token|api[-_ ]?key|authorization|agent-key)\s*[=:]\s*\S+",
        "${1}=<geheim>",
    );
    sub(&t, r"\b[A-Za-z0-9_-]{32,}\b", "<geheim>")
}

/// Der Anmeldename dieses Benutzerkontos.
pub(crate) fn user_name() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default()
}

fn home() -> Option<PathBuf> {
    trm_platform::DirsInput::from_env().home
}

/// Aus „65.0“ (Klassenformat) oder „21“ die Java-Hauptversion machen.
fn java_from(need: Option<&String>) -> Option<u32> {
    let n: f64 = need?.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    let n = n as u32;
    Some(if n >= 45 { n - 44 } else { n }).filter(|n| *n > 0)
}

fn norm(s: &str) -> String {
    let low = s.to_lowercase();
    low.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Findet die eingeschaltete Datei einer Mod anhand des Namens aus der Fehlermeldung.
fn find_mod<'a>(list: &'a [Value], hint: &str) -> Option<&'a Value> {
    let h = norm(hint);
    if h.len() < 3 {
        return None;
    }
    let hit = |m: &&Value, test: &dyn Fn(&str) -> bool| {
        let names = [&m["file"], &m["title"], &m["projectId"]];
        m["enabled"] == true && names.iter().any(|x| x.as_str().is_some_and(|x| test(&norm(x))))
    };
    // Genaue Treffer zuerst: „lithium“ soll nicht „lithium-extra“ ausschalten.
    list.iter()
        .find(|m| hit(m, &|n| n == h))
        .or_else(|| list.iter().find(|m| hit(m, &|n| n.contains(&h) || (n.len() >= 4 && h.contains(n)))))
}

/// Ungefährlich und leicht rückgängig zu machen (für „Automatisch beheben: immer“).
const SAFE: [&str; 7] = [
    "install-java",
    "reinstall-java",
    "raise-ram",
    "lower-ram",
    "reset-jvm",
    "set-property",
    "remove-lock",
];

type Fixed = Result<(bool, String), ApiError>;
fn ok(m: impl Into<String>) -> Fixed {
    Ok((true, m.into()))
}
fn no(m: impl Into<String>) -> Fixed {
    Ok((false, m.into()))
}
fn gb(mb: u64) -> String {
    format!("{:.1}", mb as f64 / 1024.0)
}

/// Gesamter und freier Arbeitsspeicher in MB.
pub(crate) fn memory() -> (u64, u64) {
    let mut s = sysinfo::System::new();
    s.refresh_memory();
    (s.total_memory() / 1_048_576, s.available_memory() / 1_048_576)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Doctor {
    server_id: String,
    phase: &'static str,
    suspects: Vec<String>,
    step: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    culprit: Option<String>,
    message: String,
    #[serde(skip)]
    original: Vec<(String, bool)>,
    #[serde(skip)]
    cancel: Arc<AtomicBool>,
}

impl App {
    fn problem_file(&self, scope: &str) -> PathBuf {
        if scope == APP {
            self.dirs.data.join("problems-app.json")
        } else {
            self.servers.server_dir(scope).join(".trm/problems.json")
        }
    }

    /// Arbeitet mit der Liste eines Bereichs; gespeichert wird, wenn `f` `true` liefert.
    fn with_problems<T>(&self, scope: &str, f: impl FnOnce(&mut Vec<Problem>) -> (T, bool)) -> T {
        let file = self.problem_file(scope);
        let mut s = lock(&self.problems);
        let list = s.lists.entry(scope.to_string()).or_insert_with(|| {
            #[derive(Deserialize)]
            struct Saved {
                problems: Vec<Problem>,
            }
            fs::read_to_string(&file)
                .ok()
                .and_then(|t| serde_json::from_str::<Saved>(&t).ok())
                .map(|s| s.problems)
                .unwrap_or_default()
        });
        let (out, changed) = f(list);
        // Ist der Server inzwischen gelöscht, darf hier kein neuer Ordner entstehen.
        if changed && (scope == APP || self.servers.record(scope).is_ok()) {
            if let Some(d) = file.parent() {
                let _ = fs::create_dir_all(d);
            }
            let _ = write_atomic(&file, json!({ "problems": list }).to_string().as_bytes());
        }
        out
    }

    pub(crate) fn problem_list(&self, scope: &str) -> Vec<Problem> {
        let mut v = self.with_problems(scope, |l| (l.clone(), false));
        v.sort_by_key(|p| (p.status != "open", std::cmp::Reverse(p.last_seen)));
        v
    }

    pub(crate) fn problem_counts(&self) -> BTreeMap<String, usize> {
        let ids = lock(&self.servers.file).servers.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        let open = |s: &str| self.with_problems(s, |l| (l.iter().filter(|p| p.status == "open").count(), false));
        ids.into_iter().chain([APP.to_string()]).map(|s| (s.clone(), open(&s))).collect()
    }

    pub(crate) fn forget_problems(&self, scope: &str) {
        lock(&self.problems).lists.remove(scope);
    }

    /// Meldung der App (Präfix `[TRM-Craft]`) an den Assistenten.
    pub(crate) fn feed_problems(&self, scope: &str, line: &str) {
        self.feed(scope, &[line.to_string()], 0);
    }

    /// Durchsucht Zeilen; alles vor `from` ist nur Zusammenhang.
    pub(crate) fn feed(&self, scope: &str, lines: &[String], from: usize) {
        if lines.len() <= from {
            return;
        }
        let det = lock(&self.problems).detector.clone();
        let now = now_ms();
        let found: Vec<Problem> = det
            .detect(lines, from)
            .iter()
            .map(|(d, m)| {
                let p = Detector::to_problem(d, m, scope);
                Problem {
                    key: p.key,
                    server_id: p.server_id,
                    def_id: p.def_id,
                    category: p.category,
                    title: p.title,
                    severity: p.severity,
                    explain: p.explain,
                    cause: p.cause,
                    steps: p.steps,
                    fix: p.fix,
                    params: p.params,
                    evidence: p.evidence,
                    first_seen: now,
                    last_seen: now,
                    count: 1,
                    status: "open".into(),
                }
            })
            .collect();
        if found.is_empty() {
            return;
        }
        let (fresh, changed) = self.with_problems(scope, |l| {
            let r = Store::merge(l, found, now);
            let c = r.1;
            (r, c)
        });
        if changed {
            self.servers.emit("problems.changed", json!({ "scope": scope }));
        }
        // Das Wichtigste zuletzt: Die Oberfläche zeigt das zuletzt gemeldete Problem.
        for p in fresh.iter().rev() {
            self.servers.emit("problems.new", json!(p));
            self.on_problem(p);
        }
    }

    fn on_problem(&self, p: &Problem) {
        let serious = p.severity <= Severity::Error;
        if p.server_id != APP && serious && self.setting("notifications")["desktop"] == true {
            let name = self.servers.record(&p.server_id).map_or_else(|_| p.server_id.clone(), |r| r.name);
            self.host.notify(&format!("Problem bei „{name}“"), &p.title);
        }
        if serious {
            let name = self
                .servers
                .record(&p.server_id)
                .map_or_else(|_| "TRM-Craft".to_string(), |r| r.name);
            self.phone(crate::phone::Kind::Problem, &format!("Problem bei „{name}“"), &p.title);
        }
        let auto = self.setting("assistant")["autoFix"] == "always";
        if auto && p.fix.as_ref().is_some_and(|f| SAFE.contains(&f.kind.as_str())) {
            let (me, id, key) = (self.me.clone(), p.server_id.clone(), p.key.clone());
            self.servers.o.rt.spawn_blocking(move || {
                if let Some(a) = me.upgrade() {
                    let r = a.problem_fix(&id, &key);
                    if let Ok(Some(m)) = r.map(|v| v["message"].as_str().map(str::to_string)) {
                        a.servers.note(&id, &format!("[TRM-Craft] Automatisch behoben: {m}"));
                    }
                }
            });
        }
    }

    /// Nach einem Absturz auch Crash-Report und JVM-Absturzdateien lesen.
    pub(crate) fn feed_crash(&self, id: &str, uptime: Duration) {
        let logs = self.servers.logs(id);
        let mut lines = logs[logs.len().saturating_sub(400)..].to_vec();
        let since = SystemTime::now().checked_sub(uptime + Duration::from_secs(5));
        lines.extend(crash_files(&self.servers.server_dir(id), since.unwrap_or(SystemTime::UNIX_EPOCH)));
        self.feed(id, &lines, 0);
    }

    fn problem(&self, id: &str, key: &str) -> Result<Problem, ApiError> {
        self.with_problems(id, |l| (l.iter().find(|p| p.key == key).cloned(), false))
            .ok_or_else(|| err(ErrorCode::NotFound, "Dieses Problem gibt es nicht mehr."))
    }

    fn set_problem(&self, id: &str, key: &str, status: &str) {
        let hit = self.with_problems(id, |l| {
            let p = l.iter_mut().find(|p| p.key == key);
            let hit = p.is_some();
            if let Some(p) = p {
                p.status = status.into();
                p.last_seen = now_ms();
            }
            (hit, hit)
        });
        if hit {
            self.servers.emit("problems.changed", json!({ "scope": id }));
        }
    }

    pub(crate) fn problems_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("problems.")?;
        let id = a["serverId"].as_str().unwrap_or("");
        let key = a["key"].as_str().unwrap_or("");
        let need = || if id == APP { Ok(()) } else { self.servers.record(id).map(drop) };
        Some(match what {
            "list" => need().map(|()| json!(self.problem_list(id))),
            "counts" => Ok(json!(self.problem_counts())),
            "fix" => need().and_then(|()| self.problem_fix(id, key)),
            "ignore" | "resolve" => need().map(|()| {
                self.set_problem(id, key, if what == "ignore" { "ignored" } else { "fixed" });
                Value::Null
            }),
            "report" => self.report(id, key).map(Value::String),
            "explainAi" => self.explain_ai(id, key).map(Value::String),
            "preflight" => self.preflight(id),
            "doctor" => self.doctor(id, a["action"].as_str().unwrap_or("")),
            "db.info" => Ok(lock(&self.problems).info()),
            "db.update" => self.db_update(),
            _ => return None,
        })
    }

    pub(crate) fn problem_fix(&self, id: &str, key: &str) -> Result<Value, ApiError> {
        let p = self.problem(id, key)?;
        let kind = p.fix.as_ref().map_or("", |f| f.kind.as_str());
        let (done, message) = self.apply_fix(&p).unwrap_or_else(|e| (false, e.error));
        if done && kind != "mod-doctor" {
            self.set_problem(id, key, "fixed");
        }
        Ok(json!({ "ok": done, "message": message }))
    }

    fn idle(&self, id: &str) -> bool {
        matches!(self.servers.status_of(id), Status::Stopped | Status::Crashed)
    }

    fn patch(&self, id: &str, patch: Value) -> Result<(), ApiError> {
        self.servers.update(&json!({ "id": id, "patch": patch })).map(drop)
    }

    /// Lösungen, die etwas ändern. Seiten öffnen übernimmt die Oberfläche.
    fn apply_fix(&self, p: &Problem) -> Fixed {
        let id = p.server_id.as_str();
        let none = BTreeMap::new();
        let (kind, a) = p.fix.as_ref().map_or(("", &none), |f| (f.kind.as_str(), &f.args));
        match kind {
            "install-java" => {
                let major = self.servers.fix_java(id, java_from(a.get("need")))?;
                ok(format!(
                    "Java {major} ist installiert und für diesen Server eingestellt. Starte den Server neu."
                ))
            }
            "reinstall-java" => {
                if !self.idle(id) {
                    return no("Stoppe den Server zuerst.");
                }
                self.servers.java_repair()?;
                let major = self.servers.fix_java(id, None)?;
                ok(format!("Java {major} wurde neu geladen. Starte den Server neu."))
            }
            "disable-mod" => {
                let list = self.mods_installed(id)?;
                let hint = ["mod", "file", "plugin"].iter().find_map(|k| a.get(*k));
                let hit = hint.and_then(|h| find_mod(list.as_array().map_or(&[], Vec::as_slice), h));
                let Some(m) = hit else {
                    return no(
                        "Die betroffene Datei konnte nicht sicher zugeordnet werden. Öffne den Mod-Bereich oder starte den Mod-Doktor.",
                    );
                };
                let file = m["file"].as_str().unwrap_or("");
                self.mods_toggle(id, file, false)?;
                ok(format!(
                    "„{}“ wurde deaktiviert (im Mod-Bereich wieder einschaltbar). Starte den Server neu.",
                    m["title"].as_str().unwrap_or(file)
                ))
            }
            "install-dependency" => {
                let Some(dep) = a.get("dep") else {
                    return no("Es ist nicht erkennbar, welche Abhängigkeit fehlt.");
                };
                let r = self.servers.record(id)?;
                let plugin = info::get(&r.loader).is_some_and(|i| i.ext_folder == Some("plugins"));
                let q = modsources::Query {
                    text: dep,
                    kind: if plugin { "plugin" } else { "mod" },
                    loader: Some(&r.loader),
                    mc: Some(&r.mc_version),
                    category: None,
                    offset: 0,
                };
                let found = modsources::search_modrinth(self.servers.o.http.as_ref(), &q).map_err(|e| err(ErrorCode::Network, e))?;
                let hits = found["hits"].as_array().map_or(&[][..], Vec::as_slice);
                let same = |h: &&Value| {
                    ["slug", "title"]
                        .iter()
                        .any(|k| h[*k].as_str().is_some_and(|x| norm(x) == norm(dep)))
                };
                // Nur ein eindeutiger Treffer wird installiert; der beliebteste mit ähnlichem Namen wäre geraten.
                let Some(h) = hits.iter().find(same) else {
                    return no(format!(
                        "„{dep}“ wurde bei Modrinth nicht eindeutig gefunden. Suche sie im Mod-Bereich oder lade sie von Hand."
                    ));
                };
                self.mods_cmd("mods.install", &json!({ "id": id, "source": "modrinth", "projectId": h["id"] }))
                    .unwrap_or(Ok(Value::Null))?;
                ok(format!(
                    "„{}“ wurde installiert. Starte den Server neu.",
                    h["title"].as_str().unwrap_or(dep)
                ))
            }
            "change-port" => {
                let r = self.servers.record(id)?;
                let next = self
                    .servers
                    .find_port(r.port.saturating_add(1), &self.servers.used_ports(), r.edition == "bedrock")?;
                self.patch(id, json!({ "port": next }))?;
                ok(format!(
                    "Der Server nutzt jetzt Port {next}. Gib Freunden die neue Adresse und passe ggf. Portfreigabe/Firewall an."
                ))
            }
            "raise-ram" => {
                let (have, total) = (u64::from(self.servers.record(id)?.ram_mb), memory().0);
                let next = (have * 3 / 2).min(total * 3 / 4) / 512 * 512;
                if next <= have {
                    return no(format!("Mehr RAM ist nicht möglich: Der PC hat {} GB, bereits {} GB sind zugeteilt. Entferne Mods oder senke die Sichtweite.", total.div_ceil(1024), gb(have)));
                }
                self.patch(id, json!({ "ramMb": next }))?;
                ok(format!("RAM auf {} GB erhöht. Starte den Server neu.", gb(next)))
            }
            "lower-ram" => {
                let (have, total) = (u64::from(self.servers.record(id)?.ram_mb), memory().0);
                let next = ((have * 7 / 10).min(total * 6 / 10) / 512 * 512).max(1024);
                if next >= have {
                    return no("Weniger als 1 GB ist nicht sinnvoll. Schließe andere Programme oder stoppe andere Server.");
                }
                self.patch(id, json!({ "ramMb": next }))?;
                ok(format!("RAM auf {} GB gesenkt. Starte den Server neu.", gb(next)))
            }
            "reset-jvm" => {
                self.patch(id, json!({ "jvmPreset": "none" }))?;
                ok("Die Start-Optimierung wurde ausgeschaltet. Starte den Server neu.")
            }
            "remove-lock" => {
                if !self.idle(id) {
                    return no("Stoppe den Server zuerst: Sonst würdest du die Sperre eines laufenden Servers entfernen.");
                }
                let rd = fs::read_dir(self.servers.server_dir(id)).map_err(internal)?;
                let n = rd
                    .flatten()
                    .filter(|e| fs::remove_file(e.path().join("session.lock")).is_ok())
                    .count();
                if n == 0 {
                    return no("Es wurde keine Sperrdatei gefunden oder sie ist noch in Benutzung. Beende alle Java-Prozesse über die Systemüberwachung (Task-Manager).");
                }
                ok(format!(
                    "{n} Sperrdatei{} entfernt. Starte den Server neu.",
                    if n > 1 { "en" } else { "" }
                ))
            }
            "eula" => {
                self.host.open_url("https://aka.ms/MinecraftEULA").map_err(internal)?;
                ok("Die EULA-Seite wurde geöffnet. Stimme in den Server-Einstellungen zu, wenn du einverstanden bist. TRM-Craft stimmt nie automatisch zu.")
            }
            "set-property" => {
                let (Some(k), Some(v)) = (a.get("key"), a.get("value")) else {
                    return no("Einstellung unbekannt.");
                };
                self.servers.props_set(&json!({ "id": id, "values": { k: v } }))?;
                ok(format!("{k} wurde auf {v} gesetzt. Starte den Server neu."))
            }
            "restart" => {
                self.servers.stop(id)?;
                self.servers.start(id)?;
                ok("Der Server wird neu gestartet.")
            }
            "mod-doctor" => {
                self.doctor(id, "start")?;
                ok("Der Mod-Doktor läuft. Du siehst den Fortschritt unter „Probleme“.")
            }
            _ => no("Dafür gibt es keine automatische Lösung. Folge den Schritten in den Details."),
        }
    }

    /// Bericht zum Weitergeben, ohne private Daten.
    fn report(&self, id: &str, key: &str) -> Result<String, ApiError> {
        let r = self.servers.record(id)?;
        let p = self.problem(id, key).ok();
        let os = sysinfo::System::long_os_version().unwrap_or_else(|| self.dirs.os.folder().into());
        let mut t = vec![
            "=== TRM-Craft Fehlerbericht ===".to_string(),
            format!("App: {}   System: {os}", self.version),
            format!(
                "Server: {} {}, RAM {} GB, Java {}",
                r.loader,
                r.mc_version,
                gb(r.ram_mb.into()),
                extra_u32(&r, "javaMajor").map_or("?".into(), |m| m.to_string())
            ),
            p.map_or("Erkannt: unbekannter Fehler".into(), |p| {
                format!("Erkannt: {}\n{}", p.title, p.explain)
            }),
        ];
        let mods = self.mods_installed(id).unwrap_or(Value::Null);
        if let Some(m) = mods.as_array().filter(|m| !m.is_empty()) {
            t.push(format!("\n--- Mods/Plugins ({}) ---", m.len()));
            t.extend(m.iter().map(|m| {
                let v = m["version"].as_str().map(|v| format!(" ({v})")).unwrap_or_default();
                format!(
                    "{} {}{v}",
                    if m["enabled"] == true { '+' } else { '-' },
                    m["file"].as_str().unwrap_or("")
                )
            }));
        }
        t.push("\n--- Log (letzte Zeilen) ---".into());
        let logs = self.servers.logs(id);
        t.extend_from_slice(&logs[logs.len().saturating_sub(150)..]);
        Ok(sanitize(&t.join("\n"), home().as_deref(), &user_name()))
    }

    fn explain_ai(&self, id: &str, key: &str) -> Result<String, ApiError> {
        if self.setting("assistant")["ai"] != true {
            return Err(bad("Die KI-Erklärung ist ausgeschaltet (Einstellungen → Error-Assistent)."));
        }
        let k = self
            .vault
            .get("anthropic")
            .ok_or_else(|| bad("Hinterlege zuerst deinen API-Schlüssel (Einstellungen → Error-Assistent)."))?;
        let p = self.problem(id, key)?;
        let logs = self.servers.logs(id);
        let mut lines = logs[logs.len().saturating_sub(80)..].to_vec();
        lines.extend(p.evidence.iter().map(|e| e.text.clone()));
        let log = sanitize(&lines.join("\n"), home().as_deref(), &user_name());
        let n = log.chars().count();
        let log: String = log.chars().skip(n.saturating_sub(6000)).collect();
        ask_ai(self.servers.o.http.as_ref(), &k, &log).map_err(|e| err(ErrorCode::Network, e))
    }

    fn preflight(&self, id: &str) -> Result<Value, ApiError> {
        let r = self.servers.record(id)?;
        let running = matches!(self.servers.status_of(id), Status::Running | Status::Starting);
        let (total, free) = memory();
        let ram = u64::from(r.ram_mb);
        let mut w = Vec::new();
        let mut add = |id: &str, sev: &str, title: String, detail: String, kind: &str, label: &str| {
            w.push(json!({ "id": id, "severity": sev, "title": title, "detail": detail, "fix": { "kind": kind, "label": label } }));
        };
        let accepted = r.extra.get("eulaAcceptedAt").is_some_and(Value::is_string);
        if !PROXIES.contains(&r.loader.as_str()) && !accepted {
            add(
                "eula",
                "error",
                "EULA nicht akzeptiert".into(),
                "Minecraft startet erst, wenn du den Nutzungsbedingungen zustimmst.".into(),
                "eula",
                "EULA lesen",
            );
        }
        // Schläft der Server (Smart-Start), belegt TRM-Craft den Port selbst.
        let own = self.servers.view(id).is_some_and(|v| v["sleeping"] == true);
        if !running && !own && !port_free(r.port, r.edition == "bedrock") {
            add(
                "port",
                "error",
                format!("Port {} ist belegt", r.port),
                "Ein anderes Programm oder ein zweiter Server nutzt den Port.".into(),
                "change-port",
                "Freien Port wählen",
            );
        }
        if !running && ram * 10 > total * 8 {
            let d = format!(
                "{} GB von {} GB: Das Betriebssystem und andere Programme bekommen zu wenig.",
                gb(ram),
                gb(total)
            );
            add(
                "ram-high",
                "warn",
                "RAM-Zuteilung ist sehr hoch".into(),
                d,
                "lower-ram",
                "RAM senken",
            );
        }
        if !running && ram > free {
            let d = format!(
                "Frei sind {} GB, der Server will {} GB. Schließe andere Programme.",
                gb(free),
                gb(ram)
            );
            add(
                "ram-free",
                "warn",
                "Gerade nicht genug freier RAM".into(),
                d,
                "lower-ram",
                "RAM senken",
            );
        }
        if let Some((f, _)) = self.disk().filter(|d| d.0 < 5.0) {
            let d = format!("Nur noch {f:.1} GB frei. Welten können nicht gespeichert werden, wenn es voll ist.");
            add(
                "disk",
                if f < 1.0 { "error" } else { "warn" },
                "Wenig Speicherplatz".into(),
                d,
                "open-cleaner",
                "Speicher-Aufräumer öffnen",
            );
        }
        Ok(w.into())
    }

    fn db_update(&self) -> Result<Value, ApiError> {
        let (code, text) = self
            .servers
            .o
            .http
            .request("GET", DB_URL, &[], None)
            .map_err(|e| err(ErrorCode::Network, format!("Die Fehlerdatenbank konnte nicht geladen werden: {e}")))?;
        if code != 200 {
            return Err(err(
                ErrorCode::Network,
                format!("Die Fehlerdatenbank konnte nicht geladen werden ({code})."),
            ));
        }
        let db = parse_error_db(&text).map_err(|_| bad("Die heruntergeladene Fehlerdatenbank ist ungültig und wurde verworfen."))?;
        let mut s = lock(&self.problems);
        let updated = cmp_version(&db.version, &s.version).is_gt();
        if updated {
            write_atomic(&self.dirs.data.join("errors-db.json"), text.as_bytes()).map_err(internal)?;
            let lists = std::mem::take(&mut s.lists);
            *s = Store {
                lists,
                ..Store::with(db, true)
            };
        }
        Ok(json!({ "updated": updated, "info": s.info() }))
    }

    // ---------- Mod-Doktor ----------
    /// Findet die schuldige Mod durch Halbieren: sichern, die Hälfte abschalten, starten, eingrenzen.
    fn doctor(&self, id: &str, action: &str) -> Result<Value, ApiError> {
        self.servers.record(id)?;
        let mut m = lock(&self.doctors);
        let d = m.entry(id.to_string()).or_insert_with(|| Doctor {
            server_id: id.into(),
            phase: "idle",
            suspects: vec![],
            step: 0,
            culprit: None,
            message: String::new(),
            original: vec![],
            cancel: Arc::default(),
        });
        let busy = ["backup", "testing"].contains(&d.phase);
        match action {
            "start" if busy => Err(err(ErrorCode::Conflict, "Der Mod-Doktor läuft schon.")),
            "start" => {
                d.phase = "backup";
                d.suspects.clear();
                d.step = 0;
                d.culprit = None;
                d.cancel = Arc::default();
                d.message = "Sicherung wird erstellt …".into();
                let v = json!(d);
                drop(m);
                self.servers.emit("problems.doctor", v.clone());
                let (me, id) = (self.me.clone(), id.to_string());
                self.servers.o.rt.spawn_blocking(move || {
                    if let Some(a) = me.upgrade() {
                        a.doctor_run(&id);
                    }
                });
                Ok(v)
            }
            "cancel" => {
                d.cancel.store(true, Ordering::SeqCst);
                Ok(json!(d))
            }
            "undo" if busy => Err(err(ErrorCode::Conflict, "Brich den Mod-Doktor zuerst ab.")),
            "undo" => {
                drop(m);
                self.doctor_restore(id)?;
                Ok(self.doctor_set(id, |d| {
                    d.phase = "cancelled";
                    d.culprit = None;
                    d.suspects.clear();
                    d.message = "Rückgängig gemacht: Alle Mods sind wieder wie vor dem Mod-Doktor.".into();
                }))
            }
            _ => Err(bad("Unbekannte Aktion.")),
        }
    }

    fn doctor_set(&self, id: &str, f: impl FnOnce(&mut Doctor)) -> Value {
        let v = {
            let mut m = lock(&self.doctors);
            let Some(d) = m.get_mut(id) else { return Value::Null };
            f(d);
            json!(d)
        };
        self.servers.emit("problems.doctor", v.clone());
        v
    }

    fn doctor_restore(&self, id: &str) -> Result<(), ApiError> {
        let all = lock(&self.doctors).get(id).map(|d| d.original.clone()).unwrap_or_default();
        let mut bad = None;
        for (f, on) in all {
            // Eine Datei kann inzwischen in der Quarantäne liegen; die übrigen kommen trotzdem zurück.
            if let Err(e) = self.mods_toggle(id, &f, on) {
                bad = bad.or((e.code != ErrorCode::NotFound).then_some(e));
            }
        }
        bad.map_or(Ok(()), Err)
    }

    fn doctor_run(&self, id: &str) {
        let end = |phase: &'static str, msg: String| {
            self.doctor_set(id, |d| {
                d.phase = phase;
                d.message = msg;
                if d.culprit.is_none() {
                    d.suspects.clear();
                }
            });
        };
        match self.doctor_search(id) {
            Ok((phase, msg)) => end(phase, msg),
            Err(e) => {
                let back = self.doctor_restore(id).is_ok();
                let tail = if back {
                    "Alle Mods sind wieder wie vorher."
                } else {
                    "Nicht alle Mods ließen sich zurückstellen; prüfe den Mod-Bereich."
                };
                end("failed", format!("Der Mod-Doktor wurde abgebrochen: {} {tail}", e.error));
            }
        }
    }

    fn doctor_search(&self, id: &str) -> Result<(&'static str, String), ApiError> {
        let stopped = lock(&self.doctors).get(id).map(|d| d.cancel.clone()).unwrap_or_default();
        self.servers.stop(id)?;
        let mods: Vec<(String, bool)> = self
            .mods_installed(id)?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m["file"].as_str()?.to_string(), m["enabled"] == true)))
            .collect();
        let mut suspects: Vec<String> = mods.iter().filter(|m| m.1).map(|m| m.0.clone()).collect();
        if let Some(d) = lock(&self.doctors).get_mut(id) {
            d.original = mods;
        }
        if suspects.is_empty() {
            return Ok((
                "failed",
                "Es sind keine Mods oder Plugins aktiv. Die Ursache liegt woanders (Welt, Java, Einstellungen).".into(),
            ));
        }
        self.servers.backup(id, Some("vor Mod-Doktor"))?;
        let testing = |step: u32, suspects: &[String], msg: String| {
            self.doctor_set(id, |d| {
                d.phase = "testing";
                d.step = step;
                d.suspects = suspects.to_vec();
                d.message = msg;
            });
        };
        testing(0, &suspects, "Prüfe, ob der Server mit allen Mods abstürzt …".into());
        if self.doctor_try(id, &stopped)? {
            return Ok(("done", "Der Server läuft stabil. Es wurde kein Fehler reproduziert.".into()));
        }
        let mut step = 0;
        while suspects.len() > 1 && !stopped.load(Ordering::SeqCst) {
            step += 1;
            let half = suspects[..suspects.len().div_ceil(2)].to_vec();
            testing(
                step,
                &suspects,
                format!(
                    "Test {step}: {} von {} verdächtigen Mods werden abgeschaltet …",
                    half.len(),
                    suspects.len()
                ),
            );
            for f in &half {
                self.mods_toggle(id, f, false)?;
            }
            // Läuft er jetzt, steckt die Ursache in der abgeschalteten Hälfte.
            let fine = self.doctor_try(id, &stopped)?;
            for f in &half {
                self.mods_toggle(id, f, true)?;
            }
            suspects = if fine { half } else { suspects[half.len()..].to_vec() };
        }
        let cancelled = ("cancelled", "Abgebrochen. Alle Mods sind wieder wie vorher.".to_string());
        if stopped.load(Ordering::SeqCst) {
            self.doctor_restore(id)?;
            return Ok(cancelled);
        }
        let Some(culprit) = suspects.first().cloned() else {
            return Err(internal("Es ist keine verdächtige Mod übrig."));
        };
        testing(step + 1, &suspects, format!("Bestätigung: „{culprit}“ wird allein abgeschaltet …"));
        self.mods_toggle(id, &culprit, false)?;
        let fine = self.doctor_try(id, &stopped)?;
        if stopped.load(Ordering::SeqCst) {
            self.doctor_restore(id)?;
            return Ok(cancelled);
        }
        if fine {
            let msg = format!("Gefunden: „{culprit}“ verursacht den Absturz. Sie bleibt abgeschaltet, alle anderen Mods sind wieder an.");
            if let Some(d) = lock(&self.doctors).get_mut(id) {
                d.culprit = Some(culprit);
            }
            return Ok(("done", msg));
        }
        self.doctor_restore(id)?;
        Ok(("failed", "Der Server stürzt auch ohne einzelne Mod ab: Vermutlich spielen mehrere Mods zusammen oder die Ursache liegt woanders. Alles ist wieder wie vorher.".into()))
    }

    /// Startet den Server zur Probe: `true`, wenn er hochkommt und 20 Sekunden stabil läuft.
    fn doctor_try(&self, id: &str, stopped: &AtomicBool) -> Result<bool, ApiError> {
        let sec = self.servers.o.second;
        let fine = self.servers.start(id).is_ok() && {
            let begin = Instant::now();
            let mut up: Option<Instant> = None;
            loop {
                std::thread::sleep(sec / 2);
                if stopped.load(Ordering::SeqCst) {
                    break false;
                }
                match self.servers.status_of(id) {
                    Status::Running => {
                        if up.get_or_insert_with(Instant::now).elapsed() >= sec * 20 {
                            break true;
                        }
                    }
                    Status::Starting if begin.elapsed() < sec * 300 => {}
                    _ => break false,
                }
            }
        };
        // Auch nach einem Absturz: Das verwirft den automatischen Neustart, der sonst dazwischenfunken würde.
        self.servers.stop(id)?;
        Ok(fine)
    }
}

/// Lässt eine KI einen unbekannten Fehler erklären (eigener Schlüssel des Nutzers, Log ist bereinigt).
fn ask_ai(http: &dyn Http, key: &str, log: &str) -> Result<String, String> {
    let body = json!({
        "model": AI_MODEL, "max_tokens": 700,
        "system": "Du hilfst Hobby-Betreibern von Minecraft-Servern. Erkläre den Fehler im Log auf Deutsch in einfachen Worten: 1) Was ist passiert, 2) Wahrscheinliche Ursache, 3) Konkrete Schritte zur Lösung. Maximal 150 Wörter. Wenn du unsicher bist, sag es.",
        "messages": [{ "role": "user", "content": format!("Das ist der Ausschnitt aus dem Server-Log:\n\n{log}") }],
    });
    let h = [("x-api-key", key.trim()), ("anthropic-version", "2023-06-01")];
    let r = json_request(
        http,
        "Die KI-Schnittstelle",
        "POST",
        "https://api.anthropic.com/v1/messages",
        &h,
        Some(&body),
    )
    .map_err(|e| {
        if e.contains("(401)") {
            "Der API-Schlüssel wurde abgelehnt.".into()
        } else {
            e
        }
    })?;
    let t: Vec<&str> = r["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect();
    let t = t.join("\n").trim().to_string();
    if t.is_empty() {
        return Err("Die KI hat keine Antwort geliefert.".into());
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_data_is_removed() {
        let t = sanitize(
            "C:\\Users\\Paula\\x /home/paula/y 84.12.3.4 127.0.0.1 a.b@web.de rcon.password=geheim123 https://discord.com/api/webhooks/1/abc 2001:db8:1:2:3:4:5:6 Paula sagt hallo abcdefghijklmnopqrstuvwxyz0123456789",
            None,
            "Paula",
        );
        for bad in [
            "Paula",
            "paula",
            "84.12",
            "web.de",
            "geheim123",
            "webhooks",
            "2001:db8",
            "abcdefghijkl",
        ] {
            assert!(!t.contains(bad), "{bad} in {t}");
        }
        assert!(t.contains("127.0.0.1") && t.contains("sagt hallo"));
    }

    #[test]
    fn java_versions_from_messages() {
        let j = |s: &str| java_from(Some(&s.to_string()));
        assert_eq!(j("65.0"), Some(21));
        assert_eq!(j("17"), Some(17));
        assert_eq!(j("eine andere"), None);
    }

    #[test]
    fn mods_are_matched_exactly_first() {
        let l = [
            json!({"file":"lithium-extra-1.jar","title":"Lithium Extra","enabled":true}),
            json!({"file":"lithium-2.jar","title":"Lithium","enabled":true}),
            json!({"file":"aus.jar","title":"Sodium","enabled":false}),
        ];
        assert_eq!(find_mod(&l, "lithium").unwrap()["title"], "Lithium");
        assert!(find_mod(&l, "sodium").is_none() && find_mod(&l, "ab").is_none());
    }

    #[test]
    fn a_problem_is_reported_once_and_reopened_after_a_fix() {
        let d = Detector::builtin().unwrap();
        let m = d.detect(&["**** FAILED TO BIND TO PORT!".into()], 0);
        let mk = |now: u64| {
            let p = Detector::to_problem(&m[0].0, &m[0].1, "s");
            vec![Problem {
                key: p.key,
                server_id: p.server_id,
                def_id: p.def_id,
                category: p.category,
                title: p.title,
                severity: p.severity,
                explain: p.explain,
                cause: p.cause,
                steps: p.steps,
                fix: p.fix,
                params: p.params,
                evidence: p.evidence,
                first_seen: now,
                last_seen: now,
                count: 1,
                status: "open".into(),
            }]
        };
        let mut l = vec![];
        assert_eq!(Store::merge(&mut l, mk(1), 1).0.len(), 1);
        let (new, changed) = Store::merge(&mut l, mk(2), 2);
        assert!(new.is_empty() && !changed);
        l[0].status = "fixed".into();
        assert_eq!(Store::merge(&mut l, mk(9000), 9000).0.len(), 1);
        assert_eq!((l[0].count, l[0].first_seen, l[0].status.as_str()), (2, 1, "open"));
        l[0].status = "ignored".into();
        assert!(Store::merge(&mut l, mk(99_000), 99_000).0.is_empty());
    }
}
