//! Annahme der Verbindungen und Anmeldung (Passwort oder Schlüssel). Nach der Anmeldung ist nur SFTP erlaubt.

use crate::audit::{Audit, Entry};
use crate::files::Files;
use crate::guard::LoginGuard;
use crate::proxy::{self, Header};
use crate::users::{User, Users};
use crate::vfs::{self, Share};
use crate::{iso_now, keys, lock};
use russh::keys::PublicKey;
use russh::server::{Auth, ChannelOpenHandle, Config, Handler, Msg, PublicKeyOffer, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodKind, MethodSet, SshId};
use serde::Serialize;
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const MAX_ALL: usize = 20;
const MAX_PER_IP: usize = 5;
const MAX_FAILS: u32 = 5;
const LOGIN_TIME: Duration = Duration::from_secs(30);
/// Wartet der Client auf unser Banner, kommt nichts: Danach gilt die Verbindung als normal.
const PROXY_WAIT: Duration = Duration::from_millis(300);

pub struct ServerDir {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Write,
    Delete,
    Rename,
    Mkdir,
    Rmdir,
}

#[derive(Debug, Clone)]
pub struct Change {
    pub user: String,
    pub server_id: String,
    /// Pfad im Server-Ordner, immer mit `/`.
    pub rel: String,
    pub kind: ChangeKind,
}

/// Die Seite der App.
pub trait Host: Send + Sync {
    fn servers(&self) -> Vec<ServerDir>;
    fn changed(&self, c: Change);
    fn connections(&self);
    /// Darf sich diese Gegenstelle verbinden? Gemeint ist die echte TCP-Adresse, nicht die aus dem PROXY-Kopf.
    fn allowed(&self, _peer: IpAddr) -> bool {
        true
    }
}

/// Liegt die Adresse auf diesem PC oder im Heimnetz (mit `tailscale` auch im Tailscale-Netz)?
pub fn is_near(ip: IpAddr, tailscale: bool) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            a.is_loopback() || a.is_private() || a.is_link_local() || (tailscale && x == 100 && (64..128).contains(&y))
        }
        IpAddr::V6(a) => {
            // `fd7a:115c:a1e0::/48` gehört Tailscale und liegt mitten in den privaten Adressen (ULA).
            let tail = a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0];
            a.is_loopback() || a.is_unicast_link_local() || (a.is_unique_local() && (tailscale || !tail))
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Connection {
    pub id: String,
    pub user: String,
    pub ip: String,
    pub since: String,
}

struct Conn {
    ip: IpAddr,
    /// Echte TCP-Gegenstelle; `ip` kann aus dem PROXY-Kopf stammen.
    peer: IpAddr,
    /// Erst nach der Anmeldung gesetzt.
    info: Option<Connection>,
    end: Arc<Notify>,
}

pub struct Shared {
    pub users: Users,
    pub audit: Audit,
    pub(crate) host: Arc<dyn Host>,
    guard: LoginGuard,
    conns: Mutex<HashMap<String, Conn>>,
}

struct Live {
    port: u16,
    task: JoinHandle<()>,
}

pub struct Server {
    pub shared: Arc<Shared>,
    live: Mutex<Option<Live>>,
}

/// Zählt eine Verbindung, solange sie lebt.
struct Slot {
    s: Arc<Shared>,
    id: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let c = lock(&self.s.conns).remove(&self.id);
        if let Some(i) = c.and_then(|c| c.info) {
            self.s.note("logout", &i.user, &i.ip);
            self.s.host.connections();
        }
    }
}

impl Shared {
    fn note(&self, kind: &'static str, user: &str, ip: &str) {
        self.audit.record(Entry {
            kind,
            // Der Name kommt vom Fremden: kurz halten, damit niemand das Protokoll füllt.
            user: user.chars().take(64).collect(),
            ip: ip.into(),
            ..Entry::default()
        });
    }

    fn enter(self: &Arc<Self>, ip: IpAddr, peer: IpAddr) -> Option<(Slot, Arc<Notify>)> {
        let mut id = [0u8; 6];
        getrandom::fill(&mut id).ok()?;
        let id = hex::encode(id);
        let mut m = lock(&self.conns);
        if m.len() >= MAX_ALL * 2 || m.values().filter(|c| c.ip == ip).count() >= MAX_PER_IP {
            return None;
        }
        let end = Arc::new(Notify::new());
        let c = Conn {
            ip,
            peer,
            info: None,
            end: end.clone(),
        };
        m.insert(id.clone(), c);
        Some((Slot { s: self.clone(), id }, end))
    }

    pub fn connections(&self) -> Vec<Connection> {
        let mut l: Vec<Connection> = lock(&self.conns).values().filter_map(|c| c.info.clone()).collect();
        l.sort_by(|a, b| a.since.cmp(&b.since));
        l
    }

    fn end(&self, which: impl Fn(&str, &Conn) -> bool) -> bool {
        let m = lock(&self.conns);
        let hit = m.iter().filter(|(id, c)| which(id, c));
        hit.map(|(_, c)| c.end.notify_one()).count() > 0
    }

    pub fn disconnect(&self, id: &str) -> bool {
        self.end(|i, _| i == id)
    }

    /// Die Zugangsart wurde geändert: trennt, wer jetzt nicht mehr hereindarf.
    pub fn recheck(&self) {
        self.end(|_, c| !self.host.allowed(c.peer));
    }

    pub fn disconnect_user(&self, user: &str) {
        let u = user.to_lowercase();
        self.end(|_, c| c.info.as_ref().is_some_and(|i| i.user == u));
    }
}

impl Server {
    pub fn new(users: PathBuf, audit: PathBuf, host: Arc<dyn Host>) -> Server {
        Server {
            shared: Arc::new(Shared {
                users: Users::open(users),
                audit: Audit::new(audit),
                host,
                guard: LoginGuard::default(),
                conns: Mutex::default(),
            }),
            live: Mutex::default(),
        }
    }

    /// Port, wenn der Server läuft.
    pub fn port(&self) -> Option<u16> {
        lock(&self.live).as_ref().map(|l| l.port)
    }

    /// Lauscht auf `port` (`0` nur in Tests: ein freier).
    pub fn start(&self, rt: &Handle, port: u16, host_key: &str) -> Result<u16, String> {
        let mut live = lock(&self.live);
        if let Some(l) = &*live {
            return Ok(l.port);
        }
        let mut cfg = Config::default();
        cfg.server_id = SshId::Standard("SSH-2.0-TRM-Craft".into());
        cfg.methods = methods();
        cfg.keys = vec![keys::parse_host_key(host_key)?];
        cfg.auth_rejection_time = Duration::from_millis(500);
        cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        cfg.max_auth_attempts = 20;
        cfg.inactivity_timeout = Some(Duration::from_secs(3600));
        cfg.keepalive_interval = Some(Duration::from_secs(60));
        cfg.nodelay = true;
        let cfg = Arc::new(cfg);
        let l = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|e| match e.kind() {
            io::ErrorKind::AddrInUse => {
                format!("Port {port} wird schon von einem anderen Programm benutzt. Wähle einen anderen Port.")
            }
            io::ErrorKind::PermissionDenied => format!("Auf Port {port} darf die App nicht lauschen."),
            _ => format!("Port {port}: {e}"),
        })?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let l = {
            let _in = rt.enter();
            TcpListener::from_std(l).map_err(|e| e.to_string())?
        };
        let s = self.shared.clone();
        let task = rt.spawn(async move {
            loop {
                match l.accept().await {
                    Ok((tcp, from)) => {
                        tokio::spawn(accept(s.clone(), cfg.clone(), tcp, from.ip().to_canonical()));
                    }
                    // Zum Beispiel zu viele offene Dateien: kurz warten statt den Prozessor zu belasten.
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        });
        *live = Some(Live { port, task });
        Ok(port)
    }

    pub fn stop(&self) {
        if let Some(l) = lock(&self.live).take() {
            l.task.abort();
        }
        self.shared.end(|_, _| true);
    }
}

fn methods() -> MethodSet {
    MethodSet::from([MethodKind::PublicKey, MethodKind::Password].as_slice())
}

async fn accept(s: Arc<Shared>, cfg: Arc<Config>, mut tcp: TcpStream, peer: IpAddr) {
    if !s.host.allowed(peer) {
        return;
    }
    let mut ip = peer;
    let mut seen = vec![];
    // Nur Programme auf diesem PC dürfen eine andere Absender-Adresse melden.
    if proxy::is_loopback(ip) {
        let (real, rest) = tokio::time::timeout(PROXY_WAIT, read_header(&mut tcp, &mut seen))
            .await
            .unwrap_or((None, 0));
        ip = real.map_or(ip, |r| r.to_canonical());
        seen.drain(..rest);
    }
    let _ = tcp.set_nodelay(true);
    let (r, w) = tcp.into_split();
    serve(s, cfg, tokio::io::join(io::Cursor::new(seen).chain(r), w), ip, peer).await;
}

/// Liefert die gemeldete Adresse und die Länge des Kopfes. Alles Gelesene bleibt in `b`.
async fn read_header(tcp: &mut TcpStream, b: &mut Vec<u8>) -> (Option<IpAddr>, usize) {
    loop {
        match tcp.read_buf(b).await {
            Ok(n) if n > 0 => {}
            _ => return (None, 0),
        }
        match proxy::parse(b) {
            Header::NeedMore if b.len() < 4096 => {}
            Header::Found { ip, used } => return (ip, used),
            _ => return (None, 0),
        }
    }
}

async fn serve<S>(s: Arc<Shared>, cfg: Arc<Config>, stream: S, ip: IpAddr, peer: IpAddr)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Some((slot, end)) = s.enter(ip, peer) else { return };
    let authed = Arc::new(AtomicBool::new(false));
    let client = Client {
        s: s.clone(),
        id: slot.id.clone(),
        ip,
        user: None,
        fails: 0,
        authed: authed.clone(),
        channels: HashMap::new(),
    };
    let session = async {
        if let Ok((_handle, run)) = russh::server::start_stream(cfg, stream, client).await {
            let _ = run.await;
        }
    };
    let late = async {
        tokio::time::sleep(LOGIN_TIME).await;
        if authed.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = session => {}
        () = late => {}
        () = end.notified() => {}
    }
    drop(slot);
}

struct Client {
    s: Arc<Shared>,
    id: String,
    ip: IpAddr,
    user: Option<User>,
    fails: u32,
    authed: Arc<AtomicBool>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

fn reject() -> Auth {
    Auth::Reject {
        proceed_with_methods: Some(methods()),
        partial_success: false,
    }
}

impl Client {
    /// Bricht die Verbindung ab, wenn Adresse oder Name gesperrt sind.
    fn check_lock(&self, user: &str) -> Result<(), russh::Error> {
        if self.s.guard.locked(self.ip, user, Instant::now()) {
            self.s.note("locked", user, &self.ip.to_string());
            return Err(russh::Error::Disconnect);
        }
        Ok(())
    }

    fn result(&mut self, name: &str, found: Option<User>) -> Result<Auth, russh::Error> {
        let ip = self.ip.to_string();
        let Some(u) = found else {
            self.s.guard.fail(self.ip, name, Instant::now());
            self.s.note("login-failed", name, &ip);
            self.fails += 1;
            return if self.fails >= MAX_FAILS {
                Err(russh::Error::Disconnect)
            } else {
                Ok(reject())
            };
        };
        self.s.guard.success(self.ip, &u.name);
        let mut m = lock(&self.s.conns);
        if m.values().filter(|c| c.info.is_some()).count() >= MAX_ALL {
            return Err(russh::Error::Disconnect);
        }
        if let Some(c) = m.get_mut(&self.id) {
            c.info = Some(Connection {
                id: self.id.clone(),
                user: u.name.clone(),
                ip: ip.clone(),
                since: iso_now(),
            });
        }
        drop(m);
        self.s.note("login", &u.name, &ip);
        self.authed.store(true, Ordering::SeqCst);
        self.user = Some(u);
        self.s.host.connections();
        Ok(Auth::Accept)
    }

    fn known(&self, user: &str, key: &PublicKey) -> Option<User> {
        self.s.users.verify_key(user, key)
    }

    fn shares(&self) -> Vec<Share> {
        let Some(u) = &self.user else { return vec![] };
        let mut all = self.s.host.servers();
        let one = |g: &crate::users::Grant| {
            let i = all.iter().position(|s| s.id == g.server_id)?;
            let s = all.swap_remove(i);
            Some(Share {
                id: s.id,
                name: s.name,
                dir: s.dir,
                write: g.write,
                slug: String::new(),
            })
        };
        vfs::with_slugs(u.grants.iter().filter_map(one).collect())
    }
}

impl Handler for Client {
    type Error = russh::Error;

    async fn auth_none(&mut self, _: &str) -> Result<Auth, russh::Error> {
        Ok(reject())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, russh::Error> {
        self.check_lock(user)?;
        let (s, n, p) = (self.s.clone(), user.to_string(), password.to_string());
        let found = tokio::task::spawn_blocking(move || s.users.verify_password(&n, &p)).await;
        self.result(user, found.unwrap_or(None))
    }

    async fn auth_publickey_offered(&mut self, user: &str, o: PublicKeyOffer<'_>) -> Result<Auth, russh::Error> {
        self.check_lock(user)?;
        // Programme probieren oft mehrere Schlüssel durch; das zählt nicht als Fehlversuch.
        Ok(if self.known(user, o.public_key).is_some() {
            Auth::Accept
        } else {
            reject()
        })
    }

    async fn auth_publickey(&mut self, user: &str, k: VerifiedPublicKey<'_>) -> Result<Auth, russh::Error> {
        self.check_lock(user)?;
        let found = self.known(user, k.public_key);
        self.result(user, found)
    }

    async fn channel_open_session(&mut self, c: Channel<Msg>, reply: ChannelOpenHandle, _: &mut Session) -> Result<(), russh::Error> {
        self.channels.insert(c.id(), c);
        reply.accept().await;
        Ok(())
    }

    async fn channel_close(&mut self, c: ChannelId, _: &mut Session) -> Result<(), russh::Error> {
        self.channels.remove(&c);
        Ok(())
    }

    async fn subsystem_request(&mut self, c: ChannelId, name: &str, s: &mut Session) -> Result<(), russh::Error> {
        let Some(ch) = self.channels.remove(&c).filter(|_| name == "sftp") else {
            return s.channel_failure(c);
        };
        s.channel_success(c)?;
        let name = self.user.as_ref().map(|u| u.name.clone()).unwrap_or_default();
        let files = Files::new(self.s.clone(), self.shares(), name, self.ip);
        russh_sftp::server::run(ch.into_stream(), files).await;
        Ok(())
    }

    async fn shell_request(&mut self, c: ChannelId, s: &mut Session) -> Result<(), russh::Error> {
        s.channel_failure(c)
    }

    async fn exec_request(&mut self, c: ChannelId, _: &[u8], s: &mut Session) -> Result<(), russh::Error> {
        s.channel_failure(c)
    }

    async fn pty_request(
        &mut self,
        c: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        s: &mut Session,
    ) -> Result<(), russh::Error> {
        s.channel_failure(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_home_network_and_tailscale_are_near() {
        let near = |s: &str| {
            let ip = s.parse().unwrap_or(IpAddr::V4(Ipv4Addr::BROADCAST));
            (is_near(ip, false), is_near(ip, true))
        };
        for home in [
            "127.0.0.1",
            "192.168.1.5",
            "10.1.2.3",
            "172.31.0.1",
            "169.254.3.4",
            "::1",
            "fe80::1",
            "fd00::5",
            "::ffff:192.168.1.5",
        ] {
            assert_eq!(near(home), (true, true), "{home}");
        }
        for tail in ["100.64.0.1", "100.127.255.254", "::ffff:100.101.102.103", "fd7a:115c:a1e0::1"] {
            assert_eq!(near(tail), (false, true), "{tail}");
        }
        for far in [
            "203.0.113.7",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert_eq!(near(far), (false, false), "{far}");
        }
    }
}
