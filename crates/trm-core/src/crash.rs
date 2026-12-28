//! Kurze Absturz-Erklärung für die Server-Karte (gleiche Regeln und Texte wie in der Electron-Version).
//! Die ausführliche Fehlererkennung mit Lösungen steckt in `trm-errors`.

use crate::logparse::{is_chat, parse_log_line, LogEvent};
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrashReport {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

const RULES: [(&str, &str, &str, &str); 6] = [
    (
        r"(?i)Address already in use|FAILED TO BIND TO PORT|Failed to bind to port",
        "port-in-use",
        "Der Port ist bereits belegt.",
        "Ein anderer Server oder ein anderes Programm nutzt diesen Port. Ändere den Port in den Server-Einstellungen.",
    ),
    (
        r"(?i)UnsupportedClassVersionError.*?(?:class file version (\d+)|has been compiled by)",
        "java-too-old",
        "Die Java-Version passt nicht zu dieser Server-Version.",
        "Erstelle den Server mit der gewünschten Minecraft-Version neu, dann wird die passende Java-Version geladen.",
    ),
    (
        r"(?i)java\.lang\.OutOfMemoryError|Could not reserve enough space|There is insufficient memory",
        "out-of-memory",
        "Dem Server ist der Arbeitsspeicher ausgegangen.",
        "Erhöhe den RAM in den Server-Einstellungen. Lass genug Speicher für das Betriebssystem frei.",
    ),
    (
        r"(?i)You need to agree to the EULA",
        "eula",
        "Die Minecraft-EULA wurde nicht akzeptiert.",
        "Erstelle den Server neu und akzeptiere die EULA im Assistenten.",
    ),
    (
        r"(?i)Invalid or corrupt jarfile|Unable to access jarfile",
        "corrupt-jar",
        "Die Server-Datei ist beschädigt.",
        "Erstelle den Server neu, damit die Server-Software erneut geladen wird.",
    ),
    (
        r"(?i)Incompatible mod set|Mod ([\w .\-]+) requires (?:version )?([^\s]+) of ([\w .\-]+)",
        "mod-incompatible",
        "Ein Mod ist mit dieser Version nicht kompatibel.",
        "Entferne oder aktualisiere den genannten Mod.",
    ),
];

fn rules() -> &'static Vec<(Regex, usize)> {
    static R: OnceLock<Vec<(Regex, usize)>> = OnceLock::new();
    R.get_or_init(|| {
        RULES
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Regex::new(r.0).ok().map(|x| (x, i)))
            .collect()
    })
}

/// Fehler, die ein Neustart nicht löst.
pub fn restart_is_pointless(kind: &str) -> bool {
    matches!(kind, "port-in-use" | "eula" | "corrupt-jar" | "java-too-old")
}

pub fn analyze(lines: &[String], code: Option<i32>) -> Option<CrashReport> {
    let last = lines[lines.len().saturating_sub(400)..].iter();
    let last: Vec<&str> = last.map(String::as_str).filter(|l| !is_chat(l)).collect();
    // Nach dem Hochfahren hat der Server seinen Port. Spätere Meldungen über belegte Ports stammen von Plugins und erklären den Absturz nicht.
    let up = lines.iter().any(|l| parse_log_line(l) == Some(LogEvent::Done));
    let own_port = |l: &str| l.contains("**** FAILED TO BIND TO PORT");
    let text = last.join("\n");
    for (re, i) in rules() {
        if RULES[*i].1 == "port-in-use" && up && !last.iter().any(|l| own_port(l)) {
            continue;
        }
        if let Some(c) = re.captures(&text) {
            let (_, kind, message, hint) = RULES[*i];
            let message = match (kind, c.get(1)) {
                ("mod-incompatible", Some(m)) => format!("Mod {} ist mit dieser Version nicht kompatibel.", m.as_str()),
                _ => message.to_string(),
            };
            return Some(CrashReport {
                kind: kind.into(),
                message,
                hint: Some(hint.into()),
            });
        }
    }
    match code {
        Some(0) => None,
        _ => Some(CrashReport {
            kind: "unknown".into(),
            message: format!(
                "Der Server wurde unerwartet beendet (Code {}).",
                code.map_or_else(|| "?".to_string(), |c| c.to_string())
            ),
            hint: Some("Sieh dir die letzten Zeilen der Konsole an.".into()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_reasons_and_unknown_code() {
        assert_eq!(rules().len(), RULES.len(), "ein Muster ist ungültig");
        let kind = |l: &str| analyze(&[l.to_string()], Some(1)).unwrap().kind;
        assert_eq!(kind("**** FAILED TO BIND TO PORT!"), "port-in-use");
        assert_eq!(kind("java.lang.OutOfMemoryError: Java heap space"), "out-of-memory");
        assert_eq!(kind("Error: Unable to access jarfile server.jar"), "corrupt-jar");
        assert_eq!(kind("x"), "unknown");
        assert!(analyze(&["Mod Foo requires version 2 of Bar".into()], Some(1))
            .unwrap()
            .message
            .contains("Foo"));
        assert!(analyze(&[], Some(0)).is_none());
        assert!(analyze(&[], None).is_some());
    }

    #[test]
    fn chat_and_plugins_do_not_explain_a_crash() {
        let kind = |l: &[&str]| {
            let l: Vec<String> = l.iter().map(|s| format!("[12:00:01 INFO]: {s}")).collect();
            analyze(&l, Some(1)).unwrap().kind
        };
        assert_eq!(kind(&["<Steve> Address already in use"]), "unknown");
        assert_eq!(kind(&["[Not Secure] <Steve> java.lang.OutOfMemoryError"]), "unknown");
        assert_eq!(kind(&["Done (3.1s)!", "[Votifier] Failed to bind to port 8192"]), "unknown");
        assert_eq!(kind(&["java.net.BindException: Address already in use"]), "port-in-use");
        assert_eq!(kind(&["Done (3.1s)!", "**** FAILED TO BIND TO PORT!"]), "port-in-use");
    }
}
