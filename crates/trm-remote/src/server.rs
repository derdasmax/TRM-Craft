//! Der API-Server: REST und WebSocket. Im Tunnel-Modus lauscht er nur auf 127.0.0.1, im Direktmodus mit TLS auf allen Adressen.

use crate::devices::{sha_hex, Attempt, Device, Devices, Pairing, Session, Sessions};
use crate::guard::{authorize_remote, event_role, GuardConfig, Role};
use crate::protocol::{ApiError, ErrorCode, MIN_PROTOCOL_VERSION, PROTOCOL_VERSION};
use crate::uploads::{Begin, End, UploadHost, Uploads};
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};

const BASE: &str = "/api/v1";
const CHUNK: usize = 1_048_576;
const MAX_CHUNK: usize = 8 * CHUNK;
const MAX_JSON: usize = 4 * CHUNK;
/// So viele Nachrichten dürfen auf einen langsamen Browser warten. Danach wird er getrennt und verbindet sich neu.
const QUEUE: usize = 2048;
/// Befehle je WebSocket: So viele laufen gleichzeitig, und so viele dürfen insgesamt offen sein.
const RUNNING: usize = 16;
const OPEN: usize = 64;
/// So lange darf der eigene, gerade beendete Server seinen Port noch festhalten.
const PORT_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct Config {
    pub enabled: bool,
    pub direct: bool,
    pub port: u16,
    pub origins: Vec<String>,
    pub public_host: String,
    pub max_role: Role,
}

pub struct Info {
    pub app_version: String,
    pub device_name: String,
}

/// Die Seite der App.
pub trait Backend: UploadHost {
    fn config(&self) -> Config;
    fn info(&self) -> Info;
    /// Führt einen bereits geprüften Befehl aus. Darf dauern.
    fn exec(&self, command: &str, args: Value) -> Result<Value, ApiError>;
    fn summaries(&self) -> Value;
    /// Geräte, Sitzungen oder Verbindungen haben sich geändert.
    fn changed(&self);
    /// Ein freigegebenes Modpack: die Seite oder (`file`) die Datei dazu.
    fn pack(&self, _token: &str, _file: bool) -> Option<crate::share::Pack> {
        None
    }
}

/// Zertifikat und Schlüssel als PEM.
pub struct Tls {
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

enum Out {
    Text(String),
    Log(String, String),
    Close(u16),
}

struct Conn {
    tx: mpsc::Sender<Out>,
    device: String,
    session: String,
    role: Role,
    events: HashSet<String>,
    servers: Option<HashSet<String>>,
}

struct Live {
    port: u16,
    handle: axum_server::Handle<SocketAddr>,
    ticker: tokio::task::JoinHandle<()>,
}

pub struct Server {
    me: Weak<Server>,
    b: Arc<dyn Backend>,
    second: Duration,
    devices: Mutex<Devices>,
    sessions: Mutex<Sessions>,
    pairing: Mutex<Pairing>,
    pub uploads: Arc<Uploads>,
    conns: Mutex<HashMap<u64, Conn>>,
    next: AtomicU64,
    buckets: Mutex<HashMap<String, (u32, Instant)>>,
    live: Mutex<Option<Live>>,
    /// Zuletzt freigegebener Port und wann das war.
    freed: Mutex<Option<(u16, Instant)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    d.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

struct Fail(ApiError, Option<u64>);

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Fail {
        Fail(e, None)
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let mut v = json!(self.0);
        if let Some(n) = self.1 {
            v["received"] = n.into();
        }
        let s = StatusCode::from_u16(self.0.code.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (s, Json(v)).into_response()
    }
}

type Reply = Result<Json<Value>, Fail>;
type Body = Result<Bytes, BytesRejection>;
type S = State<Arc<Server>>;

fn err(c: ErrorCode, m: &str) -> Fail {
    ApiError::new(c, m).into()
}

fn bad() -> Fail {
    err(ErrorCode::InvalidArgs, "Ungültige Anfrage.")
}

fn raw(b: Body) -> Result<Bytes, Fail> {
    b.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            err(ErrorCode::TooLarge, "Die Anfrage ist zu groß.")
        } else {
            bad()
        }
    })
}

fn parse<T: serde::de::DeserializeOwned>(b: Body) -> Result<T, Fail> {
    serde_json::from_slice(&raw(b)?).map_err(|_| bad())
}

fn bearer(h: &HeaderMap) -> Option<&str> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

/// Hinter dem Tunnel kommt jede Verbindung von 127.0.0.1; dann nennt Cloudflare die echte Adresse.
fn client_ip(a: &SocketAddr, h: &HeaderMap) -> String {
    let cf = h.get("cf-connecting-ip").and_then(|v| v.to_str().ok());
    match cf {
        Some(ip) if a.ip().is_loopback() && ip.len() < 64 => ip.to_string(),
        _ => a.ip().to_string(),
    }
}

fn id_ok(s: &str) -> bool {
    (4..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

/// Arbeit, die die Festplatte oder einen Server braucht, gehört nicht auf die Netzwerk-Fäden.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, ApiError> + Send + 'static) -> Result<T, Fail> {
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(Fail::from),
        Err(_) => Err(err(ErrorCode::Internal, "Interner Fehler.")),
    }
}

impl Server {
    pub fn new(devices: PathBuf, uploads: &std::path::Path, b: Arc<dyn Backend>, uh: Arc<dyn UploadHost>, second: Duration) -> Arc<Server> {
        Arc::new_cyclic(|me| Server {
            me: me.clone(),
            b,
            second,
            devices: Mutex::new(Devices::open(devices)),
            sessions: Mutex::default(),
            pairing: Mutex::default(),
            uploads: Arc::new(Uploads::open(uploads, uh)),
            conns: Mutex::default(),
            next: AtomicU64::new(1),
            buckets: Mutex::default(),
            live: Mutex::default(),
            freed: Mutex::default(),
        })
    }

    pub fn devices(&self) -> MutexGuard<'_, Devices> {
        lock(&self.devices)
    }
    pub fn sessions(&self) -> MutexGuard<'_, Sessions> {
        lock(&self.sessions)
    }
    pub fn pairing(&self) -> MutexGuard<'_, Pairing> {
        lock(&self.pairing)
    }

    /// Der Port, auf dem der Server gerade lauscht.
    pub fn port(&self) -> Option<u16> {
        lock(&self.live).as_ref().map(|l| l.port)
    }

    // ---------- Start und Stopp ----------

    pub fn start(&self, rt: &tokio::runtime::Handle, tls: Option<Tls>) -> Result<u16, String> {
        self.stop();
        let c = self.b.config();
        if !c.enabled {
            return Err("Fernzugriff ist ausgeschaltet.".into());
        }
        let tls = match (c.direct, tls) {
            (true, None) => return Err("Für den Direktmodus ist ein Zertifikat nötig.".into()),
            (true, Some(t)) => Some(tls_config(&t)?),
            (false, _) => None,
        };
        let ip = if c.direct { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
        let l = self.bind(ip, c.port).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                format!("Port {} ist schon belegt. Wähle einen anderen Port.", c.port)
            } else {
                format!("Der Fernzugriff konnte nicht starten: {e}")
            }
        })?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let me = self.me.upgrade().ok_or("Die App wird beendet.")?;
        let app = router(me).into_make_service_with_connect_info::<SocketAddr>();
        let handle = axum_server::Handle::new();
        let h = handle.clone();
        rt.spawn(async move {
            macro_rules! serve {
                ($s:expr) => {{
                    let mut s = $s;
                    // Wer eine Verbindung öffnet und keine Anfrage schickt, wird getrennt.
                    s.http_builder()
                        .http1()
                        .timer(hyper_util::rt::TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(15));
                    s.handle(h).serve(app).await
                }};
            }
            match tls {
                Some(t) => match axum_server::from_tcp_rustls(l, t) {
                    Ok(s) => serve!(s),
                    Err(e) => Err(e),
                },
                None => match axum_server::from_tcp(l) {
                    Ok(s) => serve!(s),
                    Err(e) => Err(e),
                },
            }
        });
        let (me, every) = (self.me.clone(), self.second * 15);
        let ticker = rt.spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let Some(s) = me.upgrade() else { return };
                s.snapshot();
            }
        });
        *lock(&self.live) = Some(Live { port, handle, ticker });
        Ok(port)
    }

    /// Der alte Server schließt seinen Port erst kurz nach `stop`. Bei einem Neustart auf demselben Port darauf warten.
    fn bind(&self, ip: Ipv4Addr, port: u16) -> std::io::Result<std::net::TcpListener> {
        let own = |at: Instant| at.elapsed() < PORT_WAIT;
        loop {
            match std::net::TcpListener::bind((ip, port)) {
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && lock(&self.freed).is_some_and(|(p, at)| p == port && own(at)) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                r => return r,
            }
        }
    }

    pub fn stop(&self) {
        let Some(l) = lock(&self.live).take() else { return };
        *lock(&self.freed) = Some((l.port, Instant::now()));
        l.ticker.abort();
        for (_, c) in lock(&self.conns).drain() {
            let _ = c.tx.try_send(Out::Close(1001));
        }
        l.handle.graceful_shutdown(Some(Duration::from_secs(1)));
    }

    // ---------- Prüfungen ----------

    fn host_allowed(host: &str, c: &Config) -> bool {
        let h = host.to_lowercase();
        // Port abschneiden, ohne eine IPv6-Adresse zu zerlegen.
        let h = match h.rsplit_once(':') {
            Some((a, p)) if p.bytes().all(|b| b.is_ascii_digit()) && !p.is_empty() => a,
            _ => &h,
        };
        ["127.0.0.1", "localhost", "[::1]"].contains(&h)
            || (!c.public_host.is_empty() && h == c.public_host.to_lowercase())
            // Ohne festen Namen schützt im Direktmodus das Zertifikat.
            || (c.direct && c.public_host.is_empty() && !h.is_empty())
    }

    fn limit(&self, key: String, max: u32) -> Result<(), Fail> {
        let mut b = lock(&self.buckets);
        let t = Instant::now();
        if b.len() > 10_000 {
            b.retain(|_, v| v.1 > t);
        }
        let e = b.entry(key).or_insert((0, t + Duration::from_secs(60)));
        if e.1 <= t {
            *e = (0, t + Duration::from_secs(60));
        }
        e.0 += 1;
        if e.0 > max {
            return Err(err(ErrorCode::RateLimited, "Zu viele Anfragen."));
        }
        Ok(())
    }

    fn session(&self, h: &HeaderMap) -> Result<Session, Fail> {
        let s = bearer(h).and_then(|t| self.sessions().verify(t, now())).ok_or_else(|| {
            err(
                ErrorCode::Unauthorized,
                "Sitzung fehlt oder ist abgelaufen. Hole mit dem Geräte-Token eine neue.",
            )
        })?;
        self.limit(format!("s:{}", s.id), 1500)?;
        Ok(s)
    }

    fn device(&self, h: &HeaderMap) -> Result<Device, Fail> {
        let d = bearer(h)
            .and_then(|t| self.devices().verify(t, now()))
            .ok_or_else(|| err(ErrorCode::Unauthorized, "Geräte-Token fehlt oder ist ungültig."))?;
        self.limit(format!("d:{}", d.id), 600)?;
        Ok(d)
    }

    fn uploader(&self, h: &HeaderMap) -> Result<Session, Fail> {
        let s = self.session(h)?;
        if s.perms.upload {
            Ok(s)
        } else {
            Err(err(ErrorCode::NoPermission, "Dieses Gerät hat kein Upload-Recht."))
        }
    }

    fn exec(&self, role: Role, command: &str, args: Value) -> Result<Value, ApiError> {
        let c = self.b.config();
        let cfg = GuardConfig {
            enabled: c.enabled,
            max_role: c.max_role,
        };
        authorize_remote(command, &args, role, cfg)?;
        self.b.exec(command, args)
    }

    // ---------- Verbundene Browser ----------

    fn send(&self, id: u64, c: &Conn, o: Out, dead: &mut Vec<u64>) {
        if c.tx.try_send(o).is_err() {
            dead.push(id);
        }
    }

    fn drop_conns(&self, ids: &[u64]) {
        let mut all = lock(&self.conns);
        for i in ids {
            all.remove(i);
        }
    }

    fn snapshot(&self) {
        if lock(&self.conns).is_empty() {
            return;
        }
        let m = json!({ "type": "snapshot", "at": now(), "servers": self.b.summaries() }).to_string();
        let mut dead = vec![];
        for (i, c) in &*lock(&self.conns) {
            self.send(*i, c, Out::Text(m.clone()), &mut dead);
        }
        self.drop_conns(&dead);
    }

    /// Leitet Ereignisse der App an die Browser weiter, die sie abonniert haben (`servers.event` bekommen alle).
    pub fn forward(&self, event: &str, p: &Value) {
        if lock(&self.conns).is_empty() {
            return;
        }
        let min = event_role(event);
        // Eine nachträglich gesenkte Obergrenze gilt auch hier. Für Logzeilen und Status spart das die Abfrage.
        if min > Role::Viewer && min > self.b.config().max_role {
            return;
        }
        let all = lock(&self.conns);
        if all.is_empty() {
            return;
        }
        let basic = event == "servers.event";
        let sid = p.as_str().or(p["id"].as_str());
        let mut dead = vec![];
        let mut text = None;
        for (i, c) in &*all {
            let other = c.servers.as_ref().zip(sid).is_some_and(|(s, id)| !s.contains(id));
            if c.role < min || (!basic && (!c.events.contains(event) || other)) {
                continue;
            }
            let o = if event == "servers.log" {
                Out::Log(sid.unwrap_or_default().into(), p["line"].as_str().unwrap_or_default().into())
            } else {
                let t = text.get_or_insert_with(|| json!({ "type": "event", "event": event, "payload": p }).to_string());
                Out::Text(t.clone())
            };
            self.send(*i, c, o, &mut dead);
        }
        drop(all);
        self.drop_conns(&dead);
    }

    /// Beendet alle Sitzungen und Verbindungen eines Geräts.
    pub fn close_device(&self, id: &str) {
        self.sessions().revoke_device(id);
        self.close_conns(|c| c.device == id);
    }

    fn close_conns(&self, which: impl Fn(&Conn) -> bool) {
        for c in lock(&self.conns).values().filter(|c| which(c)) {
            let _ = c.tx.try_send(Out::Close(4401));
        }
    }
}

fn tls_config(t: &Tls) -> Result<axum_server::tls_rustls::RustlsConfig, String> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let no = |e: &dyn std::fmt::Display| format!("Zertifikat oder Schlüssel ist ungültig: {e}");
    let certs: Vec<_> = CertificateDer::pem_slice_iter(&t.cert)
        .collect::<Result<_, _>>()
        .map_err(|e| no(&e))?;
    let key = PrivateKeyDer::from_pem_slice(&t.key).map_err(|e| no(&e))?;
    let mut c = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| no(&e))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| no(&e))?;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(axum_server::tls_rustls::RustlsConfig::from_config(Arc::new(c)))
}

fn router(s: Arc<Server>) -> Router {
    let nothing = || async { err(ErrorCode::NotFound, "Unbekannter Pfad.") };
    let packs = crate::share::nested(s.b.clone());
    Router::new()
        .nest_service("/pack", packs)
        .route(&format!("{BASE}/info"), get(info))
        .route(&format!("{BASE}/pair"), post(pair))
        .route(&format!("{BASE}/sessions"), post(sessions))
        .route(&format!("{BASE}/sessions/current"), delete(logout))
        .route(&format!("{BASE}/me"), get(me))
        .route(&format!("{BASE}/cmd"), post(cmd))
        .route(&format!("{BASE}/uploads"), post(upload_begin))
        .route(
            &format!("{BASE}/uploads/{{id}}"),
            put(upload_chunk)
                .layer(DefaultBodyLimit::max(MAX_CHUNK))
                .get(upload_status)
                .delete(upload_cancel),
        )
        .route(&format!("{BASE}/uploads/{{id}}/finish"), post(upload_finish))
        .route(&format!("{BASE}/ws"), any(ws))
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .layer(DefaultBodyLimit::max(MAX_JSON))
        .layer(axum::middleware::from_fn_with_state(s.clone(), gate))
        .with_state(s)
}

/// Läuft vor jeder Anfrage: eingeschaltet? richtiger Host? freigegebene Webseite?
async fn gate(State(s): S, req: Request, next: Next) -> Response {
    let c = s.b.config();
    let h = req.headers();
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let origin = h.get(header::ORIGIN).cloned();
    let known = |o: &HeaderValue| o.to_str().is_ok_and(|o| c.origins.iter().any(|x| x == o));
    let allowed = origin.as_ref().is_none_or(known);
    let mut r = if !c.enabled {
        err(ErrorCode::Disabled, "Fernzugriff ist ausgeschaltet.").into_response()
    } else if !Server::host_allowed(host, &c) {
        err(ErrorCode::HostNotAllowed, "Unerwarteter Host.").into_response()
    } else if !allowed {
        err(
            ErrorCode::OriginNotAllowed,
            "Diese Origin ist nicht freigegeben. Trage sie in der App unter Fernzugriff ein.",
        )
        .into_response()
    } else {
        let mut r = if req.method() == Method::OPTIONS {
            let v = [
                (header::ACCESS_CONTROL_ALLOW_METHODS, "GET,POST,PUT,DELETE,OPTIONS"),
                (header::ACCESS_CONTROL_ALLOW_HEADERS, "authorization,content-type"),
                (header::ACCESS_CONTROL_MAX_AGE, "600"),
            ];
            (StatusCode::NO_CONTENT, v).into_response()
        } else {
            next.run(req).await
        };
        if let Some(o) = origin {
            r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
            r.headers_mut().insert(header::VARY, HeaderValue::from_static("Origin"));
        }
        r
    };
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    r
}

async fn info(State(s): S) -> Json<Value> {
    let i = s.b.info();
    Json(
        json!({ "name": "TRM-Craft", "appVersion": i.app_version, "protocolVersion": PROTOCOL_VERSION, "minProtocolVersion": MIN_PROTOCOL_VERSION, "deviceName": i.device_name, "tunnel": !s.b.config().direct }),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairReq {
    code: String,
    site_name: Option<String>,
}

/// Die Webseite schickt den Code, den die App anzeigt, und bekommt dafür ihr Geräte-Token.
async fn pair(State(s): S, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap, b: Body) -> Reply {
    let ip = client_ip(&a, &h);
    s.limit(format!("pair:{ip}"), 30)?;
    let r: PairReq = parse(b)?;
    let code_ok = (4..=24).contains(&r.code.len()) && r.code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !code_ok || r.site_name.as_ref().is_some_and(|n| n.chars().count() > 80) {
        return Err(bad());
    }
    let tried = s.pairing().attempt(&r.code, &ip, now());
    let perms = match tried {
        Attempt::Ok(p) => p,
        Attempt::Limited => return Err(err(ErrorCode::RateLimited, "Zu viele Fehlversuche. Warte einige Minuten.")),
        Attempt::Wrong => return Err(err(ErrorCode::Unauthorized, "Der Code ist falsch oder abgelaufen.")),
    };
    let site = h.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let name = r.site_name.as_deref().unwrap_or("Webseite");
    let max = s.b.config().max_role;
    let added = s.devices().add(name, perms, max, site, now());
    let (d, token) = added.map_err(|e| err(ErrorCode::Internal, &e))?;
    s.b.changed();
    Ok(Json(
        json!({ "deviceToken": token, "deviceId": d.id, "deviceName": s.b.info().device_name, "perms": d.perms, "maxRole": d.role }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionReq {
    user: String,
    role: Role,
    ttl_sec: Option<u64>,
}

/// Mit dem Geräte-Token holt das Backend der Webseite kurzlebige Tokens für Browser.
async fn sessions(State(s): S, h: HeaderMap, b: Body) -> Reply {
    let d = s.device(&h)?;
    let r: SessionReq = parse(b)?;
    let ttl = r.ttl_sec.unwrap_or(900);
    if !(1..=80).contains(&r.user.chars().count()) || !(60..=3600).contains(&ttl) {
        return Err(bad());
    }
    let max = s.b.config().max_role;
    let made = s.sessions().mint(&d, &r.user, r.role, max, ttl, now());
    let (token, x) = made.map_err(|e| err(ErrorCode::Internal, &e))?;
    // Wurde das Gerät inzwischen widerrufen, darf keine Sitzung übrig bleiben.
    if s.devices().name(&d.id).is_none() {
        s.sessions().revoke(&token);
        return Err(err(ErrorCode::Unauthorized, "Geräte-Token fehlt oder ist ungültig."));
    }
    s.b.changed();
    Ok(Json(
        json!({ "sessionToken": token, "expiresAt": x.expires_at, "role": x.role, "perms": x.perms }),
    ))
}

async fn me(State(s): S, h: HeaderMap) -> Reply {
    let x = bearer(&h).and_then(|t| s.sessions().verify(t, now()));
    if let Some(x) = x {
        return Ok(Json(
            json!({ "kind": "session", "role": x.role, "perms": x.perms, "user": x.user, "expiresAt": x.expires_at }),
        ));
    }
    let d = s.device(&h)?;
    Ok(Json(
        json!({ "kind": "device", "role": d.role.min(s.b.config().max_role), "perms": d.perms }),
    ))
}

async fn logout(State(s): S, h: HeaderMap) -> Reply {
    let t = bearer(&h).and_then(|t| Some((t, s.sessions().verify(t, now())?)));
    let (t, x) = t.ok_or_else(|| err(ErrorCode::Unauthorized, "Sitzung fehlt oder ist abgelaufen."))?;
    s.sessions().revoke(t);
    s.close_conns(|c| c.session == x.id);
    s.b.changed();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct CmdReq {
    command: String,
    #[serde(default)]
    args: Value,
}

async fn cmd(State(s): S, h: HeaderMap, b: Body) -> Reply {
    let role = s.session(&h)?.role;
    let r: CmdReq = parse(b)?;
    if r.command.len() > 60 {
        return Err(bad());
    }
    let v = blocking(move || s.exec(role, &r.command, r.args)).await?;
    Ok(Json(json!({ "ok": true, "result": v })))
}

// ---------- Uploads ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadReq {
    upload_id: Option<String>,
    server_id: String,
    file_name: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    restart_after: Option<bool>,
}

async fn upload_begin(State(s): S, h: HeaderMap, b: Body) -> Reply {
    let x = s.uploader(&h)?;
    let r: UploadReq = parse(b)?;
    let sha_ok = r.sha256.len() == 64 && r.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    let name_ok = (1..=200).contains(&r.file_name.chars().count());
    if !sha_ok || !name_ok || r.size == 0 || r.server_id.len() > 40 || r.upload_id.as_deref().is_some_and(|i| !id_ok(i)) {
        return Err(bad());
    }
    let id = r.upload_id.unwrap_or_else(|| {
        format!(
            "upl-{}",
            &sha_hex(&format!("{}{}{}{}", x.id, r.sha256, r.file_name, r.server_id))[..24]
        )
    });
    let device = s.devices().name(&x.device_id).unwrap_or("?").to_string();
    let begin = Begin {
        id: id.clone(),
        server_id: r.server_id,
        file_name: r.file_name,
        size: r.size,
        sha256: r.sha256,
        restart_after: r.restart_after == Some(true),
        uploader: format!("{} ({device})", x.user),
    };
    let u = s.uploads.clone();
    let n = blocking(move || u.begin(begin)).await?;
    Ok(Json(json!({ "uploadId": id, "received": n, "chunkSize": CHUNK })))
}

async fn upload_chunk(State(s): S, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>, h: HeaderMap, b: Body) -> Reply {
    s.uploader(&h)?;
    let data = raw(b)?;
    let stream = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/octet-stream"));
    let offset = q.get("offset").and_then(|o| o.parse::<u64>().ok());
    let Some(offset) = offset.filter(|_| stream && !data.is_empty()) else {
        return Err(err(
            ErrorCode::InvalidArgs,
            "Offset oder Daten fehlen. Sende application/octet-stream.",
        ));
    };
    let (u, len) = (s.uploads.clone(), data.len() as u64);
    let n = blocking(move || u.chunk(&id, offset, &data)).await?;
    if n != offset + len {
        let e = ApiError::new(ErrorCode::Conflict, "Der Offset passt nicht. Sende ab `received` erneut.");
        return Err(Fail(e, Some(n)));
    }
    Ok(Json(json!({ "received": n })))
}

async fn upload_status(State(s): S, Path(id): Path<String>, h: HeaderMap) -> Reply {
    s.uploader(&h)?;
    let r = s
        .uploads
        .record(&id)
        .ok_or_else(|| err(ErrorCode::NotFound, "Upload nicht gefunden."))?;
    let received = r.received.unwrap_or(if r.status == "done" { r.size } else { 0 });
    let mut v = json!({ "uploadId": r.id, "status": r.status, "received": received, "size": r.size });
    if let Some(e) = r.error {
        v["error"] = e.into();
    }
    Ok(Json(v))
}

async fn upload_finish(State(s): S, Path(id): Path<String>, h: HeaderMap) -> Reply {
    s.uploader(&h)?;
    let u = s.uploads.clone();
    match blocking(move || u.end(&id)).await? {
        End::Done { kind, warnings } => Ok(Json(json!({ "kind": kind, "warnings": warnings }))),
        End::Incomplete(n) => {
            let e = ApiError::new(ErrorCode::Conflict, "Die Datei ist noch nicht vollständig.");
            Err(Fail(e, Some(n)))
        }
    }
}

async fn upload_cancel(State(s): S, Path(id): Path<String>, h: HeaderMap) -> Reply {
    s.uploader(&h)?;
    let u = s.uploads.clone();
    blocking(move || {
        u.cancel(&id);
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- WebSocket ----------

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum In {
    Auth {
        token: String,
    },
    Cmd {
        id: String,
        command: String,
        #[serde(default)]
        args: Value,
    },
    Subscribe {
        events: Vec<String>,
        #[serde(rename = "serverIds")]
        server_ids: Option<Vec<String>>,
    },
    Ping,
}

impl In {
    fn ok(&self) -> bool {
        match self {
            In::Auth { token } => (8..=200).contains(&token.len()),
            In::Cmd { id, command, .. } => id_ok(id) && command.len() <= 60,
            In::Subscribe { events, server_ids } => {
                let ids = server_ids.as_deref().unwrap_or_default();
                events.len() <= 20 && ids.len() <= 100 && events.iter().chain(ids).all(|x| x.len() <= 40)
            }
            In::Ping => true,
        }
    }
}

async fn ws(State(s): S, up: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>) -> Response {
    match up {
        Ok(u) => u.max_message_size(MAX_JSON).on_upgrade(move |w| async move {
            socket(&s, w).await;
        }),
        Err(_) => err(ErrorCode::NotFound, "Unbekannter Pfad.").into_response(),
    }
}

/// Sendet mit Frist: Ein Browser, der nichts mehr annimmt, darf die Verbindung nicht ewig festhalten.
async fn push(s: &Server, w: &mut WebSocket, m: Message) -> bool {
    matches!(tokio::time::timeout(s.second * 30, w.send(m)).await, Ok(Ok(())))
}

async fn close(s: &Server, w: &mut WebSocket, code: u16) {
    let f = CloseFrame { code, reason: "".into() };
    push(s, w, Message::Close(Some(f))).await;
}

fn ws_error(code: ErrorCode, m: &str) -> Message {
    Message::Text(json!({ "type": "error", "error": m, "code": code }).to_string().into())
}

/// Antwort auf einen Befehl.
fn res(id: &str, r: Result<Value, Fail>) -> String {
    match r {
        Ok(v) => json!({ "type": "res", "id": id, "ok": true, "result": v }),
        Err(e) => json!({ "type": "res", "id": id, "ok": false, "error": e.0.error, "code": e.0.code }),
    }
    .to_string()
}

/// Liest die nächste sinnvolle Nachricht. `None`: Verbindung zu Ende.
fn read(m: Option<Result<Message, axum::Error>>) -> Option<Option<Result<In, ()>>> {
    match m {
        Some(Ok(Message::Text(t))) => {
            // Kein JSON wird wie bisher übergangen, falsche Felder werden gemeldet.
            let Ok(v) = serde_json::from_str::<Value>(&t) else {
                return Some(None);
            };
            Some(Some(serde_json::from_value::<In>(v).ok().filter(In::ok).ok_or(())))
        }
        Some(Ok(Message::Close(_)) | Err(_)) | None => None,
        Some(Ok(_)) => Some(None),
    }
}

async fn login(s: &Server, w: &mut WebSocket) -> Option<(String, Session)> {
    let first = async {
        loop {
            match read(w.recv().await)? {
                None => {}
                Some(Err(())) => {
                    w.send(ws_error(ErrorCode::InvalidArgs, "Ungültige Nachricht.")).await.ok()?;
                }
                Some(Ok(m)) => return Some(m),
            }
        }
    };
    let why = match tokio::time::timeout(s.second * 5, first).await {
        Err(_) => "Anmeldung fehlt.",
        Ok(None) => return None,
        Ok(Some(In::Auth { token })) => {
            let x = s.sessions().verify(&token, now());
            match x {
                Some(x) => return Some((token, x)),
                None => "Sitzung fehlt oder ist abgelaufen.",
            }
        }
        Ok(Some(_)) => "Zuerst anmelden.",
    };
    push(s, w, ws_error(ErrorCode::Unauthorized, why)).await;
    close(s, w, 4401).await;
    None
}

async fn socket(s: &Arc<Server>, mut w: WebSocket) {
    let Some((token, x)) = login(s, &mut w).await else { return };
    let (tx, mut rx) = mpsc::channel(QUEUE);
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    let conn = Conn {
        tx: tx.clone(),
        device: x.device_id.clone(),
        session: x.id.clone(),
        role: x.role,
        events: HashSet::new(),
        servers: None,
    };
    lock(&s.conns).insert(id, conn);
    // Zwischen Anmeldung und Eintrag widerrufen: Dann hat niemand diese Verbindung geschlossen.
    if s.sessions().verify(&token, now()).is_none() {
        lock(&s.conns).remove(&id);
        return close(s, &mut w, 4401).await;
    }
    s.b.changed();
    let b = s.b.clone();
    let summaries = tokio::task::spawn_blocking(move || b.summaries()).await.unwrap_or_default();
    let i = s.b.info();
    let hello = json!({ "type": "hello", "protocolVersion": PROTOCOL_VERSION, "minProtocolVersion": MIN_PROTOCOL_VERSION, "appVersion": i.app_version, "deviceName": i.device_name, "role": x.role, "perms": x.perms, "user": x.user, "servers": summaries });
    if push(s, &mut w, Message::Text(hello.to_string().into())).await {
        talk(s, &mut w, id, &token, &x, tx, &mut rx).await;
    }
    lock(&s.conns).remove(&id);
    s.b.changed();
}

async fn talk(s: &Arc<Server>, w: &mut WebSocket, id: u64, token: &str, x: &Session, tx: mpsc::Sender<Out>, rx: &mut mpsc::Receiver<Out>) {
    let (busy, open) = (Arc::new(Semaphore::new(RUNNING)), Arc::new(Semaphore::new(OPEN)));
    let mut beat = tokio::time::interval(s.second * 30);
    beat.tick().await;
    let mut alive = Instant::now();
    let mut logs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut flush: Option<tokio::time::Instant> = None;
    loop {
        let wait = flush;
        let due = async {
            match wait {
                Some(t) => tokio::time::sleep_until(t).await,
                None => std::future::pending().await,
            }
        };
        let out = tokio::select! {
            m = w.recv() => {
                let Some(m) = read(m) else { return };
                alive = Instant::now();
                match m {
                    None | Some(Ok(In::Auth { .. })) => continue,
                    Some(Err(())) => ws_error(ErrorCode::InvalidArgs, "Ungültige Nachricht."),
                    Some(Ok(In::Ping)) => Message::Text(r#"{"type":"pong"}"#.into()),
                    Some(Ok(In::Subscribe { events, server_ids })) => {
                        if let Some(c) = lock(&s.conns).get_mut(&id) {
                            c.events = events.into_iter().collect();
                            c.servers = server_ids.map(|v| v.into_iter().collect());
                        }
                        continue;
                    }
                    Some(Ok(In::Cmd { id, command, args })) => {
                        // Abgemeldet oder abgelaufen: ab sofort kein Befehl mehr, nicht erst beim nächsten Herzschlag.
                        if s.sessions().verify(token, now()).is_none() {
                            return close(s, w, 4401).await;
                        }
                        let slot = open.clone().try_acquire_owned();
                        let slot = slot.map_err(|_| err(ErrorCode::RateLimited, "Zu viele offene Befehle."));
                        match slot.and_then(|o| s.limit(format!("s:{}", x.id), 1500).map(|()| o)) {
                            Err(e) => Message::Text(res(&id, Err(e)).into()),
                            Ok(slot) => {
                                let (s, tx, busy, role, token) = (s.clone(), tx.clone(), busy.clone(), x.role, token.to_string());
                                tokio::spawn(async move {
                                    let _slot = slot;
                                    let Ok(_one) = busy.acquire_owned().await else { return };
                                    let live = s.sessions().verify(&token, now()).is_some();
                                    let r = if live {
                                        blocking(move || s.exec(role, &command, args)).await
                                    } else {
                                        Err(err(ErrorCode::Unauthorized, "Sitzung fehlt oder ist abgelaufen."))
                                    };
                                    let _ = tx.send(Out::Text(res(&id, r))).await;
                                });
                                continue;
                            }
                        }
                    }
                }
            }
            // Getrennt, weil der Browser zu langsam liest, oder die App stoppt.
            o = rx.recv() => match o {
                None => return,
                Some(Out::Close(c)) => return close(s, w, c).await,
                Some(Out::Text(t)) => Message::Text(t.into()),
                Some(Out::Log(id, line)) => {
                    let l = logs.entry(id).or_default();
                    if l.len() < 500 {
                        l.push(line);
                    }
                    flush.get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_millis(250));
                    continue;
                }
            },
            () = due => {
                flush = None;
                for (id, lines) in std::mem::take(&mut logs) {
                    let m = json!({ "type": "event", "event": "servers.log", "payload": { "id": id, "lines": lines } });
                    if !push(s, w, Message::Text(m.to_string().into())).await {
                        return;
                    }
                }
                continue;
            }
            _ = beat.tick() => {
                if s.sessions().verify(token, now()).is_none() {
                    return close(s, w, 4401).await;
                }
                if alive.elapsed() > s.second * 90 {
                    return close(s, w, 1001).await;
                }
                if !lock(&s.conns).contains_key(&id) {
                    return close(s, w, 1001).await;
                }
                Message::Ping(Bytes::new())
            }
        };
        if !push(s, w, out).await {
            return;
        }
    }
}
