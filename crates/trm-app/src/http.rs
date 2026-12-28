//! Netzzugriff mit klaren Grenzen: nur https (und 127.0.0.1 für Tests), Zeitlimits, Prüfsummen, atomare Downloads.

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;
use trm_loaders::Fetch;

pub trait Http: Send + Sync {
    fn get_text(&self, url: &str) -> Result<String, String>;
    /// Beliebige Anfrage. Auch Fehlercodes sind eine Antwort: `(Status, Text)`.
    fn request(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String>;
    /// Lädt nach `dest` (erst in eine `.part`-Datei, dann umbenennen). `progress(gelesen, gesamt)`.
    fn download(&self, url: &str, dest: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String>;
    /// Anfrage an ein Gerät im Heimnetz (Router). Andere Adressen sind verboten, Weiterleitungen werden nicht befolgt.
    fn lan(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String>;
    /// Wie `request`, aber mit rohen Bytes in beide Richtungen und Zeit für langsame Leitungen. Auch für Speicher im Heimnetz.
    fn bytes(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String>;
}

/// Router nennen Adressen in ihren Antworten. Wir folgen nur unverschlüsselten Adressen im Heimnetz (Schutz vor untergeschobenen Zielen).
pub fn lan_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let ip = host.rsplit_once(':').map_or(host, |(h, _)| h);
    ip.parse().is_ok_and(crate::sys::is_lan)
}

pub struct UreqHttp;

fn allowed(url: &str) -> bool {
    // „http://127.0.0.1.beispiel.de“ darf nicht als lokal durchgehen: Nach der Adresse muss Port oder Pfad kommen.
    url.starts_with("https://") || url.strip_prefix("http://127.0.0.1").is_some_and(|r| r.starts_with([':', '/']))
}

/// Bei https-Adressen sind auch Weiterleitungen nur auf https erlaubt.
fn config(url: &str) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .https_only(url.starts_with("https://"))
        .timeout_connect(Some(Duration::from_secs(15)))
        // Zertifikate des Betriebssystems (Windows-Zertifikatspeicher, /etc/ssl): so funktionieren auch Firmen-Proxys und Virenscanner mit eigener Zertifizierungsstelle.
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent("TRM-Craft/2.0")
}

/// Für kurze Antworten: Nach `limit` ist Schluss.
fn agent(url: &str, limit: Duration) -> ureq::Agent {
    config(url).timeout_global(Some(limit)).build().into()
}

/// Für große Dateien: Abgebrochen wird nur, wenn so lange gar nichts mehr ankommt. Eine langsame Leitung darf Stunden brauchen.
fn download_agent(url: &str, stall: Duration) -> ureq::Agent {
    let c = config(url).timeout_recv_response(Some(stall)).timeout_per_read(Some(stall));
    c.build().into()
}

const SHORT: Duration = Duration::from_secs(60);

fn part_of(dest: &Path) -> std::path::PathBuf {
    let mut n = dest.file_name().unwrap_or_default().to_os_string();
    n.push(".part");
    dest.with_file_name(n)
}

fn send(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    limit: Duration,
) -> Result<(u16, String), String> {
    let mut b = ureq::http::Request::builder().method(method).uri(url);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let read = |r: Result<ureq::http::Response<ureq::Body>, ureq::Error>| -> Result<(u16, String), String> {
        let mut r = r.map_err(|e| e.to_string())?;
        let code = r.status().as_u16();
        let text = r.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string();
        text.map(|t| (code, t)).map_err(|e| e.to_string())
    };
    macro_rules! go {
        ($body:expr) => {{
            let r = b.body($body).map_err(|e| e.to_string())?;
            let r = agent
                .configure_request(r)
                .http_status_as_error(false)
                .timeout_global(Some(limit))
                .build();
            read(agent.run(r))
        }};
    }
    match body {
        Some(t) => go!(t.to_string()),
        None => go!(()),
    }
}

impl Http for UreqHttp {
    fn get_text(&self, url: &str) -> Result<String, String> {
        if !allowed(url) {
            return Err(format!("Adresse nicht erlaubt (nur https): {url}"));
        }
        let mut r = agent(url, SHORT).get(url).call().map_err(|e| e.to_string())?;
        r.body_mut()
            .with_config()
            .limit(32 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| e.to_string())
    }

    fn request(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String> {
        if !allowed(url) {
            return Err(format!("Adresse nicht erlaubt (nur https): {url}"));
        }
        send(&agent(url, SHORT), method, url, headers, body, SHORT)
    }

    fn lan(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String> {
        if !lan_url(url) {
            return Err("Die Adresse des Routers liegt nicht im lokalen Netz.".into());
        }
        // Ohne Proxy: Der Router steht im Heimnetz.
        let a = ureq::Agent::config_builder().max_redirects(0).proxy(None).build().into();
        send(&a, method, url, headers, body, Duration::from_secs(5))
    }

    fn bytes(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
        let c = if allowed(url) {
            config(url)
        } else if lan_url(url) {
            ureq::Agent::config_builder()
                .proxy(None)
                .timeout_connect(Some(Duration::from_secs(10)))
        } else {
            return Err("Erlaubt sind nur Adressen mit https, im Heimnetz auch http.".into());
        };
        // Weiterleitungen würden die Anmeldung an eine fremde Adresse schicken.
        let a: ureq::Agent = c
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(300)))
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .build()
            .into();
        let mut b = ureq::http::Request::builder().method(method).uri(url);
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let r = match body {
            Some(d) => a.run(b.body(d).map_err(|e| e.to_string())?),
            None => a.run(b.body(()).map_err(|e| e.to_string())?),
        };
        let mut r = r.map_err(|e| e.to_string())?;
        let code = r.status().as_u16();
        let v = r.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec();
        v.map(|v| (code, v)).map_err(|e| e.to_string())
    }

    fn download(&self, url: &str, dest: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
        if !allowed(url) {
            return Err(format!("Adresse nicht erlaubt (nur https): {url}"));
        }
        fetch(&download_agent(url, SHORT), url, dest, progress)
    }
}

fn fetch(agent: &ureq::Agent, url: &str, dest: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
    let mut r = agent.get(url).call().map_err(|e| e.to_string())?;
    let total = r.body().content_length();
    // An den ganzen Namen anhängen: `a.jar` und `a.zip` dürfen sich keine Zwischendatei teilen.
    let part = part_of(dest);
    if let Some(p) = dest.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let result = (|| -> Result<(), String> {
        let mut out = fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut rd = r.body_mut().as_reader();
        let (mut buf, mut done) = (vec![0u8; 64 * 1024], 0u64);
        loop {
            let n = rd.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done, total);
        }
        out.flush().map_err(|e| e.to_string())?;
        if total.is_some_and(|t| t != done) {
            return Err("Der Download wurde unvollständig beendet.".into());
        }
        Ok(())
    })();
    match result {
        Ok(()) => fs::rename(&part, dest).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

/// Prozentkodierung für Teile einer Adresse (wie `encodeURIComponent`).
pub fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Anfrage mit JSON-Antwort. `who` steht in der Fehlermeldung.
pub fn json_request(
    http: &dyn Http,
    who: &str,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let mut h = vec![("accept", "application/json")];
    h.extend_from_slice(headers);
    let text = body.map(ToString::to_string);
    if text.is_some() {
        h.push(("content-type", "application/json"));
    }
    let (code, t) = http
        .request(method, url, &h, text.as_deref())
        .map_err(|_| format!("{who} ist gerade nicht erreichbar. Prüfe deine Internetverbindung."))?;
    if !(200..300).contains(&code) {
        return Err(format!("{who} hat die Anfrage abgelehnt ({code})."));
    }
    serde_json::from_str(&t).map_err(|_| format!("Die Antwort von {who} ist nicht lesbar."))
}

/// Brücke zu `trm-loaders`.
pub struct HttpFetch<'a>(pub &'a dyn Http);
impl Fetch for HttpFetch<'_> {
    fn get(&self, url: &str) -> Result<String, String> {
        self.0.get_text(url)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algo {
    /// Nur für Purpur (dessen Schnittstelle liefert nichts Besseres); der Weg dorthin ist durch https geschützt.
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

pub fn file_hash(path: &Path, algo: Algo) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    macro_rules! run {
        ($h:expr) => {{
            let mut h = $h;
            loop {
                let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex::encode(h.finalize())
        }};
    }
    Ok(match algo {
        Algo::Md5 => run!(Md5::new()),
        Algo::Sha1 => run!(Sha1::new()),
        Algo::Sha256 => run!(Sha256::new()),
        Algo::Sha512 => run!(Sha512::new()),
    })
}

/// Prüft die Datei; bei falscher Summe wird sie gelöscht (nie eine unbekannte Datei als Server behalten).
pub fn verify_file(path: &Path, algo: Algo, expected: &str) -> Result<(), String> {
    let actual = file_hash(path, algo)?;
    if actual.eq_ignore_ascii_case(expected.trim()) {
        Ok(())
    } else {
        let _ = fs::remove_file(path);
        Err(format!(
            "Die Prüfsumme stimmt nicht (erwartet {expected}, berechnet {actual}). Die Datei wurde verworfen."
        ))
    }
}

/// Prüft eine heruntergeladene Datei gegen SHA-256.
pub fn verify_sha_file(path: &Path, expected: &str) -> Result<(), String> {
    verify_file(path, Algo::Sha256, expected)
}

/// Attrappe für Tests (auch aus Integrationstests nutzbar).
pub mod testing {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    type Hook = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

    /// Attrappe: feste Antworten für Texte, feste Bytes für Downloads.
    #[derive(Default)]
    pub struct MockHttp {
        /// Wird vor jeder Antwort mit der Adresse gerufen, z. B. um einen Download aufzuhalten.
        pub hook: Option<Hook>,
        pub texts: BTreeMap<String, String>,
        pub files: BTreeMap<String, Vec<u8>>,
        /// Antworten der Reihe nach (vor `texts`): „METHODE Adresse“ → (Status, Text). Die letzte bleibt stehen.
        pub queue: Mutex<BTreeMap<String, Vec<(u16, String)>>>,
        pub log: std::sync::Arc<Mutex<Vec<String>>>,
    }
    impl MockHttp {
        fn call_hook(&self, url: &str) {
            if let Some(h) = &self.hook {
                h(url);
            }
        }
    }
    impl Http for MockHttp {
        fn get_text(&self, url: &str) -> Result<String, String> {
            self.call_hook(url);
            self.log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(url.to_string());
            self.texts.get(url).cloned().ok_or_else(|| format!("404 {url}"))
        }
        /// Antworten liegen in `texts` unter „METHODE Adresse“; der Inhalt der Anfrage steht im Protokoll.
        fn request(&self, method: &str, url: &str, _: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String> {
            self.call_hook(url);
            let key = format!("{method} {url}");
            self.log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(format!("{key} {}", body.unwrap_or("")));
            let mut q = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(v) = q.get_mut(&key).filter(|v| !v.is_empty()) {
                return Ok(if v.len() > 1 { v.remove(0) } else { v[0].clone() });
            }
            let hit = self.texts.get(&key).or_else(|| self.texts.get(url).filter(|_| method == "GET"));
            Ok(hit.map_or_else(|| (404, String::new()), |t| (200, t.clone())))
        }
        fn lan(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Result<(u16, String), String> {
            self.request(method, url, headers, body)
        }
        fn bytes(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
            // Der Testserver läuft auf diesem PC: echte Anfragen.
            UreqHttp.bytes(method, url, headers, body)
        }
        fn download(&self, url: &str, dest: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), String> {
            self.call_hook(url);
            self.log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(url.to_string());
            let b = self.files.get(url).ok_or_else(|| format!("404 {url}"))?;
            progress(b.len() as u64 / 2, Some(b.len() as u64));
            progress(b.len() as u64, Some(b.len() as u64));
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::write(dest, b).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn hashes_and_verifies() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a");
        fs::write(&f, b"abc").unwrap();
        assert_eq!(file_hash(&f, Algo::Sha1).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert!(verify_file(&f, Algo::Sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").is_ok());
        assert!(verify_file(&f, Algo::Sha256, "00").is_err());
        assert!(!f.exists(), "falsche Datei muss gelöscht werden");
    }

    #[test]
    fn refuses_plain_http_to_the_internet() {
        let d = tempfile::tempdir().unwrap();
        assert!(UreqHttp.get_text("http://example.com/x").is_err());
        assert!(UreqHttp
            .download("http://example.com/x", &d.path().join("x"), &mut |_, _| {})
            .is_err());
        assert!(UreqHttp.get_text("file:///etc/passwd").is_err());
    }

    #[test]
    fn lan_requests_stay_at_home() {
        for ok in ["http://192.168.1.1:49000/d.xml", "http://10.0.0.1/x", "http://172.16.0.1"] {
            assert!(lan_url(ok), "{ok}");
        }
        for no in [
            "https://192.168.1.1/x",
            "http://8.8.8.8/x",
            "http://127.0.0.1/x",
            "http://192.168.1.1.beispiel.de/x",
            "http://192.168.1.1@beispiel.de/x",
        ] {
            assert!(!lan_url(no), "{no}");
            assert!(UreqHttp.lan("GET", no, &[], None).is_err());
        }
    }

    fn serve_once(body: Vec<u8>, lie_about_length: bool) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut tmp = [0u8; 2048];
                let _ = s.read(&mut tmp);
                let len = if lie_about_length { body.len() + 100 } else { body.len() };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
                let _ = s.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/f")
    }

    #[test]
    fn download_writes_atomically_and_reports_progress() {
        let d = tempfile::tempdir().unwrap();
        let url = serve_once(vec![7u8; 200_000], false);
        let dest = d.path().join("sub/file.bin");
        let mut last = 0;
        UreqHttp.download(&url, &dest, &mut |done, _| last = done).unwrap();
        assert_eq!(fs::metadata(&dest).unwrap().len(), 200_000);
        assert_eq!(last, 200_000);
        assert!(!part_of(&dest).exists());
    }

    #[test]
    fn truncated_download_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let url = serve_once(vec![1u8; 1000], true);
        let dest = d.path().join("file.bin");
        assert!(UreqHttp.download(&url, &dest, &mut |_, _| {}).is_err());
        assert!(!dest.exists() && !part_of(&dest).exists());
    }

    /// Tröpfelt die Datei, dauert sie länger als das Limit und kommt trotzdem an. Steht die Leitung still, ist nach dem Limit Schluss.
    #[test]
    fn only_a_stalled_download_is_given_up() {
        let serve = |stall: bool| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0u8; 2048]);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n");
                for i in 0..8 {
                    std::thread::sleep(Duration::from_millis(if stall && i == 4 { 6000 } else { 250 }));
                    let _ = s.write_all(b"x");
                }
            });
            format!("http://127.0.0.1:{port}/f")
        };
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("f");
        let limit = Duration::from_millis(1000);
        let url = serve(false);
        fetch(&download_agent(&url, limit), &url, &dest, &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(&dest).unwrap().len(), 8);
        let (url, t) = (serve(true), std::time::Instant::now());
        assert!(fetch(&download_agent(&url, limit), &url, &dest, &mut |_, _| {}).is_err());
        assert!(t.elapsed() < Duration::from_secs(4));
        // Kurze Anfragen haben weiter ein festes Ende.
        let url = serve(false);
        assert!(fetch(&agent(&url, limit), &url, &dest, &mut |_, _| {}).is_err());
    }

    #[test]
    fn get_text_reads_local_server() {
        let url = serve_once(b"hallo".to_vec(), false);
        assert_eq!(UreqHttp.get_text(&url).unwrap(), "hallo");
    }
}
