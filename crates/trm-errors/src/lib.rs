//! Error-Assistent: erkennt bekannte Minecraft-, Java-, Mod- und Systemfehler im Server-Log und erklärt sie auf Deutsch.
//! Die Datenbank ist dieselbe JSON-Datei wie in der Electron-Version (`packages/servers/errors/db.json`), damit sie nur einmal gepflegt wird.

use fancy_regex::{Regex, RegexBuilder};

/// Die Datenbank nutzt JavaScript-Muster mit Vorausschau (`(?!…)`), die `regex` nicht kennt. `fancy-regex` kann sie; das Rückverfolgungs-Limit verhindert endloses Rechnen.
const BACKTRACK_LIMIT: usize = 200_000;

fn compile(p: &str) -> Option<Regex> {
    RegexBuilder::new(&format!("(?i){p}")).backtrack_limit(BACKTRACK_LIMIT).build().ok()
}
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const BUILTIN_JSON: &str = include_str!("../../../packages/servers/errors/db.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    Error,
    Warn,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDef {
    pub id: String,
    pub category: String,
    pub title: String,
    pub severity: Severity,
    pub patterns: Vec<String>,
    #[serde(default, rename = "paramPatterns")]
    pub param_patterns: BTreeMap<String, String>,
    pub explain: String,
    pub cause: String,
    pub steps: Vec<String>,
    #[serde(default)]
    pub fix: Option<Fix>,
    /// Beispielzeile, die genau diesen Fehler enthält (ein Test prüft jede Zeile der Datenbank damit).
    pub sample: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDb {
    pub version: String,
    #[serde(default)]
    pub date: String,
    pub entries: Vec<ErrorDef>,
}

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("Die Fehlerdatenbank ist kein gültiges JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Die Fehlerdatenbank ist unvollständig (zu wenige Einträge).")]
    TooSmall,
    #[error("Das Muster „{0}“ in „{1}“ lässt sich nicht übersetzen oder ist zu lang.")]
    BadPattern(String, String),
}

/// Nimmt eine (heruntergeladene) Datenbank nur an, wenn sie vollständig und gültig ist.
pub fn parse_error_db(json: &str) -> Result<ErrorDb, DbError> {
    let db = known_db(json)?;
    for e in &db.entries {
        for p in e.patterns.iter().chain(e.param_patterns.values()) {
            if compile(p).is_none() {
                return Err(DbError::BadPattern(p.clone(), e.id.clone()));
            }
        }
    }
    Ok(db)
}

/// Liest eine Datenbank, deren Muster schon einmal geprüft wurden (eingebaut oder beim Herunterladen).
/// Das Übersetzen aller Muster dauert zu lange, um es bei jedem Start der App zu wiederholen.
pub fn known_db(json: &str) -> Result<ErrorDb, DbError> {
    let db: ErrorDb = serde_json::from_str(json)?;
    if db.entries.len() < 10 {
        return Err(DbError::TooSmall);
    }
    let long = |e: &ErrorDef| e.patterns.iter().chain(e.param_patterns.values()).find(|p| p.len() >= 600).cloned();
    match db.entries.iter().find_map(|e| long(e).map(|p| (p, e.id.clone()))) {
        Some((p, id)) => Err(DbError::BadPattern(p, id)),
        None => Ok(db),
    }
}

pub fn builtin_db() -> Result<ErrorDb, DbError> {
    known_db(BUILTIN_JSON)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Match {
    pub id: String,
    pub params: BTreeMap<String, String>,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
    pub fix: Option<Fix>,
    pub params: BTreeMap<String, String>,
    pub evidence: Vec<Evidence>,
}

struct Compiled {
    rx: Vec<Regex>,
    prx: Vec<(String, Regex)>,
}

/// Die Fehlerdatenbank mit übersetzten Mustern: einmal bauen, beliebig oft suchen.
/// Übersetzt wird erst bei der ersten Suche. Das spart Zeit beim Start der App und Speicher, solange kein Server läuft.
pub struct Detector {
    db: Vec<ErrorDef>,
    patterns: OnceLock<Patterns>,
}

struct Patterns {
    compiled: Vec<Compiled>,
    ansi: Regex,
}

/// Allgemeine Treffer treten zurück, sobald ein genauerer Fehler gefunden wurde.
const GENERIC: [&str; 3] = ["crash-generic", "exit-code", "connection-reset"];

fn base_name(n: &str) -> &str {
    n.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn default_for(key: &str) -> &'static str {
    match key {
        "mod" => "eine Mod",
        "dep" => "die fehlende Abhängigkeit",
        "plugin" => "ein Plugin",
        "port" => "der Port",
        "need" => "eine andere Version",
        "have" => "die aktuelle Version",
        "file" => "die Datei",
        "arg" => "das Argument",
        "ms" => "mehrere",
        "code" => "ungleich 0",
        "stage" => "dem Start",
        _ => "?",
    }
}

fn fill(text: &str, params: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if after[..end].chars().all(|c| c.is_alphanumeric() || c == '_') && end > 0 => {
                let key = &after[..end];
                match params.get(key) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(default_for(key)),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

impl Detector {
    pub fn new(db: ErrorDb) -> Detector {
        Detector {
            db: db.entries,
            patterns: OnceLock::new(),
        }
    }

    fn patterns(&self) -> &Patterns {
        self.patterns.get_or_init(|| Patterns {
            compiled: self
                .db
                .iter()
                .map(|def| Compiled {
                    rx: def.patterns.iter().filter_map(|p| compile(p)).collect(),
                    prx: def
                        .param_patterns
                        .iter()
                        .filter_map(|(k, p)| compile(p).map(|r| (k.clone(), r)))
                        .collect(),
                })
                .collect(),
            // Farb- und Steuercodes der Konsole entfernen.
            ansi: compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap_or_else(unreachable_regex),
        })
    }

    pub fn builtin() -> Result<Detector, DbError> {
        Ok(Detector::new(builtin_db()?))
    }

    pub fn entry_count(&self) -> usize {
        self.db.len()
    }

    /// Sucht Fehler in Logzeilen (neueste zuletzt). Zeilen vor `from` dienen nur als Zusammenhang für Werte
    /// (z. B. den Namen einer Mod), lösen aber selbst keinen Fund aus.
    pub fn detect(&self, lines: &[String], from: usize) -> Vec<(ErrorDef, Match)> {
        let Patterns { compiled, ansi } = self.patterns();
        let clean: Vec<String> = lines.iter().map(|l| ansi.replace_all(l, "").into_owned()).collect();
        let text = clean.join("\n");
        let mut out: Vec<(ErrorDef, Match)> = Vec::new();
        for (def, c) in self.db.iter().zip(compiled) {
            let mut evidence = Vec::new();
            let mut params: BTreeMap<String, String> = BTreeMap::new();
            for (i, line) in clean.iter().enumerate().skip(from) {
                for r in &c.rx {
                    let Ok(Some(caps)) = r.captures(line) else { continue };
                    if evidence.len() < 3 {
                        evidence.push(Evidence {
                            line: i,
                            text: line.chars().take(400).collect(),
                        });
                    }
                    for name in r.capture_names().flatten() {
                        if let Some(v) = caps.name(name) {
                            let key = base_name(name).to_string();
                            if !v.as_str().trim().is_empty() && !params.contains_key(&key) {
                                params.insert(key, v.as_str().trim().to_string());
                            }
                        }
                    }
                    break;
                }
            }
            if evidence.is_empty() {
                continue;
            }
            for (k, r) in &c.prx {
                if let Some(v) = r.captures(&text).ok().flatten().and_then(|m| m.get(1)) {
                    if !params.contains_key(k) {
                        params.insert(k.clone(), v.as_str().trim().to_string());
                    }
                }
            }
            out.push((
                def.clone(),
                Match {
                    id: def.id.clone(),
                    params,
                    evidence,
                },
            ));
        }
        let specific = out.iter().any(|(d, _)| !GENERIC.contains(&d.id.as_str()));
        let has_crash = out.iter().any(|(d, _)| d.id == "crash-generic");
        // Der Fehlercode allein sagt wenig: Gibt es einen Crash-Report oder eine genaue Ursache, tritt er zurück.
        out.retain(|(d, _)| !(specific && GENERIC.contains(&d.id.as_str())) && !(has_crash && d.id == "exit-code"));
        out.sort_by_key(|(d, _)| d.severity);
        out
    }

    /// Macht aus einem Treffer ein anzeigbares Problem (Texte mit den erkannten Werten ausgefüllt).
    pub fn to_problem(def: &ErrorDef, m: &Match, server_id: &str) -> Problem {
        let p = &m.params;
        let first = ["mod", "dep", "plugin", "port", "file"]
            .iter()
            .find_map(|k| p.get(*k))
            .cloned()
            .unwrap_or_default();
        let key = format!("{}|{}", def.id, first).to_lowercase();
        let fix = def.fix.as_ref().map(|f| {
            let mut args = f.args.clone();
            args.extend(p.clone());
            Fix {
                kind: f.kind.clone(),
                label: fill(&f.label, p),
                args,
            }
        });
        Problem {
            key,
            server_id: server_id.to_string(),
            def_id: def.id.clone(),
            category: def.category.clone(),
            title: def.title.clone(),
            severity: def.severity,
            explain: fill(&def.explain, p),
            cause: fill(&def.cause, p),
            steps: def.steps.iter().map(|s| fill(s, p)).collect(),
            fix,
            params: p.clone(),
            evidence: m.evidence.clone(),
        }
    }
}

/// Wird nie erreicht: Das feste Muster oben ist gültig. Die Funktion verhindert nur `unwrap` im normalen Ablauf.
fn unreachable_regex() -> Regex {
    Regex::new("a").unwrap_or_else(|_| std::process::abort())
}

#[cfg(test)]
mod tests;
