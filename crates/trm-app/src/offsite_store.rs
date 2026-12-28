//! Ablage für das zweite Backup-Ziel: Ordner (USB, Netzlaufwerk), WebDAV und S3. Dazu die Verschlüsselung.
//! Der Speicherort sieht nur zufällig wirkende Namen und verschlüsselte Bytes.

use crate::http::Http;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::Aes256Gcm;
use base64::Engine;
use hmac::{Hmac, Mac};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Alles liegt in diesem einen Ordner am Ziel.
pub(crate) const ROOT: &str = "TRM-Craft-Sicherung";

pub(crate) trait Store: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
    /// Dateien direkt in einem Ordner: Name und Größe.
    fn list(&self, dir: &str) -> Result<Vec<(String, u64)>, String>;
    /// Alle Blöcke unter `data/xx/`.
    fn blocks(&self) -> Result<Vec<(String, u64)>, String> {
        let mut v = Vec::new();
        for i in 0..=255u8 {
            v.extend(self.list(&format!("data/{i:02x}"))?);
        }
        Ok(v)
    }
}

// ---------- Ordner ----------

pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(path: &str) -> Result<Folder, String> {
        let p = PathBuf::from(path);
        if !p.is_absolute() {
            return Err("Wähle zuerst einen Ordner aus.".into());
        }
        // Nie selbst anlegen: Fehlt der Ordner, ist meist der Stick abgezogen, und die Sicherung landete auf der eigenen Platte.
        if !p.is_dir() {
            return Err(format!(
                "„{path}“ ist nicht erreichbar. Ist der USB-Stick oder das Netzlaufwerk angeschlossen?"
            ));
        }
        Ok(Folder(p.join(ROOT)))
    }
}

fn disk(e: std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::StorageFull => "Der Speicherort ist voll.".into(),
        K::PermissionDenied | K::ReadOnlyFilesystem => "Auf den Speicherort darf nicht geschrieben werden.".into(),
        _ => format!("Der Speicherort antwortet nicht mehr ({e}). Ist er noch angeschlossen?"),
    }
}

impl Store for Folder {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match fs::read(self.0.join(name)) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(disk(e)),
        }
    }
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap_or(&self.0)).map_err(disk)?;
        // Erst vollständig schreiben: Wird der Stick abgezogen, bleibt kein halber Block unter dem richtigen Namen.
        let tmp = p.with_extension("neu");
        let r = fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(data).and_then(|()| f.sync_data()))
            .and_then(|()| fs::rename(&tmp, &p));
        if r.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        r.map_err(disk)
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match fs::remove_file(self.0.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(disk(e)),
            _ => Ok(()),
        }
    }
    fn list(&self, dir: &str) -> Result<Vec<(String, u64)>, String> {
        let r = match fs::read_dir(self.0.join(dir)) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(disk(e)),
        };
        let mut v = Vec::new();
        for e in r {
            let e = e.map_err(disk)?;
            let m = e.metadata().map_err(disk)?;
            if m.is_file() {
                v.push((e.file_name().to_string_lossy().into_owned(), m.len()));
            }
        }
        Ok(v)
    }
}

// ---------- Netz ----------

/// Versucht es bei wackeliger Verbindung mehrmals.
fn call(
    http: &Arc<dyn Http>,
    method: &str,
    url: &str,
    h: &dyn Fn() -> Vec<(String, String)>,
    body: Option<&[u8]>,
) -> Result<(u16, Vec<u8>), String> {
    let mut wait = Duration::from_millis(500);
    for turn in 0.. {
        // Jedes Mal neu: Die Anmeldung bei S3 gilt nur für die aktuelle Uhrzeit.
        let head = h();
        let refs: Vec<(&str, &str)> = head.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let r = http.bytes(method, url, &refs, body);
        let again = match &r {
            Ok((c, _)) => *c == 429 || (500..=599).contains(c) && *c != 501 && *c != 507,
            Err(_) => true,
        };
        if !again || turn >= 3 {
            return r.map_err(|e| {
                if e.contains("erlaubt") {
                    e
                } else {
                    format!("Der Speicherort ist nicht erreichbar: {e}")
                }
            });
        }
        std::thread::sleep(wait);
        wait *= 3;
    }
    Err("Der Speicherort ist nicht erreichbar.".into())
}

fn refused(code: u16, what: &str) -> String {
    match code {
        401 | 403 => "Die Anmeldung wurde abgelehnt. Prüfe Benutzername, Passwort und Rechte.".into(),
        404 | 409 => format!("Den Ordner am Speicherort gibt es nicht ({what})."),
        301..=308 => "Die Adresse leitet auf eine andere weiter. Trage die endgültige Adresse ein.".into(),
        413 => "Der Speicherort nimmt so große Dateien nicht an.".into(),
        507 => "Der Speicherort ist voll.".into(),
        c => format!("Der Speicherort meldet Fehler {c} ({what})."),
    }
}

fn rx(cell: &'static OnceLock<Regex>, p: &str) -> &'static Regex {
    cell.get_or_init(|| match Regex::new(p) {
        Ok(r) => r,
        Err(e) => panic!("ungültiges eingebautes Muster {p}: {e}"),
    })
}

fn tag<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = block.find(&format!("<{name}>"))? + name.len() + 2;
    block[open..].find("</").map(|e| &block[open..open + e])
}

pub(crate) struct WebDav {
    http: Arc<dyn Http>,
    base: String,
    auth: String,
    made: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl WebDav {
    pub(crate) fn new(http: Arc<dyn Http>, url: &str, user: &str, pass: &str) -> WebDav {
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        WebDav {
            http,
            base: url.trim().trim_end_matches('/').to_string(),
            auth: format!("Basic {auth}"),
            made: std::sync::Mutex::default(),
        }
    }
    fn go(&self, method: &str, name: &str, extra: &[(&str, &str)], body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
        let url = format!("{}/{ROOT}/{name}", self.base);
        let h = || {
            let mut v = vec![("authorization".to_string(), self.auth.clone())];
            v.extend(extra.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string())));
            v
        };
        call(&self.http, method, &url, &h, body)
    }
    /// Legt die Ordner bis zu dieser Datei an.
    fn parents(&self, name: &str) -> Result<(), String> {
        let mut at = String::new();
        let dirs = name.rsplit_once('/').map_or("", |x| x.0);
        for d in std::iter::once("").chain(dirs.split('/').filter(|d| !d.is_empty())) {
            if !d.is_empty() {
                at = format!("{at}{d}/");
            }
            let mut m = crate::servers::lock(&self.made);
            if m.contains(&at) {
                continue;
            }
            match self.go("MKCOL", &at, &[], None)?.0 {
                // 405: gibt es schon.
                200..=299 | 405 => drop(m.insert(at.clone())),
                c => return Err(refused(c, "Ordner anlegen")),
            }
        }
        Ok(())
    }
}

impl Store for WebDav {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match self.go("GET", name, &[], None)? {
            (200, b) => Ok(Some(b)),
            (404 | 409, _) => Ok(None),
            (c, _) => Err(refused(c, "Lesen")),
        }
    }
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        self.parents(name)?;
        match self.go("PUT", name, &[("content-type", "application/octet-stream")], Some(data))?.0 {
            200..=299 => Ok(()),
            c => Err(refused(c, "Schreiben")),
        }
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match self.go("DELETE", name, &[], None)?.0 {
            200..=299 | 404 => Ok(()),
            c => Err(refused(c, "Löschen")),
        }
    }
    fn list(&self, dir: &str) -> Result<Vec<(String, u64)>, String> {
        static BLOCK: OnceLock<Regex> = OnceLock::new();
        static HREF: OnceLock<Regex> = OnceLock::new();
        static SIZE: OnceLock<Regex> = OnceLock::new();
        let ask =
            br#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getcontentlength/><d:resourcetype/></d:prop></d:propfind>"#;
        let (c, b) = self.go(
            "PROPFIND",
            &format!("{dir}/"),
            &[("depth", "1"), ("content-type", "application/xml")],
            Some(ask),
        )?;
        match c {
            207 => {}
            404 | 409 => return Ok(vec![]),
            c => return Err(refused(c, "Auflisten")),
        }
        let t = String::from_utf8_lossy(&b);
        let block = rx(&BLOCK, r"(?s)<(?:\w+:)?response[ >].*?</(?:\w+:)?response>");
        let href = rx(&HREF, r"(?s)<(?:\w+:)?href[^>]*>\s*([^<]+?)\s*</");
        let size = rx(&SIZE, r"(?s)<(?:\w+:)?getcontentlength[^>]*>\s*(\d+)\s*</");
        Ok(block
            .find_iter(&t)
            .filter_map(|m| {
                // Ordner haben am Ende einen Schrägstrich oder sind als Sammlung markiert.
                let h = href.captures(m.as_str())?.get(1)?.as_str();
                if h.ends_with('/') || m.as_str().contains("collection") {
                    return None;
                }
                let n = size.captures(m.as_str()).and_then(|c| c.get(1)?.as_str().parse().ok()).unwrap_or(0);
                Some((h.rsplit('/').next()?.to_string(), n))
            })
            .collect())
    }
}

pub(crate) struct S3 {
    pub(crate) http: Arc<dyn Http>,
    /// `https://s3.eu-central-1.amazonaws.com` oder die Adresse eines anderen Anbieters.
    pub(crate) endpoint: String,
    pub(crate) bucket: String,
    pub(crate) region: String,
    pub(crate) key: String,
    pub(crate) secret: String,
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    match <Hmac<Sha256> as Mac>::new_from_slice(key) {
        Ok(mut m) => {
            m.update(data);
            m.finalize().into_bytes().to_vec()
        }
        // HMAC nimmt Schlüssel jeder Länge an.
        Err(_) => Vec::new(),
    }
}

/// AWS Signature Version 4 für eine Anfrage ohne weitere Kopfzeilen.
struct Sign<'a> {
    method: &'a str,
    host: &'a str,
    path: &'a str,
    query: &'a str,
    region: &'a str,
    key: &'a str,
    secret: &'a str,
    /// `20130524T000000Z`
    time: &'a str,
    hash: &'a str,
}

fn sigv4(s: &Sign<'_>) -> String {
    let day = s.time.get(..8).unwrap_or("");
    let names = "host;x-amz-content-sha256;x-amz-date";
    let canon = format!(
        "{}\n{}\n{}\nhost:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n\n{names}\n{}",
        s.method, s.path, s.query, s.host, s.hash, s.time, s.hash
    );
    let scope = format!("{day}/{}/s3/aws4_request", s.region);
    let text = format!("AWS4-HMAC-SHA256\n{}\n{scope}\n{}", s.time, hex::encode(Sha256::digest(canon)));
    let mut k = hmac(format!("AWS4{}", s.secret).as_bytes(), day.as_bytes());
    for part in [s.region, "s3", "aws4_request"] {
        k = hmac(&k, part.as_bytes());
    }
    let sig = hex::encode(hmac(&k, text.as_bytes()));
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={names},Signature={sig}",
        s.key
    )
}

impl S3 {
    fn go(&self, method: &str, name: &str, query: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
        let base = self.endpoint.trim().trim_end_matches('/');
        let (host, pre) = base
            .split_once("://")
            .map_or((base, ""), |(_, r)| r.split_once('/').unwrap_or((r, "")));
        let pre = if pre.is_empty() { String::new() } else { format!("/{pre}") };
        let file = if name.is_empty() {
            String::new()
        } else {
            format!("/{ROOT}/{name}")
        };
        let path = format!("{pre}/{}{file}", self.bucket);
        let scheme = if base.starts_with("http://") { "http" } else { "https" };
        let url = format!("{scheme}://{host}{path}{}{query}", if query.is_empty() { "" } else { "?" });
        let hash = hex::encode(Sha256::digest(body.unwrap_or(b"")));
        // Standard-Ports stehen nicht in der Kopfzeile „Host“.
        let host = host.strip_suffix(if scheme == "https" { ":443" } else { ":80" }).unwrap_or(host);
        let h = || {
            let time = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            let auth = sigv4(&Sign {
                method,
                host,
                path: &path,
                query,
                region: &self.region,
                key: &self.key,
                secret: &self.secret,
                time: &time,
                hash: &hash,
            });
            vec![
                ("authorization".into(), auth),
                ("x-amz-date".into(), time),
                ("x-amz-content-sha256".into(), hash.clone()),
            ]
        };
        call(&self.http, method, &url, &h, body)
    }
    fn fail(c: u16, b: &[u8], what: &str) -> String {
        let t = String::from_utf8_lossy(b);
        match tag(&t, "Code").unwrap_or("") {
            "NoSuchBucket" => "Diesen Bucket gibt es nicht. Prüfe den Namen und die Region.".into(),
            "SignatureDoesNotMatch" | "InvalidAccessKeyId" => "Der Zugangsschlüssel stimmt nicht.".into(),
            "RequestTimeTooSkewed" => {
                "Die Uhr dieses PCs geht falsch. Stelle sie richtig, sonst lehnt der Speicher die Anmeldung ab.".into()
            }
            "AuthorizationHeaderMalformed" | "PermanentRedirect" => "Die Region stimmt nicht.".into(),
            _ => refused(c, what),
        }
    }
    fn all(&self, prefix: &str) -> Result<Vec<(String, u64)>, String> {
        static KEY: OnceLock<Regex> = OnceLock::new();
        let item = rx(&KEY, r"(?s)<Contents>.*?</Contents>");
        let (mut out, mut token) = (Vec::new(), String::new());
        loop {
            // Die Angaben müssen für die Signatur alphabetisch sortiert sein.
            let next = if token.is_empty() {
                String::new()
            } else {
                format!("continuation-token={}&", enc(&token))
            };
            let q = format!("{next}list-type=2&prefix={}", enc(&format!("{ROOT}/{prefix}")));
            let (c, b) = self.go("GET", "", &q, None)?;
            if c != 200 {
                return Err(Self::fail(c, &b, "Auflisten"));
            }
            let t = String::from_utf8_lossy(&b);
            for m in item.find_iter(&t) {
                if let (Some(k), Some(n)) = (tag(m.as_str(), "Key"), tag(m.as_str(), "Size")) {
                    out.push((k.rsplit('/').next().unwrap_or("").to_string(), n.parse().unwrap_or(0)));
                }
            }
            match tag(&t, "NextContinuationToken") {
                Some(n) if tag(&t, "IsTruncated") == Some("true") => token = n.replace("&amp;", "&"),
                _ => return Ok(out),
            }
        }
    }
}

/// Wie AWS es für die Signatur verlangt: alles außer `A–Z a–z 0–9 - . _ ~` kodieren.
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Store for S3 {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        match self.go("GET", name, "", None)? {
            (200, b) => Ok(Some(b)),
            (404, b) if !String::from_utf8_lossy(&b).contains("NoSuchBucket") => Ok(None),
            (c, b) => Err(Self::fail(c, &b, "Lesen")),
        }
    }
    fn put(&self, name: &str, data: &[u8]) -> Result<(), String> {
        match self.go("PUT", name, "", Some(data))? {
            (200..=299, _) => Ok(()),
            (c, b) => Err(Self::fail(c, &b, "Schreiben")),
        }
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match self.go("DELETE", name, "", None)? {
            (200..=299 | 404, _) => Ok(()),
            (c, b) => Err(Self::fail(c, &b, "Löschen")),
        }
    }
    fn list(&self, dir: &str) -> Result<Vec<(String, u64)>, String> {
        self.all(&format!("{dir}/"))
    }
    fn blocks(&self) -> Result<Vec<(String, u64)>, String> {
        self.all("data/")
    }
}

// ---------- Verschlüsselung ----------

const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Neuer Wiederherstellungs-Schlüssel: 30 gut lesbare Zeichen (150 Bit) in Fünfergruppen.
pub(crate) fn new_key() -> Result<String, String> {
    let mut b = [0u8; 30];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    let c: Vec<u8> = b.iter().map(|b| ALPHABET[usize::from(b & 31)]).collect();
    Ok(c.chunks(5)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-"))
}

/// Eingabe von Hand: Groß/klein, Leerzeichen und Striche sind egal.
pub(crate) fn clean_key(s: &str) -> Option<String> {
    let c: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'-')
        .map(|b| b.to_ascii_uppercase())
        .collect();
    (c.len() == 30 && c.iter().all(|b| ALPHABET.contains(b))).then(|| {
        c.chunks(5)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join("-")
    })
}

pub(crate) struct Crypt {
    cipher: Aes256Gcm,
    id: Vec<u8>,
}

impl Crypt {
    /// Der Schlüssel ist zufällig und lang genug; ein langsames Passwortverfahren ist nicht nötig.
    pub(crate) fn new(key: &str, salt: &str) -> Result<Crypt, String> {
        let k = |what: &str| hmac(key.as_bytes(), format!("trm-craft {what} {salt}").as_bytes());
        Ok(Crypt {
            cipher: Aes256Gcm::new_from_slice(&k("inhalt")).map_err(|e| e.to_string())?,
            id: k("name"),
        })
    }

    /// Name eines Blocks: gleich bei gleichem Inhalt, ohne den Schlüssel nicht zu erraten.
    pub(crate) fn name(&self, plain: &[u8]) -> String {
        hex::encode(&hmac(&self.id, plain)[..16])
    }

    /// Packt und verschlüsselt. `name` ist mit gesichert: Vertauschte Dateien fallen auf.
    pub(crate) fn seal(&self, name: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
        let mut z = flate2::write::ZlibEncoder::new(vec![1u8], flate2::Compression::fast());
        z.write_all(plain).map_err(|e| e.to_string())?;
        let mut msg = z.finish().map_err(|e| e.to_string())?;
        if msg.len() > plain.len() {
            msg = [&[0u8], plain].concat();
        }
        let mut nonce = [0u8; 12];
        getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
        let p = Payload {
            msg: &msg,
            aad: name.as_bytes(),
        };
        let c = self
            .cipher
            .encrypt(&nonce.into(), p)
            .map_err(|_| "Verschlüsseln fehlgeschlagen.".to_string())?;
        Ok([&nonce[..], &c].concat())
    }

    pub(crate) fn open(&self, name: &str, data: &[u8]) -> Result<Vec<u8>, String> {
        let broken = || "Die Daten sind beschädigt oder der Schlüssel passt nicht.".to_string();
        let (n, c) = data.split_at_checked(12).ok_or_else(broken)?;
        let nonce: [u8; 12] = n.try_into().map_err(|_| broken())?;
        let p = Payload {
            msg: c,
            aad: name.as_bytes(),
        };
        let msg = self.cipher.decrypt(&nonce.into(), p).map_err(|_| broken())?;
        match msg.split_first() {
            Some((0, r)) => Ok(r.to_vec()),
            Some((1, r)) => {
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(r).read_to_end(&mut out).map_err(|_| broken())?;
                Ok(out)
            }
            _ => Err(broken()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader};
    use std::sync::Mutex;

    pub(crate) type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

    /// Kleiner Speicher-Server für Tests: versteht genug WebDAV und S3.
    pub(crate) fn serve() -> (String, Files) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (url, files) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(BTreeMap::new())));
        let f = files.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let f = f.clone();
                std::thread::spawn(move || answer(s, &f));
            }
        });
        (url, files)
    }

    fn answer(s: std::net::TcpStream, files: &Mutex<BTreeMap<String, Vec<u8>>>) -> Option<()> {
        let mut r = BufReader::new(s.try_clone().ok()?);
        loop {
            let mut line = String::new();
            r.read_line(&mut line).ok().filter(|n| *n > 0)?;
            let (method, path) = line
                .split_once(' ')
                .map(|(m, r)| (m.to_string(), r.split(' ').next().unwrap_or("").to_string()))?;
            let (mut len, mut auth) = (0usize, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).ok()?;
                let h = h.trim().to_string();
                if h.is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':')?;
                match k.to_lowercase().as_str() {
                    "content-length" => len = v.trim().parse().ok()?,
                    "authorization" => auth = v.trim().to_string(),
                    _ => {}
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).ok()?;
            let mut m = files.lock().unwrap();
            let (p, q) = path.split_once('?').unwrap_or((&path, ""));
            let (code, out) = if !auth.starts_with("AWS4") && auth != "Basic bWF4OmdlaGVpbQ==" {
                (401, vec![])
            } else {
                match method.as_str() {
                    "GET" if !q.is_empty() => {
                        let pre = q.rsplit("prefix=").next()?.replace("%2F", "/");
                        let hits = m.iter().filter(|(k, _)| k.starts_with(&format!("{p}/{pre}")));
                        let x: String = hits
                            .map(|(k, v)| format!("<Contents><Key>{}</Key><Size>{}</Size></Contents>", &k[p.len() + 1..], v.len()))
                            .collect();
                        (
                            200,
                            format!("<ListBucketResult><IsTruncated>false</IsTruncated>{x}</ListBucketResult>").into_bytes(),
                        )
                    }
                    "GET" => m.get(p).map_or((404, vec![]), |b| (200, b.clone())),
                    "PUT" => {
                        m.insert(p.to_string(), body);
                        (201, vec![])
                    }
                    "DELETE" => {
                        m.remove(p);
                        (204, vec![])
                    }
                    "MKCOL" => (405, vec![]),
                    "PROPFIND" => {
                        let x: String = m
                            .iter()
                            .filter(|(k, _)| k.strip_prefix(p).is_some_and(|r| !r.contains('/')))
                            .map(|(k, v)| {
                                format!(
                                    "<d:response><d:href>{k}</d:href><d:getcontentlength>{}</d:getcontentlength></d:response>",
                                    v.len()
                                )
                            })
                            .collect();
                        (
                            207,
                            format!("<d:multistatus><d:response><d:href>{p}</d:href></d:response>{x}</d:multistatus>").into_bytes(),
                        )
                    }
                    _ => (400, vec![]),
                }
            };
            drop(m);
            let mut w = &s;
            write!(w, "HTTP/1.1 {code} X\r\ncontent-length: {}\r\n\r\n", out.len()).ok()?;
            w.write_all(&out).ok()?;
        }
    }

    /// Beispiel aus der Dokumentation von AWS, mit unseren drei Kopfzeilen nachgerechnet.
    #[test]
    fn signature_follows_the_aws_steps() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let s = sigv4(&Sign {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com",
            path: "/",
            query: "list-type=2&prefix=J",
            region: "us-east-1",
            key: "AKIAIOSFODNN7EXAMPLE",
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            time: "20130524T000000Z",
            hash: empty,
        });
        assert!(s.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders=host;x-amz-content-sha256;x-amz-date,Signature="));
        // Dieselbe Rechnung mit „max-keys=2&prefix=J“ steht so in der Anleitung von AWS.
        let doc = sigv4(&Sign {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com",
            path: "/",
            query: "max-keys=2&prefix=J",
            region: "us-east-1",
            key: "AKIAIOSFODNN7EXAMPLE",
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            time: "20130524T000000Z",
            hash: empty,
        });
        assert!(
            doc.ends_with("34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"),
            "{doc}"
        );
    }

    #[test]
    fn crypt_hides_and_protects() {
        let k = new_key().unwrap();
        assert_eq!(clean_key(&k.to_lowercase().replace('-', " ")).unwrap(), k);
        assert!(clean_key("ABC").is_none());
        let c = Crypt::new(&k, "s").unwrap();
        let text = b"Minecraft ".repeat(100);
        let s = c.seal("a", &text).unwrap();
        assert!(s.len() < text.len() && !s.windows(9).any(|w| w == b"Minecraft"));
        assert_eq!(c.open("a", &s).unwrap(), text);
        assert!(c.open("b", &s).is_err(), "vertauschter Name");
        let mut bad = s.clone();
        bad[20] ^= 1;
        assert!(c.open("a", &bad).is_err());
        assert!(Crypt::new(&new_key().unwrap(), "s").unwrap().open("a", &s).is_err());
        assert_eq!(c.name(b"x"), Crypt::new(&k, "s").unwrap().name(b"x"));
        assert_ne!(c.name(b"x"), Crypt::new(&k, "t").unwrap().name(b"x"));
    }

    #[test]
    fn all_three_places_behave_alike() {
        let d = tempfile::tempdir().unwrap();
        let (url, _files) = serve();
        let http: Arc<dyn Http> = Arc::new(crate::http::UreqHttp);
        let stores: Vec<Box<dyn Store>> = vec![
            Box::new(Folder::new(d.path().to_str().unwrap()).unwrap()),
            Box::new(WebDav::new(http.clone(), &format!("{url}/dav/"), "max", "geheim")),
            Box::new(S3 {
                http: http.clone(),
                endpoint: url.clone(),
                bucket: "b".into(),
                region: "r".into(),
                key: "k".into(),
                secret: "s".into(),
            }),
        ];
        for (i, s) in stores.iter().enumerate() {
            assert_eq!(s.get("repo.json").unwrap(), None, "{i}");
            s.put("data/ab/ab12", b"eins").unwrap();
            s.put("snaps/x.kopf", b"zwei!").unwrap();
            assert_eq!(s.get("data/ab/ab12").unwrap().as_deref(), Some(&b"eins"[..]));
            assert_eq!(s.blocks().unwrap(), [("ab12".to_string(), 4)], "{i}");
            assert_eq!(s.list("snaps").unwrap(), [("x.kopf".to_string(), 5)]);
            s.delete("snaps/x.kopf").unwrap();
            assert!(s.list("snaps").unwrap().is_empty() && s.delete("snaps/x.kopf").is_ok());
        }
        assert!(Folder::new(d.path().join("weg").to_str().unwrap())
            .err()
            .unwrap()
            .contains("angeschlossen"));
        let wrong = WebDav::new(http, &url, "max", "falsch").get("x").unwrap_err();
        assert!(wrong.contains("Anmeldung"), "{wrong}");
    }
}
