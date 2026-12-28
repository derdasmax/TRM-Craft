//! Port eines Proxys. Velocity nimmt ihn als Startargument, BungeeCord und Waterfall lesen ihn aus `config.yml`.

use crate::servers::internal;
use std::fs;
use std::path::Path;
use trm_core::records::ServerRecord;
use trm_remote::protocol::ApiError;

/// Merkmal im Datensatz: TRM-Craft bestimmt den Port. Bei Proxys aus früheren Versionen gilt weiter, was in ihrer Konfiguration steht.
pub const OWN_PORT: &str = "ownPort";

/// Setzt den Port vor dem Start durch. Gibt zusätzliche Startargumente zurück.
pub fn apply_port(r: &ServerRecord, dir: &Path) -> Result<Vec<String>, ApiError> {
    if r.extra.get(OWN_PORT).and_then(serde_json::Value::as_bool) != Some(true) {
        return Ok(vec![]);
    }
    if r.loader == "velocity" {
        return Ok(vec!["--port".into(), r.port.to_string()]);
    }
    let f = dir.join("config.yml");
    let text = match fs::read_to_string(&f) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(internal(e)),
    };
    let next = with_port(&text, r.port);
    if next != text {
        crate::files::write_atomic(&f, next.as_bytes()).map_err(internal)?;
    }
    Ok(vec![])
}

/// Ändert den Port des ersten Listeners. Fehlt die Datei noch, reicht dieser eine Eintrag; den Rest ergänzt der Proxy beim Start.
fn with_port(text: &str, port: u16) -> String {
    if text.trim().is_empty() {
        return format!("listeners:\n- query_port: {port}\n  host: 0.0.0.0:{port}\n");
    }
    let mut done = false;
    let lines = text.split_inclusive('\n').map(|l| {
        let key = l.trim_start().trim_start_matches("- ").trim_start();
        let Some((head, tail)) = l.rsplit_once(':').filter(|_| !done && key.starts_with("host:")) else {
            return l.to_string();
        };
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            return l.to_string();
        }
        done = true;
        format!("{head}:{port}{}", &tail[digits..])
    });
    lines.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_the_listener() {
        assert!(with_port("", 25600).contains("host: 0.0.0.0:25600\n"));
        let t = "servers:\n  lobby:\n    address: localhost:25565\nlisteners:\n- query_port: 25577\n  host: 0.0.0.0:25577\n  motd: 'host: x:1'\nconnection_throttle: 4000\n";
        assert_eq!(with_port(t, 25600), t.replace("0.0.0.0:25577", "0.0.0.0:25600"));
        assert_eq!(with_port("- host: '0.0.0.0:1'\r\n", 2), "- host: '0.0.0.0:2'\r\n");
        assert_eq!(with_port("a: b\n", 2), "a: b\n");
    }
}
