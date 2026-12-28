//! Fernzugriff: verbindet den API-Server (`trm-remote`) mit der App, dazu Kopplung und Cloudflare-Tunnel.

use crate::net::cftunnel::{self, Meta, Runner};
use crate::notify::Event;
use crate::servers::{bad, err, internal, lock, now_ms};
use crate::{App, Services};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use trm_core::process::Status;
use trm_platform::AppDirs;
use trm_remote::devices::{Perms, PAIR_MS};
use trm_remote::guard::Role;
use trm_remote::protocol::{ApiError, ErrorCode, PROTOCOL_VERSION};
use trm_remote::server::{Backend, Config, Info, Server, Tls};
use trm_remote::uploads::{Placed, Undo, UploadHost};

type Link = Arc<OnceLock<Weak<App>>>;

pub(crate) struct Remote {
    pub(crate) server: Arc<Server>,
    /// Auch für den kleinen Server der Modpacks.
    pub(crate) side: Arc<dyn Backend>,
    tunnel: Arc<Runner>,
    meta_file: PathBuf,
    error: Mutex<Option<String>>,
    /// Einstellungen, mit denen der Server gerade läuft. Die Sperre hält zwei Abgleiche auseinander.
    applied: Mutex<Value>,
    /// Nur einer ändert den Port des Tunnels bei Cloudflare.
    route: Mutex<()>,
    pending: AtomicBool,
}

/// Die App aus Sicht des API-Servers.
struct Side(Link);

impl Side {
    fn app(&self) -> Option<Arc<App>> {
        self.0.get().and_then(Weak::upgrade)
    }
}

const ROUTE: &str = "Der Cloudflare-Tunnel zeigt noch auf den alten Port";
const CLOSED: &str = "Die App wird beendet.";

impl UploadHost for Side {
    fn limit_bytes(&self) -> u64 {
        let mb = self.app().and_then(|a| a.setting("remote")["uploadLimitMb"].as_u64());
        mb.unwrap_or(0) * 1_048_576
    }
    fn server_name(&self, id: &str) -> Option<String> {
        self.app()?.servers.record(id).ok().map(|r| r.name)
    }
    fn place(&self, id: &str, file: &Path, name: &str) -> Result<Placed, String> {
        self.app().ok_or(CLOSED)?.place_upload(id, file, name)
    }
    fn restart(&self, id: &str) -> Result<bool, String> {
        let a = self.app().ok_or(CLOSED)?;
        if a.servers.status_of(id) != Status::Running {
            return Ok(false);
        }
        a.servers.restart_with_warning(id, 30).map(|()| true).map_err(|e| e.error)
    }
    fn undo(&self, id: &str, kind: &str, undo: &Undo) -> Result<(), String> {
        self.app().ok_or(CLOSED)?.undo_upload(id, kind, undo)
    }
    fn upload_changed(&self, record: &Value) {
        if let Some(a) = self.app() {
            a.servers.emit("remote.upload", record.clone());
        }
    }
}

impl Backend for Side {
    fn config(&self) -> Config {
        let a = self.app();
        let s = a.as_ref().map(|a| a.setting("remote")).unwrap_or_default();
        let role = serde_json::from_value(s["maxRole"].clone()).unwrap_or(Role::Viewer);
        Config {
            enabled: s["enabled"] == true,
            direct: s["mode"] == "direct",
            port: s["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0),
            origins: serde_json::from_value(s["allowedOrigins"].clone()).unwrap_or_default(),
            public_host: a.map(|a| a.remote_host(&s)).unwrap_or_default(),
            max_role: role.min(Role::Admin),
        }
    }
    fn info(&self) -> Info {
        let a = self.app();
        Info {
            app_version: a.as_ref().map(|a| a.version.clone()).unwrap_or_default(),
            device_name: a.map(|a| a.device_name()).unwrap_or_default(),
        }
    }
    fn exec(&self, command: &str, args: Value) -> Result<Value, ApiError> {
        self.app().ok_or_else(|| internal(CLOSED))?.handle(command, args)
    }
    fn summaries(&self) -> Value {
        self.app().map(|a| a.summaries()).unwrap_or_default()
    }
    fn changed(&self) {
        if let Some(a) = self.app() {
            a.remote_changed();
        }
    }
    fn pack(&self, token: &str, file: bool) -> Option<trm_remote::share::Pack> {
        self.app()?.pack_serve(token, file)
    }
}

impl Remote {
    pub fn new(dirs: &AppDirs, o: &crate::servers::Options, with: &Services, link: Link) -> Remote {
        let side = Arc::new(Side(link.clone()));
        let up = dirs.data.join("uploads");
        let server = Server::new(dirs.data.join("remote-devices.json"), &up, side.clone(), side.clone(), o.second);
        let changed = move |i: &cftunnel::Info| {
            let Some(a) = link.get().and_then(Weak::upgrade) else { return };
            a.remote_changed();
            if i.phase == "connected" && i.reachable.is_none() {
                let origin = a.setting("remote")["allowedOrigins"][0].as_str().map(str::to_string);
                let rt = a.servers.o.rt.clone();
                rt.spawn_blocking(move || origin.map(|x| a.remote.tunnel.check(&x)));
            }
        };
        let dir = dirs.tools.join("cloudflared");
        let tunnel = Runner::new(dir, o.http.clone(), with.sys.clone(), Box::new(changed), o.second);
        let r = Remote {
            server,
            side,
            tunnel,
            meta_file: dirs.data.join("remote-tunnel.json"),
            error: Mutex::default(),
            applied: Mutex::default(),
            route: Mutex::default(),
            pending: AtomicBool::new(false),
        };
        let m = r.meta();
        r.tunnel
            .configured(m.as_ref().map(|m| m.host.as_str()), m.as_ref().is_some_and(|m| m.service));
        r
    }

    fn meta(&self) -> Option<Meta> {
        serde_json::from_slice(&std::fs::read(&self.meta_file).ok()?).ok()
    }

    fn save_meta(&self, m: &Meta) -> Result<(), ApiError> {
        crate::files::write_atomic(&self.meta_file, json!(m).to_string().as_bytes()).map_err(internal)
    }
}

/// Herkunft (`https://name[:port]`) einer Adresse. `http` nur für den eigenen Rechner.
fn origin_of(url: &str) -> Option<String> {
    let u = url.trim();
    let (scheme, rest) = u.split_once("://")?;
    let scheme = scheme.to_lowercase();
    let host = rest.split(['/', '?', '#']).next()?.to_lowercase();
    let (name, port) = host.split_once(':').map_or((host.as_str(), None), |(n, p)| (n, Some(p)));
    let fine = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
    if !fine || port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    let default = match scheme.as_str() {
        "https" => "443",
        "http" if name == "localhost" => "80",
        _ => return None,
    };
    Some(match port.filter(|p| *p != default) {
        Some(p) => format!("{scheme}://{name}:{p}"),
        None => format!("{scheme}://{name}"),
    })
}

impl App {
    pub(crate) fn device_name(&self) -> String {
        let s = self.setting("remote");
        let n = s["deviceName"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
        n.unwrap_or_else(|| sysinfo::System::host_name().unwrap_or_else(|| "PC".into()))
    }

    fn remote_host(&self, s: &Value) -> String {
        let own = s["publicHost"].as_str().unwrap_or_default();
        if own.is_empty() {
            self.remote.meta().map(|m| m.host).unwrap_or_default()
        } else {
            own.to_string()
        }
    }

    /// Kompakter Überblick für `hello` und `snapshot`.
    fn summaries(&self) -> Value {
        let one = |s: &Value| {
            let id = s["id"].as_str().unwrap_or_default();
            let mut v = json!({
                "id": id, "name": s["name"], "edition": s["edition"], "loader": s["loader"], "mcVersion": s["mcVersion"],
                "status": s["status"], "players": s["players"], "port": s["port"],
                "uptimeMs": s["startedAt"].as_u64().map(|t| now_ms().saturating_sub(t)),
            });
            if let Some(x) = self.servers.last_sample(id) {
                v["cpu"] = json!(x.cpu);
                v["ramMb"] = json!(x.ram_mb);
                if let Some(t) = x.tps {
                    v["tps"] = json!(t);
                }
            }
            if s["lastCrash"].is_object() {
                v["crash"] = json!({ "kind": s["lastCrash"]["kind"], "message": s["lastCrash"]["message"] });
            }
            v
        };
        self.servers.list().iter().map(one).collect()
    }

    pub(crate) fn remote_status(&self) -> Value {
        let s = self.setting("remote");
        let r = &self.remote;
        let meta = r.meta();
        let port = s["port"].clone();
        let url = if s["mode"] == "tunnel" {
            meta.as_ref().map(|m| format!("https://{}", m.host))
        } else {
            Some(self.remote_host(&s))
                .filter(|h| !h.is_empty())
                .map(|h| format!("https://{h}:{port}"))
        };
        let now = now_ms();
        let sessions = r.server.sessions().list(now);
        let offer = r.server.pairing().current(now);
        let devices = r.server.devices();
        let list: Vec<Value> = sessions
            .iter()
            .map(|x| json!({ "id": x.id, "user": x.user, "role": x.role, "device": devices.name(&x.device_id).unwrap_or("?"), "since": x.since }))
            .collect();
        let live = r.server.port();
        let mut v = json!({
            "enabled": s["enabled"], "listening": live.is_some(), "mode": s["mode"], "port": live.map_or(port, Value::from),
            "tunnel": r.tunnel.info(), "devices": devices.count(), "sessions": list,
        });
        if let Some(u) = url {
            v["publicUrl"] = u.into();
        }
        if let Some(o) = offer {
            v["pairing"] = json!({ "code": o.code, "expiresAt": o.expires_at });
        }
        if let Some(e) = &*lock(&r.error) {
            v["lastError"] = e.as_str().into();
        }
        v
    }

    /// Meldet den neuen Stand gebündelt: Viele Änderungen kurz nacheinander ergeben eine Meldung.
    pub(crate) fn remote_changed(&self) {
        if self.remote.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.me.clone();
        self.servers.o.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Some(a) = me.upgrade() {
                a.remote.pending.store(false, Ordering::SeqCst);
                a.servers.emit("remote.status", a.remote_status());
            }
        });
    }

    /// Leitet Ereignisse an verbundene Browser weiter.
    pub(crate) fn remote_event(&self, name: &str, p: &Value) {
        // Diese Ereignisse gehören nur in die App: Sie enthalten den Kopplungscode oder alle Einstellungen.
        if !matches!(name, "remote.status" | "settings.changed") {
            self.remote.server.forward(name, p);
        }
    }

    pub(crate) fn remote_server_events(&self, v: &Value, list: &[Event]) {
        for e in list {
            let (kind, player) = match e {
                Event::Started => ("started", None),
                Event::Stopped => ("stopped", None),
                Event::Crashed => ("crashed", None),
                Event::Join(p) => ("join", Some(p)),
                Event::Leave(p) => ("leave", Some(p)),
            };
            let mut m = json!({ "id": v["id"], "name": v["name"], "kind": kind });
            if let Some(p) = player {
                m["player"] = p.as_str().into();
            }
            if kind == "crashed" && v["lastCrash"]["message"].is_string() {
                m["detail"] = v["lastCrash"]["message"].clone();
            }
            self.remote.server.forward("servers.event", &m);
        }
    }

    // ---------- Einstellungen anwenden ----------

    /// Bringt Server und Tunnel im Hintergrund auf den Stand der Einstellungen.
    pub(crate) fn remote_sync(&self) {
        let me = self.me.clone();
        self.servers.o.rt.spawn_blocking(move || {
            if let Some(a) = me.upgrade() {
                a.remote_apply();
            }
        });
    }

    pub(crate) fn remote_apply(&self) {
        let r = &self.remote;
        let mut applied = lock(&r.applied);
        if self.servers.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let s = self.setting("remote");
        let key = json!([s["mode"], s["port"], s["publicHost"], s["tlsCertPath"], s["tlsKeyPath"]]);
        let on = s["enabled"] == true;
        if !on {
            r.server.stop();
            r.tunnel.stop();
            *lock(&r.error) = None;
        } else if r.server.port().is_none() || *applied != key {
            let e = self.remote_tls(&s).and_then(|t| r.server.start(&self.servers.o.rt, t)).err();
            if e.is_some() {
                r.server.stop();
            }
            *lock(&r.error) = e;
        }
        *applied = key;
        drop(applied);
        if on && s["mode"] == "tunnel" {
            self.tunnel_follow();
            self.tunnel_run();
        } else if r.tunnel.running() {
            r.tunnel.stop();
        }
        self.remote_changed();
    }

    fn remote_tls(&self, s: &Value) -> Result<Option<Tls>, String> {
        if s["mode"] != "direct" {
            return Ok(None);
        }
        let read = |k: &str| {
            let p = s[k].as_str().filter(|p| !p.is_empty())?;
            std::fs::read(p).ok()
        };
        let (Some(cert), Some(key)) = (read("tlsCertPath"), read("tlsKeyPath")) else {
            return Err("Für den Direktmodus fehlen Zertifikat und Schlüssel (PEM-Dateien).".into());
        };
        Ok(Some(Tls { cert, key }))
    }

    /// Der Tunnel zeigt bei Cloudflare auf einen festen lokalen Port. Nach einer Änderung muss er mit umziehen.
    fn tunnel_follow(&self) {
        let r = &self.remote;
        let _one = lock(&r.route);
        let port = self.setting("remote")["port"].as_u64().and_then(|p| u16::try_from(p).ok());
        let (Some(mut m), Some(port)) = (r.meta(), port) else { return };
        if m.port == Some(port) {
            return;
        }
        let done = self
            .cloudflare()
            .map_err(|e| e.error)
            .and_then(|c| cftunnel::point_to(&c, &m, port));
        let known = m.port.is_some();
        let done = done.and_then(|()| {
            m.port = Some(port);
            r.save_meta(&m).map_err(|e| e.error)
        });
        let mut shown = lock(&r.error);
        match done {
            Ok(()) => {
                if shown.as_ref().is_some_and(|e| e.starts_with(ROUTE)) {
                    *shown = None;
                }
            }
            Err(e) => {
                self.warn(&format!("{ROUTE}: {e}"));
                // Ältere Einrichtungen kennen ihren Port nicht; dort stimmt er meistens.
                if known && shown.is_none() {
                    *shown = Some(format!("{ROUTE}: {e}"));
                }
            }
        }
    }

    fn tunnel_run(&self) {
        let t = &self.remote.tunnel;
        let Some(token) = self.vault.get("cftunnel") else { return };
        if self.remote.meta().is_some() && !t.running() && !t.info().service_installed {
            t.start(&token);
        }
    }

    pub(crate) fn remote_stop(&self) {
        self.remote.tunnel.stop();
        self.remote.server.stop();
    }

    // ---------- Befehle ----------

    pub(crate) fn remote_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("remote.")?;
        let r = &self.remote;
        let text = |k: &str| a[k].as_str().unwrap_or_default().trim().to_string();
        let id = || a.as_str().ok_or_else(|| bad("Es fehlt die Kennung."));
        let null = |()| Value::Null;
        let out = match what {
            "status" => Ok(self.remote_status()),
            "pairStart" => {
                let perms = Perms {
                    upload: a["upload"] == true,
                };
                let made = r.server.pairing().start(perms, now_ms()).map_err(internal);
                let me = self.me.clone();
                self.servers.o.rt.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(PAIR_MS + 500)).await;
                    if let Some(a) = me.upgrade() {
                        a.remote_changed();
                    }
                });
                made.map(|()| self.remote_status())
            }
            "pairCancel" => {
                r.server.pairing().cancel();
                Ok(Value::Null)
            }
            "claim" => self.remote_claim(&text("siteUrl"), &text("code"), a["upload"] == true).map(null),
            "devices" => {
                let live = r.server.sessions().list(now_ms());
                let count = |id: &str| live.iter().filter(|s| s.device_id == id).count();
                Ok(Value::from(r.server.devices().list(count)))
            }
            "revoke" => id().and_then(|i| {
                // Erst das Gerät, dann seine Sitzungen: Umgekehrt könnte dazwischen eine neue Sitzung entstehen.
                let gone = r.server.devices().revoke(i);
                r.server.close_device(i);
                gone.map(|_| Value::Null).map_err(internal)
            }),
            "tunnel.setup" => self.tunnel_setup(&text("domain"), &text("sub")),
            "tunnel.start" => {
                self.tunnel_run();
                Ok(Value::Null)
            }
            "tunnel.stop" => {
                r.tunnel.stop();
                Ok(Value::Null)
            }
            "tunnel.service" => self.tunnel_service(a["install"] == true).map(null),
            "tunnel.remove" => self.tunnel_remove().map(null),
            "uploads" => Ok(r.server.uploads.history()),
            "undo" => id().and_then(|i| r.server.uploads.undo(i)).map(null),
            _ => return None,
        };
        if !matches!(what, "status" | "devices" | "uploads") {
            self.remote_changed();
        }
        Some(out)
    }

    /// Die Webseite zeigt einen Code, der in der App eingegeben wird. Das Geräte-Token geht nur an eine freigegebene Webseite.
    fn remote_claim(&self, site: &str, code: &str, upload: bool) -> Result<(), ApiError> {
        let s = self.setting("remote");
        let origin = origin_of(site).ok_or_else(|| bad("Die Adresse der Webseite muss mit https:// beginnen."))?;
        if !s["allowedOrigins"].as_array().is_some_and(|l| l.iter().any(|o| *o == origin)) {
            return Err(bad(format!(
                "{origin} ist nicht unter „Erlaubte Webseiten“ eingetragen. Trage sie zuerst dort ein."
            )));
        }
        let status = self.remote_status();
        let url = status["publicUrl"].as_str().ok_or_else(|| {
            bad("Richte zuerst den Cloudflare-Tunnel (oder den Direktmodus) ein, damit die Webseite die App erreichen kann.")
        })?;
        if !(4..=24).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(bad("Der Code sieht nicht richtig aus."));
        }
        let role = serde_json::from_value(s["maxRole"].clone()).unwrap_or(Role::Viewer);
        let host = origin.split("://").nth(1).unwrap_or(&origin);
        let perms = Perms { upload };
        let (d, token) = self
            .remote
            .server
            .devices()
            .add(host, perms, role, Some(&origin), now_ms())
            .map_err(internal)?;
        let body = json!({ "code": code, "apiUrl": url, "deviceToken": token, "deviceId": d.id, "deviceName": self.device_name(), "perms": perms, "maxRole": d.role, "protocolVersion": PROTOCOL_VERSION });
        let sent = self.servers.o.http.request(
            "POST",
            &format!("{origin}/api/trm/claim"),
            &[("content-type", "application/json")],
            Some(&body.to_string()),
        );
        let e = match sent {
            Ok((200..=299, _)) => return Ok(()),
            Ok((404, _)) => err(ErrorCode::NotFound, "Der Code ist falsch oder abgelaufen."),
            Ok((c, _)) => err(ErrorCode::Network, format!("Die Webseite hat die Kopplung abgelehnt ({c}).")),
            Err(e) => err(ErrorCode::Network, e),
        };
        let _ = self.remote.server.devices().revoke(&d.id);
        Err(e)
    }

    fn tunnel_setup(&self, domain: &str, sub: &str) -> Result<Value, ApiError> {
        let cf = self
            .cloudflare()
            .map_err(|_| bad("Speichere zuerst unter „Netzwerk“ deinen Cloudflare-API-Token."))?;
        let port = self.setting("remote")["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(0);
        let (mut meta, token) = cftunnel::setup(&cf, domain, sub, port).map_err(|e| err(ErrorCode::Network, e))?;
        let t = &self.remote.tunnel;
        meta.service = t.info().service_installed;
        self.vault.set("cftunnel", &token).map_err(internal)?;
        self.remote.save_meta(&meta)?;
        t.stop();
        t.configured(Some(&meta.host), meta.service);
        self.patch_settings(json!({ "remote": { "mode": "tunnel", "publicHost": meta.host } }))?;
        self.remote_apply();
        Ok(self.remote_status())
    }

    fn tunnel_service(&self, install: bool) -> Result<(), ApiError> {
        let mut meta = self.remote.meta().ok_or_else(|| bad("Richte zuerst den Tunnel ein."))?;
        let token = self.vault.get("cftunnel").filter(|_| install);
        if install && token.is_none() {
            return Err(bad("Richte zuerst den Tunnel ein."));
        }
        self.remote.tunnel.service(token.as_deref()).map_err(internal)?;
        meta.service = install;
        self.remote.save_meta(&meta)?;
        if !install {
            self.remote_apply();
        }
        Ok(())
    }

    fn tunnel_remove(&self) -> Result<(), ApiError> {
        let r = &self.remote;
        let mut problem = None;
        if r.tunnel.info().service_installed {
            problem = r.tunnel.service(None).err();
        }
        r.tunnel.stop();
        if let Some(m) = r.meta() {
            let done = self.cloudflare().map_err(|e| e.error).and_then(|c| cftunnel::remove(&c, &m));
            problem = done.err().map(|e| format!("Cloudflare-Eintrag nicht gelöscht: {e}")).or(problem);
        }
        // Der Token gehört zu einem gelöschten Tunnel. Bleibt er liegen, ist das nur ein Hinweis wert.
        problem = problem.or(self.vault.delete("cftunnel").err());
        let _ = std::fs::remove_file(&r.meta_file);
        r.tunnel.configured(None, false);
        self.patch_settings(json!({ "remote": { "publicHost": "" } }))?;
        *lock(&r.error) = problem;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::origin_of;

    #[test]
    fn origins() {
        let o = |u| origin_of(u);
        assert_eq!(o("https://TRMcoding.store/panel?x").as_deref(), Some("https://trmcoding.store"));
        assert_eq!(o("https://a.de:443").as_deref(), Some("https://a.de"));
        assert_eq!(o("http://localhost:3000/").as_deref(), Some("http://localhost:3000"));
        for u in ["http://a.de", "https://a@b.de", "a.de", "https://", "javascript://x"] {
            assert_eq!(o(u), None, "{u}");
        }
    }
}
