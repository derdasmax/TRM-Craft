//! Discord-Bot: Server per Slash-Befehl steuern, Live-Status in einem Kanal, Chat-Brücke.
//! Der Bot läuft in der App und verbindet sich selbst mit Discord. Es muss dafür kein Port offen sein.

use crate::servers::{bad, internal, lock, now_ms};
use crate::App;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::{protocol::frame::coding::CloseCode, protocol::CloseFrame, Message};
use trm_core::process::Status;
use trm_remote::protocol::ApiError;

/// Name des Tokens im Schlüsselbund.
pub(crate) const TOKEN: &str = "discord-bot";
const API: &str = "https://discord.com/api/v10";
const GATEWAY: &str = "wss://gateway.discord.gg";
const QUERY: &str = "/?v=10&encoding=json";
const GREEN: u32 = 0x34_d399;
const GREY: u32 = 0x8c_94a0;
const RED: u32 = 0xf8_7171;
const AMBER: u32 = 0xfb_bf24;
/// Rechte im Einladungslink: Kanäle sehen, Nachrichten senden, Einbettungen, Verlauf lesen.
const RIGHTS: u64 = 1 << 10 | 1 << 11 | 1 << 14 | 1 << 16;
const ADDRESS_MS: u64 = 10 * 60_000;

#[derive(Default, Clone)]
struct Guild {
    name: String,
    /// Kennung → (Name, Rang). Verwaltete Rollen anderer Bots fehlen.
    roles: BTreeMap<String, (String, i64)>,
    channels: BTreeMap<String, (String, i64)>,
}

#[derive(Default)]
struct State {
    phase: &'static str,
    error: Option<String>,
    bot: Option<(String, String)>,
    app_id: String,
    guilds: BTreeMap<String, Guild>,
    /// Wer den Bot angelegt oder benutzt hat: zur Auswahl für Direktnachrichten.
    people: Vec<(String, String)>,
}

#[derive(Default)]
pub(crate) struct Discord {
    run: Mutex<Option<(String, watch::Sender<bool>)>>,
    st: Mutex<State>,
    /// Chat-Brücke: Server → Kanal. Leer, solange der Bot aus ist.
    bridges: Mutex<HashMap<String, String>>,
    /// Wartende Chatzeilen je Kanal. Gesammelt verschickt, damit Discord nicht bremst.
    out: Mutex<BTreeMap<String, Vec<String>>>,
    dirty: AtomicBool,
    /// Nur einer verschickt; zugleich der zuletzt gezeigte Stand.
    shown: Mutex<String>,
    addresses: Mutex<HashMap<String, (u64, Option<String>)>>,
    dms: Mutex<HashMap<String, String>>,
    #[cfg(test)]
    pub(crate) gateway: Mutex<Option<String>>,
}

impl Discord {
    pub(crate) fn people(&self) -> Value {
        lock(&self.st).people.iter().map(|(i, n)| json!({ "id": i, "name": n })).collect()
    }
    fn base(&self) -> String {
        #[cfg(test)]
        if let Some(g) = lock(&self.gateway).clone() {
            return g;
        }
        GATEWAY.into()
    }
    fn met(&self, user: &Value) {
        let (Some(id), Some(name)) = (user["id"].as_str(), user["global_name"].as_str().or(user["username"].as_str())) else {
            return;
        };
        let mut st = lock(&self.st);
        st.people.retain(|(i, _)| i != id);
        st.people.push((id.into(), name.into()));
        let extra = st.people.len().saturating_sub(25);
        st.people.drain(..extra);
    }
}

/// Wie eine Verbindung zu Ende ging.
#[derive(Debug, PartialEq)]
enum End {
    Stop,
    /// Dieselbe Sitzung fortsetzen.
    Resume,
    /// Neu anmelden.
    Fresh,
    /// Hier hilft kein weiterer Versuch.
    Fatal(String),
}

/// Bedeutung der Schließcodes (Discord: „Gateway Close Event Codes“).
fn closed(code: Option<u16>) -> End {
    match code {
        Some(4004) => {
            End::Fatal("Discord nimmt das Bot-Token nicht an. Erzeuge im Developer Portal ein neues und trage es hier ein.".into())
        }
        Some(4014) => End::Fatal(
            "Für die Chat-Brücke fehlt eine Freigabe: Schalte im Developer Portal unter „Bot“ den „Message Content Intent“ ein.".into(),
        ),
        Some(c @ (4010..=4013)) => End::Fatal(format!("Discord hat die Verbindung abgelehnt ({c}).")),
        Some(1000 | 1001 | 4003 | 4007 | 4009) => End::Fresh,
        _ => End::Resume,
    }
}

trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Io for T {}

/// Baut die Leitung auf: verschlüsselt mit den Zertifikaten des Betriebssystems, unverschlüsselt nur zum eigenen Rechner (Tests).
async fn dial(url: &str) -> Result<tokio_tungstenite::WebSocketStream<Box<dyn Io>>, String> {
    let (secure, rest) = match url.split_once("://") {
        Some(("wss", r)) => (true, r),
        Some(("ws", r)) if r.starts_with("127.0.0.1:") => (false, r),
        _ => return Err("Unerwartete Adresse.".into()),
    };
    let auth = rest.split(['/', '?']).next().unwrap_or("");
    let (host, port) = auth.rsplit_once(':').map_or((auth, 443), |(h, p)| (h, p.parse().unwrap_or(443)));
    if secure && host != "discord.gg" && !host.ends_with(".discord.gg") {
        return Err("Unerwartete Adresse.".into());
    }
    let s = |e: &dyn std::fmt::Display| e.to_string();
    let work = async {
        let tcp = tokio::net::TcpStream::connect((host, port)).await.map_err(|e| s(&e))?;
        let io: Box<dyn Io> = if secure {
            use rustls_platform_verifier::BuilderVerifierExt;
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let cfg = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .and_then(|b| b.with_platform_verifier())
                .map_err(|e| s(&e))?
                .with_no_client_auth();
            let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| s(&e))?;
            Box::new(
                tokio_rustls::TlsConnector::from(Arc::new(cfg))
                    .connect(name, tcp)
                    .await
                    .map_err(|e| s(&e))?,
            )
        } else {
            Box::new(tcp)
        };
        let full = format!("{}{QUERY}", url.trim_end_matches('/'));
        tokio_tungstenite::client_async(full, io).await.map(|(w, _)| w).map_err(|e| s(&e))
    };
    tokio::time::timeout(Duration::from_secs(20), work)
        .await
        .map_err(|_| "Zeitüberschreitung".to_string())?
}

#[derive(Default)]
struct Session {
    id: String,
    url: String,
    seq: Option<u64>,
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|s| *s).await;
}

/// Hält die Verbindung, bis der Bot ausgeschaltet wird.
async fn keep(me: Weak<App>, token: String, content: bool, mut stop: watch::Receiver<bool>) {
    let (mut se, mut tries) = (Session::default(), 0u32);
    loop {
        let begun = tokio::time::Instant::now();
        let end = connection(&me, &token, content, &mut se, &mut stop).await;
        let Some(a) = me.upgrade() else { return };
        // Nach einer langen, stabilen Verbindung beginnt das Warten wieder von vorn.
        tries = if begun.elapsed() > Duration::from_secs(120) { 0 } else { tries + 1 };
        match end {
            End::Stop => return a.discord_phase("off", None),
            End::Fatal(m) => return a.discord_phase("error", Some(m)),
            End::Fresh => se = Session::default(),
            End::Resume => {}
        }
        let hint = (tries > 2).then(|| "Discord ist gerade nicht erreichbar. Der Bot versucht es weiter.".to_string());
        a.discord_phase("connecting", hint);
        drop(a);
        let jitter = u64::from(crate::servers::random_hex(1).bytes().next().unwrap_or(0)) * 10;
        let wait = Duration::from_millis((1000 << tries.min(6)) + jitter);
        tokio::select! { () = stopped(&mut stop) => {}, () = tokio::time::sleep(wait) => {} }
        if *stop.borrow() {
            if let Some(a) = me.upgrade() {
                a.discord_phase("off", None);
            }
            return;
        }
    }
}

async fn connection(me: &Weak<App>, token: &str, content: bool, se: &mut Session, stop: &mut watch::Receiver<bool>) -> End {
    let url = match (me.upgrade(), se.url.is_empty()) {
        (None, _) => return End::Stop,
        (Some(a), true) => a.discord.base(),
        (Some(_), false) => se.url.clone(),
    };
    let ws = tokio::select! { () = stopped(stop) => return End::Stop, w = dial(&url) => w };
    // Klappt das Fortsetzen nicht, hilft ein neuer Anfang an der bekannten Adresse.
    let Ok(ws) = ws else { return End::Fresh };
    let (mut tx, mut rx) = ws.split();
    let mut beat = tokio::time::interval(Duration::from_secs(3600));
    let mut acked = true;
    let mut ready = false;
    let mut pulse = tokio::time::interval(Duration::from_millis(1500));
    macro_rules! send {
        ($v:expr) => {
            if tx.send(Message::text($v.to_string())).await.is_err() {
                return End::Resume;
            }
        };
    }
    loop {
        tokio::select! {
            () = stopped(stop) => {
                let bye = CloseFrame { code: CloseCode::Normal, reason: "".into() };
                let _ = tokio::time::timeout(Duration::from_secs(1), tx.send(Message::Close(Some(bye)))).await;
                return End::Stop;
            }
            _ = beat.tick(), if ready => {
                if !acked {
                    return End::Resume;
                }
                acked = false;
                send!(json!({ "op": 1, "d": se.seq }));
            }
            _ = pulse.tick(), if ready => {
                let Some(a) = me.upgrade() else { return End::Stop };
                a.discord_pulse();
            }
            m = rx.next() => {
                let text = match m {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(f))) => return closed(f.map(|f| f.code.into())),
                    Some(Ok(_)) => continue,
                    Some(Err(_)) | None => return End::Resume,
                };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                if let Some(s) = v["s"].as_u64() {
                    se.seq = Some(s);
                }
                match v["op"].as_u64() {
                    Some(10) => {
                        let ms = v["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250).max(100);
                        let first = ms * u64::from(crate::servers::random_hex(1).bytes().next().unwrap_or(48)) / 128;
                        beat = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_millis(first), Duration::from_millis(ms));
                        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        ready = true;
                        if se.id.is_empty() {
                            // Server und Nachrichten; den Inhalt von Nachrichten nur, wenn die Chat-Brücke ihn braucht.
                            let intents = 1 | if content { 1 << 9 | 1 << 15 } else { 0 };
                            send!(json!({ "op": 2, "d": { "token": token, "intents": intents,
                                "properties": { "os": std::env::consts::OS, "browser": "trm-craft", "device": "trm-craft" } } }));
                        } else {
                            send!(json!({ "op": 6, "d": { "token": token, "session_id": se.id, "seq": se.seq } }));
                        }
                    }
                    Some(11) => acked = true,
                    Some(1) => send!(json!({ "op": 1, "d": se.seq })),
                    Some(7) => return End::Resume,
                    Some(9) => return if v["d"] == true { End::Resume } else { End::Fresh },
                    Some(0) => {
                        let (t, d) = (v["t"].as_str().unwrap_or(""), &v["d"]);
                        if t == "READY" {
                            se.id = d["session_id"].as_str().unwrap_or("").into();
                            se.url = d["resume_gateway_url"].as_str().unwrap_or("").into();
                        }
                        let Some(a) = me.upgrade() else { return End::Stop };
                        a.discord_event(t, d);
                    }
                    _ => {}
                }
            }
        }
    }
}

/// `<@123>`, `<:herz:1>` und Ähnliches lesbar machen; Zeilenumbrüche gibt es im Spielchat nicht.
fn plain(d: &Value) -> String {
    let mut t = d["content"].as_str().unwrap_or("").to_string();
    for m in d["mentions"].as_array().into_iter().flatten() {
        let (Some(id), Some(n)) = (m["id"].as_str(), m["global_name"].as_str().or(m["username"].as_str())) else {
            continue;
        };
        t = t
            .replace(&format!("<@{id}>"), &format!("@{n}"))
            .replace(&format!("<@!{id}>"), &format!("@{n}"));
    }
    let mut out = String::new();
    let mut rest = t.as_str();
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let emoji = rest.find('>').and_then(|e| {
            let mut p = rest[1..e].trim_start_matches('a').strip_prefix(':')?.split(':');
            let (n, id) = (p.next()?, p.next()?);
            (!n.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| (format!(":{n}:"), e))
        });
        if let Some((n, e)) = emoji {
            out.push_str(&n);
            rest = &rest[e + 1..];
        } else {
            out.push('<');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    if d["attachments"].as_array().is_some_and(|a| !a.is_empty()) {
        out.push_str(" [Anhang]");
    }
    let out: String = out.chars().map(|c| if c.is_control() || c == '§' { ' ' } else { c }).collect();
    out.trim().chars().take(256).collect()
}

/// Der Befehl, der eine Discord-Nachricht im Spiel zeigt. Der Text steckt immer in JSON und kann keinen Befehl auslösen.
fn ingame(loader: &str, name: &str, text: &str) -> Option<String> {
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_control() || c == '§' { ' ' } else { c }).collect() };
    let (name, text) = (clean(name), clean(text));
    if trm_loaders::info::get(loader).is_none_or(|i| i.proxy) {
        return None;
    }
    Some(match loader {
        "bedrock" => format!(
            "tellraw @a {}",
            json!({ "rawtext": [{ "text": format!("§9[Discord]§r {name}: {text}") }] })
        ),
        "pocketmine" => format!("say [Discord] {name}: {text}"),
        _ => format!(
            "tellraw @a {}",
            json!(["", { "text": "[Discord] ", "color": "blue" }, { "text": format!("{name}: "), "color": "gray" }, { "text": text }])
        ),
    })
}

/// Zeichen, die Discord als Formatierung läse.
fn escape(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| {
        if "\\*_~`|>#[]<".contains(c) {
            o.push('\\');
        }
        o.push(c);
        o
    })
}

/// Darf dieses Mitglied das? `need` leer: beim Ansehen alle, beim Steuern nur, wer den Discord-Server verwaltet.
fn allowed(member: &Value, need: &Value, control: bool) -> bool {
    const MANAGE: u64 = 1 << 3 | 1 << 5;
    let rights: u64 = member["permissions"].as_str().and_then(|p| p.parse().ok()).unwrap_or(0);
    let need: Vec<&str> = need.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let has = member["roles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|r| need.contains(&r));
    rights & MANAGE != 0 || has || (need.is_empty() && !control)
}

fn commands() -> Value {
    let server = |req: bool, d: &str| json!([{ "type": 3, "name": "server", "description": d, "required": req, "autocomplete": true }]);
    json!([
        { "name": "status", "type": 1, "description": "Zeigt, welche Server online sind", "options": server(false, "Nur diesen Server zeigen") },
        { "name": "start", "type": 1, "description": "Startet einen Server", "options": server(true, "Welcher Server?") },
        { "name": "stop", "type": 1, "description": "Stoppt einen Server", "options": server(true, "Welcher Server?") },
        { "name": "spieler", "type": 1, "description": "Zeigt, wer gerade spielt", "options": server(false, "Nur diesen Server zeigen") },
        { "name": "adresse", "type": 1, "description": "Zeigt die Adresse zum Beitreten", "options": server(false, "Nur diesen Server zeigen") },
    ])
}

fn quiet(text: &str) -> Value {
    json!({ "type": 4, "data": { "flags": 64, "embeds": [{ "description": text, "color": AMBER }] } })
}

impl App {
    // ---------- Verbindung ----------

    /// Startet, stoppt oder erneuert den Bot nach Einstellungen und Token.
    pub(crate) fn discord_sync(&self) {
        let set = self.setting("discord");
        let token = self.vault.get(TOKEN).filter(|_| set["enabled"] == true);
        let bridges: HashMap<String, String> = serde_json::from_value(set["bridges"].clone()).unwrap_or_default();
        let content = !bridges.is_empty();
        let key = token.as_ref().map(|t| format!("{content}|{t}"));
        *lock(&self.discord.bridges) = if key.is_some() { bridges } else { HashMap::new() };
        {
            let mut run = lock(&self.discord.run);
            if run.as_ref().map(|r| &r.0) == key.as_ref() {
                drop(run);
                if key.is_some() {
                    self.discord.dirty.store(true, Ordering::SeqCst);
                    self.discord_register();
                }
                return;
            }
            if let Some((_, tx)) = run.take() {
                let _ = tx.send(true);
            }
            if let (Some(k), Some(t)) = (key, token) {
                let (tx, rx) = watch::channel(false);
                *lock(&self.discord.st) = State {
                    phase: "connecting",
                    ..State::default()
                };
                *run = Some((k, tx));
                self.servers.o.rt.spawn(keep(self.me.clone(), t, content, rx));
            } else {
                *lock(&self.discord.st) = State {
                    phase: "off",
                    ..State::default()
                };
            }
        }
        self.servers.emit("discord.state", self.discord_state());
    }

    /// Beim Beenden: Die Status-Nachricht darf danach nicht mehr „online“ behaupten.
    pub(crate) fn discord_stop(&self) {
        let Some((_, tx)) = lock(&self.discord.run).take() else { return };
        lock(&self.discord.bridges).clear();
        if lock(&self.discord.st).phase == "online" {
            let me = self.me.clone();
            let (done, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                if let Some(a) = me.upgrade() {
                    a.discord_board(true);
                }
                let _ = done.send(());
            });
            let _ = wait.recv_timeout(Duration::from_secs(3));
        }
        let _ = tx.send(true);
    }

    fn discord_phase(&self, phase: &'static str, error: Option<String>) {
        {
            let mut st = lock(&self.discord.st);
            // Ein neuer Bot läuft schon: Der alte hat nichts mehr zu melden.
            if phase == "off" && lock(&self.discord.run).is_some() {
                return;
            }
            if st.phase == phase && st.error == error {
                return;
            }
            st.phase = phase;
            st.error.clone_from(&error);
        }
        if let Some(e) = error {
            self.warn(&format!("Discord-Bot: {e}"));
        }
        self.servers.emit("discord.state", self.discord_state());
    }

    /// Der Discord-Server, auf dem der Bot arbeitet.
    fn discord_guild(&self) -> Option<String> {
        let want = self.setting("discord")["guild"].as_str().unwrap_or("").to_string();
        let st = lock(&self.discord.st);
        if want.is_empty() {
            st.guilds.keys().next().cloned()
        } else {
            st.guilds.contains_key(&want).then_some(want)
        }
    }

    fn discord_state(&self) -> Value {
        let guild = self.discord_guild();
        let st = lock(&self.discord.st);
        let sorted = |m: &BTreeMap<String, (String, i64)>, down: bool| -> Vec<Value> {
            let mut v: Vec<_> = m.iter().collect();
            v.sort_by_key(|(_, (_, p))| if down { -p } else { *p });
            v.iter().map(|(i, (n, _))| json!({ "id": i, "name": n })).collect()
        };
        json!({
            "phase": if st.phase.is_empty() { "off" } else { st.phase }, "error": st.error,
            "configured": self.vault.get(TOKEN).is_some(),
            "bot": st.bot.as_ref().map(|(i, n)| json!({ "id": i, "name": n })),
            "invite": (!st.app_id.is_empty()).then(|| format!("https://discord.com/oauth2/authorize?client_id={}&scope=bot+applications.commands&permissions={RIGHTS}", st.app_id)),
            "guild": guild,
            "guilds": st.guilds.iter().map(|(i, g)| json!({ "id": i, "name": g.name, "roles": sorted(&g.roles, true), "channels": sorted(&g.channels, false) })).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn discord_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        Some(match c {
            "discord.state" => Ok(self.discord_state()),
            "discord.reconnect" => {
                if let Some((_, tx)) = lock(&self.discord.run).take() {
                    let _ = tx.send(true);
                }
                self.discord_sync();
                Ok(self.discord_state())
            }
            // Schreibt eine Zeile in den Kanal: So sieht man sofort, ob die Rechte stimmen.
            "discord.test" => {
                let Some(ch) = a.as_str().filter(|c| !c.is_empty() && c.chars().all(|x| x.is_ascii_digit())) else {
                    return Some(Err(bad("Wähle zuerst einen Kanal.")));
                };
                let b = json!({ "embeds": [{ "description": "TRM-Craft ist verbunden.", "color": GREEN }], "allowed_mentions": { "parse": [] } });
                self.discord_api("POST", &format!("/channels/{ch}/messages"), Some(&b))
                    .map(|_| Value::Null)
                    .map_err(|e| internal(e.1))
            }
            _ => return None,
        })
    }

    // ---------- REST ----------

    fn discord_api(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, (u16, String)> {
        let token = self.vault.get(TOKEN).ok_or((0, "Es ist kein Bot-Token gespeichert.".to_string()))?;
        self.discord_call(method, path, body, &format!("Bot {token}"))
    }

    /// `auth` leer: Der Zugang steckt schon in der Adresse (Antworten auf Befehle).
    fn discord_call(&self, method: &str, path: &str, body: Option<&Value>, auth: &str) -> Result<Value, (u16, String)> {
        let agent = format!("DiscordBot (https://github.com/derdasmax/TRM-Craft, {})", self.version);
        let mut h = vec![("user-agent", agent.as_str()), ("content-type", "application/json")];
        if !auth.is_empty() {
            h.push(("authorization", auth));
        }
        let text = body.map(ToString::to_string);
        for _ in 0..3 {
            let (code, t) = self
                .servers
                .o
                .http
                .request(method, &format!("{API}{path}"), &h, text.as_deref())
                // Die Meldung könnte die Adresse mit dem Zugang enthalten.
                .map_err(|_| (0, "Discord ist nicht erreichbar.".to_string()))?;
            let v = serde_json::from_str::<Value>(&t).unwrap_or(Value::Null);
            match code {
                200..=299 => return Ok(v),
                429 => {
                    let s = v["retry_after"].as_f64().unwrap_or(1.0).clamp(0.05, 15.0);
                    std::thread::sleep(Duration::from_secs_f64(s));
                }
                401 => return Err((401, "Discord nimmt das Bot-Token nicht an.".into())),
                403 => {
                    return Err((
                        403,
                        "Dem Bot fehlen Rechte. Er muss den Kanal sehen und dort schreiben und Links einbetten dürfen.".into(),
                    ))
                }
                404 => return Err((404, "Discord kennt diesen Kanal oder diese Nachricht nicht mehr.".into())),
                c => return Err((c, format!("Discord hat die Anfrage abgelehnt ({c})."))),
            }
        }
        Err((429, "Discord bremst gerade. Versuche es gleich noch einmal.".into()))
    }

    /// Direktnachricht vom Bot, für die Handy-Benachrichtigungen.
    pub(crate) fn discord_dm(&self, user: &str, title: &str, text: &str) -> Result<(), String> {
        if user.is_empty() {
            return Err("Für Discord ist noch kein Empfänger gewählt.".into());
        }
        let known = lock(&self.discord.dms).get(user).cloned();
        let ch = if let Some(c) = known {
            c
        } else {
            let v = self
                .discord_api("POST", "/users/@me/channels", Some(&json!({ "recipient_id": user })))
                .map_err(|e| e.1)?;
            let c = v["id"].as_str().ok_or("Discord hat keinen Kanal genannt.")?.to_string();
            lock(&self.discord.dms).insert(user.into(), c.clone());
            c
        };
        let b = json!({ "embeds": [{ "title": title, "description": escape(text), "color": GREEN }], "allowed_mentions": { "parse": [] } });
        self.discord_api("POST", &format!("/channels/{ch}/messages"), Some(&b))
            .map(drop)
            .map_err(|e| {
                if e.0 == 403 {
                    "Discord lässt keine Direktnachricht zu. Du und der Bot müsst auf demselben Discord-Server sein, und Direktnachrichten müssen erlaubt sein.".into()
                } else {
                    e.1
                }
            })
    }

    /// Meldet die Slash-Befehle auf dem gewählten Discord-Server an.
    fn discord_register(&self) {
        let Some(g) = self.discord_guild() else { return };
        let app = lock(&self.discord.st).app_id.clone();
        if app.is_empty() {
            return;
        }
        self.discord_later(move |a| {
            if let Err(e) = a.discord_api("PUT", &format!("/applications/{app}/guilds/{g}/commands"), Some(&commands())) {
                a.warn(&format!("Discord-Befehle nicht angemeldet: {}", e.1));
            }
        });
    }

    fn discord_later(&self, f: impl FnOnce(&App) + Send + 'static) {
        let me = self.me.clone();
        self.servers.o.rt.spawn_blocking(move || {
            if let Some(a) = me.upgrade() {
                f(&a);
            }
        });
    }

    // ---------- Ereignisse von Discord ----------

    fn discord_event(&self, t: &str, d: &Value) {
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        match t {
            "READY" => {
                {
                    let mut st = lock(&self.discord.st);
                    st.bot = Some((s(&d["user"]["id"]), s(&d["user"]["username"])));
                    st.app_id = s(&d["application"]["id"]);
                    st.guilds.clear();
                }
                self.discord.dirty.store(true, Ordering::SeqCst);
                self.discord_phase("online", None);
                self.discord_later(|a| {
                    if let Ok(v) = a.discord_api("GET", "/applications/@me", None) {
                        // Bei einem Team steht unter `owner` nur ein Platzhalter.
                        let team = v["team"]["members"].as_array();
                        let one = std::slice::from_ref(&v["owner"]);
                        for u in team.map_or(one.iter().collect(), |t| t.iter().map(|m| &m["user"]).collect::<Vec<_>>()) {
                            a.discord.met(u);
                        }
                    }
                });
            }
            "RESUMED" => self.discord_phase("online", None),
            "GUILD_CREATE" => {
                let mut g = Guild {
                    name: s(&d["name"]),
                    ..Guild::default()
                };
                for r in d["roles"].as_array().into_iter().flatten() {
                    if r["managed"] != true && r["id"] != d["id"] {
                        g.roles.insert(s(&r["id"]), (s(&r["name"]), r["position"].as_i64().unwrap_or(0)));
                    }
                }
                for c in d["channels"].as_array().into_iter().flatten() {
                    if matches!(c["type"].as_u64(), Some(0 | 5)) {
                        g.channels.insert(s(&c["id"]), (s(&c["name"]), c["position"].as_i64().unwrap_or(0)));
                    }
                }
                let id = s(&d["id"]);
                lock(&self.discord.st).guilds.insert(id.clone(), g);
                self.servers.emit("discord.state", self.discord_state());
                if self.discord_guild().as_deref() == Some(id.as_str()) {
                    self.discord_register();
                }
            }
            // `unavailable`: Störung bei Discord, der Bot ist weiter Mitglied.
            "GUILD_DELETE" if d["unavailable"] != true => {
                lock(&self.discord.st).guilds.remove(&s(&d["id"]));
                self.servers.emit("discord.state", self.discord_state());
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE" | "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_DELETE" => {
                {
                    let mut st = lock(&self.discord.st);
                    let Some(g) = st.guilds.get_mut(&s(&d["guild_id"])) else { return };
                    let role = t.starts_with("GUILD_ROLE");
                    let (map, o) = if role { (&mut g.roles, &d["role"]) } else { (&mut g.channels, d) };
                    let id = if t == "GUILD_ROLE_DELETE" { s(&d["role_id"]) } else { s(&o["id"]) };
                    let use_it = if role {
                        o["managed"] != true && o["id"] != d["guild_id"]
                    } else {
                        matches!(o["type"].as_u64(), Some(0 | 5))
                    };
                    if t.ends_with("DELETE") {
                        map.remove(&id);
                    } else if use_it {
                        map.insert(id, (s(&o["name"]), o["position"].as_i64().unwrap_or(0)));
                    }
                }
                self.servers.emit("discord.state", self.discord_state());
            }
            "INTERACTION_CREATE" => {
                let d = d.clone();
                self.discord_later(move |a| a.discord_interaction(&d));
            }
            "MESSAGE_CREATE" => self.discord_message(d),
            _ => {}
        }
    }

    fn discord_message(&self, d: &Value) {
        if d["author"]["bot"] == true || !d["webhook_id"].is_null() || d["guild_id"].as_str() != self.discord_guild().as_deref() {
            return;
        }
        let ch = d["channel_id"].as_str().unwrap_or("");
        let to: Vec<String> = lock(&self.discord.bridges)
            .iter()
            .filter(|(_, c)| *c == ch)
            .map(|(s, _)| s.clone())
            .collect();
        let text = plain(d);
        if to.is_empty() || text.is_empty() {
            return;
        }
        let name = [&d["member"]["nick"], &d["author"]["global_name"], &d["author"]["username"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or("Discord")
            .to_string();
        self.discord_later(move |a| {
            for id in to {
                let Ok(r) = a.servers.record(&id) else { continue };
                if a.servers.status_of(&id) == Status::Running {
                    if let Some(c) = ingame(&r.loader, &name, &text) {
                        let _ = a.servers.command(&json!({ "id": id, "command": c }));
                    }
                }
            }
        });
    }

    fn discord_reply(&self, d: &Value, body: &Value) {
        let (id, token) = (d["id"].as_str().unwrap_or(""), d["token"].as_str().unwrap_or(""));
        if let Err(e) = self.discord_call("POST", &format!("/interactions/{id}/{token}/callback"), Some(body), "") {
            self.warn(&format!("Discord-Antwort nicht gesendet: {}", e.1));
        }
    }

    /// Ersetzt die Antwort „denkt nach …“ durch das Ergebnis.
    fn discord_edit(&self, d: &Value, text: &str, color: u32) {
        let (app, token) = (d["application_id"].as_str().unwrap_or(""), d["token"].as_str().unwrap_or(""));
        let b = json!({ "embeds": [{ "description": text, "color": color }], "allowed_mentions": { "parse": [] } });
        let _ = self.discord_call("PATCH", &format!("/webhooks/{app}/{token}/messages/@original"), Some(&b), "");
    }

    fn discord_interaction(&self, d: &Value) {
        let set = self.setting("discord");
        let cmd = d["data"]["name"].as_str().unwrap_or("");
        let want = d["data"]["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|o| o["name"] == "server")
            .and_then(|o| o["value"].as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let control = matches!(cmd, "start" | "stop");
        let ok = d["guild_id"].as_str() == self.discord_guild().as_deref()
            && allowed(&d["member"], &set[if control { "controlRoles" } else { "viewRoles" }], control);
        let all = self.servers.list();
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        if d["type"] == 4 {
            let choices: Vec<Value> = all
                .iter()
                .filter(|v| ok && text(v, "name").to_lowercase().contains(&want))
                .take(25)
                .map(|v| json!({ "name": text(v, "name").chars().take(100).collect::<String>(), "value": v["id"] }))
                .collect();
            return self.discord_reply(d, &json!({ "type": 8, "data": { "choices": choices } }));
        }
        if d["type"] != 2 {
            return;
        }
        self.discord.met(&d["member"]["user"]);
        if !ok {
            let m = if control {
                "Dafür hast du nicht die passende Rolle."
            } else {
                "Du darfst diesen Befehl hier nicht benutzen."
            };
            return self.discord_reply(d, &quiet(m));
        }
        let hits: Vec<&Value> = all
            .iter()
            .filter(|v| want.is_empty() || text(v, "id") == want || text(v, "name").to_lowercase() == want)
            .collect();
        if hits.is_empty() {
            let m = if all.is_empty() {
                "Es gibt noch keinen Server."
            } else {
                "Diesen Server gibt es nicht."
            };
            return self.discord_reply(d, &quiet(m));
        }
        if control {
            return self.discord_control(d, cmd == "start", hits[0]);
        }
        // Die eigene Adresse kommt manchmal erst aus dem Internet. Discord wartet nur drei Sekunden.
        self.discord_reply(d, &json!({ "type": 5 }));
        let mut body = json!({ "allowed_mentions": { "parse": [] } });
        body["embeds"] = match cmd {
            "status" => hits.iter().take(10).map(|v| self.discord_card(v)).collect(),
            _ => {
                let lines: Vec<String> = hits
                    .iter()
                    .take(20)
                    .map(|v| {
                        let n = escape(&text(v, "name"));
                        if cmd == "adresse" {
                            let a = self
                                .discord_address(&text(v, "id"))
                                .map_or("keine Adresse bekannt".into(), |a| format!("`{a}`"));
                            return format!("**{n}**: {a}");
                        }
                        let p = v["players"].as_array().map_or(0, Vec::len);
                        let names: Vec<String> = v["players"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(escape)
                            .collect();
                        match (v["status"] == "running", p) {
                            (false, _) => format!("**{n}** ist offline."),
                            (true, 0) => format!("**{n}**: Niemand online."),
                            (true, _) => format!("**{n}** ({p}): {}", names.join(", ")),
                        }
                    })
                    .collect();
                json!([{ "description": lines.join("\n").chars().take(4000).collect::<String>(), "color": GREEN }])
            }
        };
        let (app, token) = (d["application_id"].as_str().unwrap_or(""), d["token"].as_str().unwrap_or(""));
        if let Err(e) = self.discord_call("PATCH", &format!("/webhooks/{app}/{token}/messages/@original"), Some(&body), "") {
            self.warn(&format!("Discord-Antwort nicht gesendet: {}", e.1));
        }
    }

    fn discord_control(&self, d: &Value, start: bool, v: &Value) {
        let id = v["id"].as_str().unwrap_or("").to_string();
        let name = format!("**{}**", escape(v["name"].as_str().unwrap_or("")));
        let status = self.servers.status_of(&id);
        let asleep = v["sleeping"] == true;
        match (start, status) {
            (true, Status::Running) if !asleep => return self.discord_reply(d, &quiet(&format!("{name} läuft schon."))),
            (true, Status::Starting) => return self.discord_reply(d, &quiet(&format!("{name} startet gerade."))),
            (false, Status::Stopped | Status::Crashed) if !asleep => {
                return self.discord_reply(d, &quiet(&format!("{name} ist schon aus.")))
            }
            _ => {}
        }
        self.discord_reply(d, &json!({ "type": 5 }));
        let who = d["member"]["user"]["username"].as_str().unwrap_or("jemand");
        let what = if start { "startet" } else { "stoppt" };
        self.servers.note(&id, &format!("[TRM-Craft] Discord: {who} {what} den Server."));
        if !start {
            return match self.servers.stop(&id) {
                Ok(()) => self.discord_edit(d, &format!("{name} ist jetzt aus."), GREY),
                Err(e) => self.discord_edit(d, &e.error, RED),
            };
        }
        if let Err(e) = self.servers.start(&id) {
            return self.discord_edit(d, &e.error, RED);
        }
        self.discord_edit(d, &format!("{name} startet …"), AMBER);
        for _ in 0..300 {
            std::thread::sleep(self.servers.o.second);
            match self.servers.status_of(&id) {
                Status::Running => {
                    let a = self.discord_address(&id).map(|a| format!("\nAdresse: `{a}`")).unwrap_or_default();
                    return self.discord_edit(d, &format!("{name} ist online.{a}"), GREEN);
                }
                Status::Crashed | Status::Stopped => return self.discord_edit(d, &format!("{name} konnte nicht starten."), RED),
                _ => {}
            }
        }
    }

    // ---------- Live-Status und Chat ----------

    fn discord_address(&self, id: &str) -> Option<String> {
        if let Some((t, a)) = lock(&self.discord.addresses).get(id) {
            if now_ms().saturating_sub(*t) < ADDRESS_MS {
                return a.clone();
            }
        }
        let i = self.join_info(&self.servers.record(id).ok()?);
        let bedrock = || Some(format!("{} (Port {})", i["bedrock"]["address"].as_str()?, i["bedrock"]["port"]));
        let a = i["java"]["address"].as_str().map(str::to_string).or_else(bedrock);
        lock(&self.discord.addresses).insert(id.into(), (now_ms(), a.clone()));
        a
    }

    fn discord_card(&self, v: &Value) -> Value {
        let s = |k: &str| v[k].as_str().unwrap_or("");
        let on = v["status"] == "running";
        let (state, color) = match s("status") {
            _ if v["sleeping"] == true => ("Schläft, startet beim Beitreten", AMBER),
            "running" => ("Online", GREEN),
            "starting" => ("Startet …", AMBER),
            "stopping" => ("Stoppt …", AMBER),
            "crashed" => ("Abgestürzt", RED),
            _ => ("Offline", GREY),
        };
        let names: Vec<&str> = v["players"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mut fields = vec![json!({ "name": "Status", "value": state, "inline": true })];
        if on {
            let max = v["maxPlayers"].as_u64().map(|m| format!(" / {m}")).unwrap_or_default();
            fields.push(json!({ "name": "Spieler", "value": format!("{}{max}", names.len()), "inline": true }));
        }
        fields.push(json!({ "name": "Version", "value": s("mcVersion"), "inline": true }));
        if let Some(a) = self.discord_address(s("id")) {
            fields.push(json!({ "name": "Adresse", "value": format!("`{a}`"), "inline": false }));
        }
        if !names.is_empty() {
            let l: String = names
                .iter()
                .map(|n| escape(n))
                .collect::<Vec<_>>()
                .join(", ")
                .chars()
                .take(1000)
                .collect();
            fields.push(json!({ "name": "Gerade online", "value": l, "inline": false }));
        }
        fields.retain(|f| f["value"] != "");
        json!({ "title": escape(s("name")), "color": color, "fields": fields })
    }

    /// Alle anderthalb Sekunden, solange die Verbindung steht: gesammelten Chat senden, Status-Nachricht erneuern.
    fn discord_pulse(&self) {
        if !self.discord.dirty.load(Ordering::SeqCst) && lock(&self.discord.out).is_empty() {
            return;
        }
        self.discord_later(|a| {
            if a.discord.shown.try_lock().is_err() {
                return;
            }
            let out = std::mem::take(&mut *lock(&a.discord.out));
            for (ch, lines) in out {
                let t: String = lines.join("\n").chars().take(1900).collect();
                let b = json!({ "content": t, "allowed_mentions": { "parse": [] } });
                if let Err(e) = a.discord_api("POST", &format!("/channels/{ch}/messages"), Some(&b)) {
                    a.warn(&format!("Chat-Brücke: {}", e.1));
                }
            }
            if a.discord.dirty.swap(false, Ordering::SeqCst) {
                a.discord_board(false);
            }
        });
    }

    /// Schreibt oder bearbeitet die Live-Status-Nachricht. `off`: Die App wird gerade beendet.
    fn discord_board(&self, off: bool) {
        let mut shown = lock(&self.discord.shown);
        let file = self.dirs.data.join("discord.json");
        let old: Value = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let (och, omsg) = (old["channel"].as_str().unwrap_or(""), old["message"].as_str().unwrap_or(""));
        let ch = self.setting("discord")["statusChannel"].as_str().unwrap_or("").to_string();
        if ch != och && !omsg.is_empty() {
            let _ = self.discord_api("DELETE", &format!("/channels/{och}/messages/{omsg}"), None);
            let _ = std::fs::remove_file(&file);
            shown.clear();
        }
        if ch.is_empty() {
            return;
        }
        let mut cards: Vec<Value> = if off {
            vec![
                json!({ "title": "TRM-Craft ist aus", "description": "Der PC mit den Servern ist gerade nicht erreichbar.", "color": GREY }),
            ]
        } else {
            // Test-Server sind nur zum Ausprobieren da, nicht für die Freunde im Kanal.
            let list = self.servers.list();
            list.iter()
                .filter(|v| !v["testOf"].is_string())
                .take(10)
                .map(|v| self.discord_card(v))
                .collect()
        };
        if cards.is_empty() {
            cards.push(json!({ "description": "Es gibt noch keinen Server.", "color": GREY }));
        }
        let now = json!([ch, cards]).to_string();
        if *shown == now {
            return;
        }
        if let Some(l) = cards.last_mut() {
            l["footer"] = json!({ "text": "TRM-Craft · Stand" });
            l["timestamp"] = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true).into();
        }
        let b = json!({ "content": "", "embeds": cards, "allowed_mentions": { "parse": [] } });
        let path = format!("/channels/{ch}/messages");
        let edited = (ch == och && !omsg.is_empty()).then(|| self.discord_api("PATCH", &format!("{path}/{omsg}"), Some(&b)));
        let r = match edited {
            // Die Nachricht wurde in Discord gelöscht: eine neue anlegen.
            None | Some(Err((404, _))) => self.discord_api("POST", &path, Some(&b)).map(|v| {
                let _ = std::fs::write(&file, json!({ "channel": ch, "message": v["id"] }).to_string());
            }),
            Some(r) => r.map(drop),
        };
        match r {
            Ok(()) => *shown = now,
            Err(e) => {
                self.warn(&format!("Discord-Status: {}", e.1));
                // Ohne Netz später noch einmal; fehlende Rechte ändern sich nicht von allein.
                if matches!(e.0, 0 | 429 | 500..) {
                    self.discord.dirty.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    /// Ein Server hat sich geändert.
    pub(crate) fn discord_changed(&self, id: &str, events: &[crate::notify::Event]) {
        self.discord.dirty.store(true, Ordering::SeqCst);
        for e in events {
            match e {
                crate::notify::Event::Join(p) => self.discord_chat(id, format!("*{} ist beigetreten*", escape(p))),
                crate::notify::Event::Leave(p) => self.discord_chat(id, format!("*{} ist gegangen*", escape(p))),
                _ => {}
            }
        }
    }

    /// Eine Logzeile: Chat geht über die Brücke.
    pub(crate) fn discord_line(&self, id: &str, line: &str) {
        if !lock(&self.discord.bridges).contains_key(id) {
            return;
        }
        if let Some((n, t)) = trm_core::logparse::chat(line) {
            self.discord_chat(id, format!("**{}**: {}", escape(&n), escape(&t)));
        }
    }

    fn discord_chat(&self, id: &str, text: String) {
        let Some(ch) = lock(&self.discord.bridges).get(id).cloned() else {
            return;
        };
        let mut o = lock(&self.discord.out);
        let l = o.entry(ch).or_default();
        if l.len() < 40 {
            l.push(text);
        }
    }
}

#[cfg(test)]
#[path = "discord_tests.rs"]
mod tests;
