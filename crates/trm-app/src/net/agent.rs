//! Startet ein Hilfsprogramm (playit, cloudflared) als Kindprozess und liest seine Ausgabe zeilenweise.

use crate::http::{json_request, verify_sha_file, Http};
use regex::Regex;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use trm_platform::kill_process_tree;

fn clean(line: &str) -> String {
    static R: OnceLock<Option<Regex>> = OnceLock::new();
    let r = R.get_or_init(|| Regex::new(r"\x1b\[[\d;?]*[A-Za-z]").ok());
    r.as_ref().map_or(line.into(), |r| r.replace_all(line, "")).trim().to_string()
}

fn pump(from: impl Read, on_line: &(dyn Fn(&str) + Send + Sync)) {
    let mut rd = BufReader::new(from);
    let mut buf = Vec::new();
    // Bytes statt `lines()`: Ein ungültiges Zeichen darf das Lesen nicht beenden, sonst blockiert das Programm an voller Leitung.
    while rd.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
        let l = clean(&String::from_utf8_lossy(&buf));
        if !l.is_empty() {
            on_line(&l);
        }
        buf.clear();
    }
}

/// Startet das Programm. `on_line` bekommt jede Zeile ohne Farbcodes, `on_exit` den Rückgabewert, wenn es endet.
pub(crate) fn spawn(
    mut c: Command,
    on_line: impl Fn(&str) + Send + Sync + 'static,
    on_exit: impl FnOnce(Option<i32>) + Send + 'static,
) -> std::io::Result<u32> {
    trm_platform::background(&mut c, trm_platform::Class::Normal);
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (pid, out, err) = (child.id(), child.stdout.take(), child.stderr.take());
    let on_line = std::sync::Arc::new(on_line);
    let l2 = on_line.clone();
    let t = std::thread::spawn(move || {
        if let Some(e) = err {
            pump(e, l2.as_ref());
        }
    });
    std::thread::spawn(move || {
        if let Some(o) = out {
            pump(o, on_line.as_ref());
        }
        let code = child.wait().ok().and_then(|s| s.code());
        let _ = t.join();
        on_exit(code);
    });
    Ok(pid)
}

pub(crate) fn kill(pid: u32) {
    kill_process_tree(pid);
}

/// Lädt ein Programm aus der neuesten Veröffentlichung auf GitHub. `names`: erlaubte Dateinamen, der erste gewinnt.
/// Ohne passende Prüfsumme wird nichts ausgeführt.
pub(crate) fn fetch_release(http: &dyn Http, repo: &str, names: &[&str], dest: &Path, what: &str) -> Result<(), String> {
    fetch_asset(http, repo, "latest", &|n| names.iter().position(|x| *x == n), dest, what)
}

/// Wie [`fetch_release`] für eine bestimmte Veröffentlichung. `rank` bewertet die Dateinamen; die kleinste Zahl gewinnt.
pub(crate) fn fetch_asset(
    http: &dyn Http,
    repo: &str,
    release: &str,
    rank: &dyn Fn(&str) -> Option<usize>,
    dest: &Path,
    what: &str,
) -> Result<(), String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/{release}");
    let rel = json_request(http, "GitHub", "GET", &url, &[], None)?;
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let ranked = assets.iter().filter_map(|a| Some((rank(a["name"].as_str()?)?, a)));
    let hit = ranked.min_by_key(|(r, _)| *r).map(|(_, a)| a);
    let a = hit.ok_or_else(|| format!("Für dieses System wurde kein Programm „{what}“ gefunden."))?;
    let sum = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64);
    let sum = sum.ok_or_else(|| format!("GitHub nennt keine Prüfsumme für „{what}“. Die Datei wurde nicht geladen."))?;
    let file = a["browser_download_url"].as_str().unwrap_or("");
    // Erst prüfen, dann unter dem richtigen Namen ablegen: Ein Abbruch hinterlässt nie eine ungeprüfte Datei.
    let tmp = dest.with_extension("neu");
    http.download(file, &tmp, &mut |_, _| {})?;
    verify_sha_file(&tmp, sum)?;
    trm_platform::files::make_executable(&tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
}

pub(crate) fn exe_name(base: &str) -> String {
    format!("{base}{}", trm_platform::Os::current().exe_suffix())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    fn strips_colours() {
        assert_eq!(clean("\u{1b}[32mok\u{1b}[0m \r\n"), "ok");
    }

    #[test]
    fn a_wrong_or_missing_checksum_installs_nothing() {
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("x");
        let run = |digest: serde_json::Value| {
            let mut m = MockHttp::default();
            m.files.insert("https://h/x".into(), b"abc".to_vec());
            m.texts.insert(
                "https://api.github.com/repos/a/b/releases/latest".into(),
                json!({"assets":[{"name":"tool-1","browser_download_url":"https://h/x","digest":digest}]}).to_string(),
            );
            fetch_release(&m, "a/b", &["tool-2", "tool-1"], &dest, "Werkzeug")
        };
        assert!(run(json!(null)).unwrap_err().contains("Prüfsumme"));
        assert!(run(json!(format!("sha256:{}", "0".repeat(64)))).is_err());
        assert!(!dest.exists());
        run(json!(format!("sha256:{}", hex::encode(Sha256::digest(b"abc"))))).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
    }
}
