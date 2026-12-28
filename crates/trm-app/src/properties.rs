//! `server.properties` lesen und ändern: Kommentare und Reihenfolge bleiben erhalten.

use crate::files::write_atomic;
use std::collections::BTreeMap;
use std::path::Path;

/// Inhalt und ob er in der alten Kodierung Latin-1 vorliegt (so schreiben ihn ältere Server und Editoren unter Windows).
fn load(p: &Path) -> std::io::Result<(String, bool)> {
    match std::fs::read(p) {
        Ok(b) => Ok(match String::from_utf8(b) {
            Ok(t) => (t, false),
            Err(e) => (e.as_bytes().iter().map(|b| char::from(*b)).collect(), true),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((String::new(), false)),
        Err(e) => Err(e),
    }
}

/// Liest die Datei. Fehlt sie, ist sie leer; jeder andere Fehler wird gemeldet, sonst gingen beim Speichern alle Werte verloren.
pub fn read(p: &Path) -> std::io::Result<String> {
    load(p).map(|(t, _)| t)
}

/// Ändert Werte in der Datei. Sie ist danach entweder ganz neu oder unverändert, auch bei vollem Datenträger. Die Kodierung bleibt.
pub fn set(p: &Path, values: &[(String, String)]) -> Result<(), String> {
    let (old, latin) = load(p).map_err(|e| format!("{} ist nicht lesbar: {e}", p.display()))?;
    let new = update(&old, values)?;
    let bytes = if latin {
        new.chars().map(|c| u8::try_from(c).ok()).collect()
    } else {
        None
    };
    write_atomic(p, &bytes.unwrap_or_else(|| new.into_bytes())).map_err(|e| format!("{} ließ sich nicht speichern: {e}", p.display()))
}

pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for raw in text.replace('\r', "").split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

fn key_ok(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Setzt Werte in einer bestehenden Datei oder hängt sie an. Zeilenumbrüche in Werten und ungültige Schlüssel sind verboten.
pub fn update(text: &str, values: &[(String, String)]) -> Result<String, String> {
    for (k, v) in values {
        if !key_ok(k) {
            return Err(format!("Ungültiger Schlüssel: {k}"));
        }
        if v.contains('\n') || v.contains('\r') {
            return Err(format!("Ungültiger Wert für {k}"));
        }
    }
    let mut pending: Vec<(String, String)> = values.to_vec();
    let mut lines: Vec<String> = text
        .replace('\r', "")
        .split('\n')
        .map(|raw| {
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                return raw.to_string();
            }
            let Some((k, _)) = t.split_once('=') else { return raw.to_string() };
            let key = k.trim();
            match pending.iter().position(|(pk, _)| pk == key) {
                Some(i) => {
                    let (k, v) = pending.remove(i);
                    format!("{k}={v}")
                }
                None => raw.to_string(),
            }
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    for (k, v) in pending {
        lines.push(format!("{k}={v}"));
    }
    Ok(format!("{}\n", lines.join("\n")))
}

/// PocketMine speichert die Schwierigkeit als Zahl; ein Wort würde es als „friedlich“ lesen.
pub fn pocketmine_difficulty(v: &str, to_number: bool) -> String {
    const NAMES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];
    let hit = if to_number {
        NAMES.iter().position(|n| *n == v).map(|i| i.to_string())
    } else {
        v.trim().parse::<usize>().ok().and_then(|i| NAMES.get(i)).map(|n| n.to_string())
    };
    hit.unwrap_or_else(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(a: &[(&str, &str)]) -> Vec<(String, String)> {
        a.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
    }

    #[test]
    fn parses_ignoring_comments() {
        let m = parse("#c\r\nserver-port=25565\nmotd = Hallo = Welt\n\n!x\nkaputt\n");
        assert_eq!(m["server-port"], "25565");
        assert_eq!(m["motd"], "Hallo = Welt");
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn updates_in_place_and_appends() {
        let t = update(
            "# Kopf\nserver-port=25565\nmotd=alt\n",
            &kv(&[("motd", "neu"), ("max-players", "8")]),
        )
        .unwrap();
        assert_eq!(t, "# Kopf\nserver-port=25565\nmotd=neu\nmax-players=8\n");
    }

    #[test]
    fn old_encoding_keeps_all_values() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("server.properties");
        std::fs::write(&p, b"level-name=alt\nmotd=Gr\xfc\xdfe\n").unwrap();
        assert_eq!(parse(&read(&p).unwrap())["motd"], "Grüße");
        set(&p, &kv(&[("server-port", "25570")])).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"level-name=alt\nmotd=Gr\xfc\xdfe\nserver-port=25570\n");
        // Was Latin-1 nicht kennt, macht die Datei zu UTF-8, ohne etwas zu verlieren.
        set(&p, &kv(&[("motd", "Größe ⭐")])).unwrap();
        assert_eq!(read(&p).unwrap(), "level-name=alt\nmotd=Größe ⭐\nserver-port=25570\n");
        // Nicht lesbar ist nicht dasselbe wie leer.
        assert!(read(d.path()).is_err() && set(d.path(), &[]).is_err());
        assert_eq!(read(&d.path().join("fehlt")).unwrap(), "");
    }

    /// Eine zweite Verknüpfung auf die alte Datei zeigt, ob sie an Ort und Stelle gekürzt oder als Ganzes ersetzt wird.
    #[test]
    fn a_failed_write_can_not_empty_the_file() {
        let d = tempfile::tempdir().unwrap();
        let (p, old) = (d.path().join("server.properties"), d.path().join("alt"));
        std::fs::write(&p, "motd=a\n").unwrap();
        std::fs::hard_link(&p, &old).unwrap();
        set(&p, &kv(&[("motd", "b")])).unwrap();
        assert_eq!((read(&p).unwrap(), read(&old).unwrap()), ("motd=b\n".into(), "motd=a\n".into()));
    }

    #[test]
    fn rejects_injection() {
        assert!(update("", &kv(&[("a b", "1")])).is_err());
        assert!(update("", &kv(&[("motd", "x\nop-permission-level=4")])).is_err());
        assert!(update("", &kv(&[("motd", "x\ry")])).is_err());
    }
}
