//! Verbindet den SFTP-Server mit Einstellungen, Schlüsselbund und Oberfläche.

use crate::servers::{bad, err, internal, lock};
use crate::{net::tailscale, App};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use trm_platform::AppDirs;
use trm_remote::protocol::{ApiError, ErrorCode};
use trm_sftp::server::{is_near, Change, ChangeKind, Host, Server, ServerDir};
use trm_sftp::{keys, users};

const HOST_KEY: &str = "sftp-hostkey";

pub(crate) struct Sftp {
    pub(crate) server: Server,
    error: Mutex<Option<String>>,
    /// Hält den Host-Key bereit, damit der Schlüsselbund nicht bei jeder Anzeige gefragt wird.
    key: Mutex<Option<String>>,
    tail: Mutex<Option<(Instant, Value)>>,
    pending: AtomicBool,
}

struct Side(Arc<OnceLock<Weak<App>>>);

impl Side {
    fn app(&self) -> Option<Arc<App>> {
        self.0.get().and_then(Weak::upgrade)
    }
}

impl Host for Side {
    fn servers(&self) -> Vec<ServerDir> {
        let Some(a) = self.app() else { return vec![] };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let one = |s: &Value| {
            let id = text(&s["id"]);
            ServerDir {
                dir: a.servers.server_dir(&id),
                name: text(&s["name"]),
                id,
            }
        };
        a.servers.list().iter().map(one).collect()
    }

    fn changed(&self, c: Change) {
        if let Some(a) = self.app() {
            a.sftp_file_changed(&c);
        }
    }

    fn connections(&self) {
        if let Some(a) = self.app() {
            a.sftp_changed();
        }
    }

    fn allowed(&self, peer: IpAddr) -> bool {
        self.app().is_some_and(|a| may_enter(&a.setting("sftp")["access"], peer))
    }
}

/// „Nur Heimnetz“ oder „Heimnetz und Tailscale“. Aus dem Internet kommt so oder so niemand direkt herein.
fn may_enter(access: &Value, peer: IpAddr) -> bool {
    is_near(peer, access == "tailscale")
}

impl Sftp {
    pub(crate) fn new(dirs: &AppDirs, link: Arc<OnceLock<Weak<App>>>) -> Sftp {
        Sftp {
            server: Server::new(
                dirs.data.join("sftp-users.json"),
                dirs.logs.join("sftp-audit.log"),
                Arc::new(Side(link)),
            ),
            error: Mutex::default(),
            key: Mutex::default(),
            tail: Mutex::default(),
            pending: AtomicBool::new(false),
        }
    }

    pub(crate) fn last_error(&self) -> Option<String> {
        lock(&self.error).clone()
    }
}

/// Liegt die Datei als Mod oder Plugin direkt in `mods/` bzw. `plugins/`?
fn is_mod(rel: &str) -> bool {
    let r = rel.to_lowercase();
    let name = r.strip_prefix("mods/").or_else(|| r.strip_prefix("plugins/"));
    name.is_some_and(|n| n.ends_with(".jar") && !n.contains('/'))
}

/// Wurde ein ganzer Ordner zu `mods` oder `plugins`?
fn is_mod_dir(rel: &str) -> bool {
    ["mods", "plugins"].contains(&rel.to_lowercase().as_str())
}

/// Dateien, die der Server nur beim Start liest.
fn is_config(rel: &str) -> bool {
    let r = rel.to_lowercase();
    ["server.properties", "ops.json", "whitelist.json", "eula.txt"].contains(&r.as_str())
        || r.starts_with("config/")
        || [".yml", ".yaml", ".toml"].iter().any(|e| r.ends_with(e))
}

impl App {
    fn sftp_file_changed(&self, c: &Change) {
        let Some(s) = self.servers.view(&c.server_id) else { return };
        let running = matches!(s["status"].as_str(), Some("running" | "starting"));
        // Umbenennen bringt genauso neuen Inhalt an seinen Platz: Viele Programme laden erst unter einem Zwischennamen hoch.
        let written = matches!(c.kind, ChangeKind::Write | ChangeKind::Rename);
        let jar = written && is_mod(&c.rel);
        let folder = c.kind == ChangeKind::Rename && is_mod_dir(&c.rel);
        self.servers.emit(
            "sftp.change",
            json!({
                "serverId": c.server_id, "serverName": s["name"], "rel": c.rel, "kind": c.kind, "user": c.user,
                "running": running, "isMod": jar, "needsRestart": running && written && (jar || folder || is_config(&c.rel)),
            }),
        );
        if folder {
            self.scan_later(&c.server_id);
        } else if jar {
            let (me, id) = (self.me.clone(), c.server_id.clone());
            let file = c.rel.split('/').fold(self.servers.server_dir(&id), |p, s| p.join(s));
            self.servers.o.rt.spawn_blocking(move || {
                if let Some(a) = me.upgrade() {
                    if let Err(e) = a.scan(&id, Some(&[file])) {
                        a.warn(&format!("Sicherheitscheck nach SFTP-Upload fehlgeschlagen: {}", e.error));
                    }
                }
            });
        }
    }

    /// Host-Key: beim ersten Start erzeugt und im Schlüsselbund abgelegt.
    fn sftp_key(&self, create: bool) -> Result<Option<String>, String> {
        let mut have = lock(&self.sftp.key);
        if have.is_none() {
            // Ist der Schlüsselbund nur gesperrt, darf kein neuer Schlüssel entstehen: Alle Clients würden vor einem Angriff warnen.
            *have = self.vault.look(HOST_KEY)?;
        }
        if have.is_none() && create {
            let k = keys::generate_host_key()?;
            self.vault.set(HOST_KEY, &k)?;
            *have = Some(k);
        }
        Ok(have.clone())
    }

    /// Startet oder stoppt den Server passend zu den Einstellungen, ohne den Aufrufer warten zu lassen.
    pub(crate) fn sftp_sync(&self) {
        let me = self.me.clone();
        self.servers.o.rt.spawn_blocking(move || {
            if let Some(a) = me.upgrade() {
                a.sftp_apply();
            }
        });
    }

    fn sftp_apply(&self) {
        let mut error = lock(&self.sftp.error);
        if self.servers.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let s = self.setting("sftp");
        let srv = &self.sftp.server;
        let want = s["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|_| s["enabled"] == true);
        srv.shared.recheck();
        if srv.port() == want && error.is_none() {
            return;
        }
        if srv.port() != want {
            srv.stop();
        }
        *error = want.and_then(|port| {
            let key = self.sftp_key(true).and_then(|k| k.ok_or_else(|| "Es fehlt der Host-Key.".into()));
            key.and_then(|k| srv.start(&self.servers.o.rt, port, &k)).err()
        });
        if let Some(e) = &*error {
            self.warn(&format!("SFTP-Server konnte nicht starten: {e}"));
        }
        drop(error);
        self.sftp_changed();
    }

    fn sftp_tailscale(&self, fresh: bool) -> Value {
        let mut t = lock(&self.sftp.tail);
        if let Some((_, v)) = t.as_ref().filter(|(at, _)| !fresh && at.elapsed() < Duration::from_secs(30)) {
            return v.clone();
        }
        let v = tailscale::detect(self.sys.as_ref());
        *t = Some((Instant::now(), v.clone()));
        v
    }

    fn sftp_status(&self) -> Value {
        let s = self.setting("sftp");
        let tail = self.sftp_tailscale(false);
        let port = &s["port"];
        let mut addresses: Vec<Value> = self
            .sys
            .local_ips()
            .iter()
            .take(3)
            .map(|ip| json!({ "kind": "local", "label": "Heimnetz", "host": ip, "port": port, "note": "Nur im selben WLAN oder Netzwerk erreichbar." }))
            .collect();
        if tail["running"] == true {
            let host = tail["dnsName"].as_str().or(tail["ips"][0].as_str());
            addresses.push(json!({
                "kind": "tailscale", "label": "Tailscale", "host": host, "port": port,
                "note": "Auf deinem Handy oder Laptop muss Tailscale mit demselben Konto laufen.",
            }));
        }
        let sh = &self.sftp.server.shared;
        let mut v = json!({
            "enabled": s["enabled"], "running": self.sftp.server.port().is_some(), "port": port, "access": s["access"],
            "connections": sh.connections(), "users": sh.users.views(), "addresses": addresses, "tailscale": tail,
        });
        if let Some(e) = &*lock(&self.sftp.error) {
            v["error"] = json!(e);
        }
        if let Ok(Some(f)) = self.sftp_key(false).map(|k| k.and_then(|k| keys::fingerprint(&k).ok())) {
            v["fingerprint"] = json!(f);
        }
        v
    }

    /// Meldet den neuen Stand gebündelt an die Oberfläche.
    fn sftp_changed(&self) {
        if self.sftp.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.me.clone();
        self.servers.o.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(a) = me.upgrade() {
                    a.sftp.pending.store(false, Ordering::SeqCst);
                    a.servers.emit("sftp.status", a.sftp_status());
                }
            })
            .await;
        });
    }

    /// Ein Server wurde gelöscht: Freigaben entfernen und betroffene Verbindungen trennen.
    pub(crate) fn sftp_forget(&self, id: &str) {
        let sh = &self.sftp.server.shared;
        match sh.users.drop_server(id) {
            Ok(l) if l.is_empty() => {}
            Ok(l) => {
                l.iter().for_each(|u| sh.disconnect_user(u));
                self.sftp_changed();
            }
            Err(e) => self.warn(&format!("SFTP-Freigaben: {e}")),
        }
    }

    fn sftp_set(&self, patch: &Value) -> Result<Value, ApiError> {
        let new = lock(&self.settings).update(&json!({ "sftp": patch }))?;
        self.settings_changed(new);
        self.sftp_apply();
        Ok(self.sftp_status())
    }

    pub(crate) fn sftp_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("sftp.")?;
        let sh = &self.sftp.server.shared;
        let user = |r: Result<users::View, String>| {
            let v = r.map(|v| json!(v)).map_err(|e| bad(&e));
            self.sftp_changed();
            v
        };
        let name = || a["name"].as_str().or(a.as_str()).unwrap_or_default();
        Some(match what {
            "status" => Ok(self.sftp_status()),
            "setEnabled" => self.sftp_set(&json!({ "enabled": a })),
            "setPort" if !a.as_u64().is_some_and(|p| (1024..=65535).contains(&p)) => {
                Err(bad("Der Port muss zwischen 1024 und 65535 liegen."))
            }
            "setPort" => self.sftp_set(&json!({ "port": a })),
            "setAccess" => self.sftp_set(&json!({ "access": a })),
            "tailscale" => Ok(self.sftp_tailscale(true)),
            "users.create" => match serde_json::from_value(a.clone()) {
                Ok(u) => user(sh.users.create(u)),
                Err(_) => Err(bad("Ungültige Angaben zum Benutzer.")),
            },
            "users.update" => match serde_json::from_value::<users::Patch>(a.clone()) {
                Ok(p) => {
                    // Rechte oder Zugang geändert: laufende Verbindungen dieses Benutzers neu aufbauen lassen.
                    let kick = p.grants.is_some() || p.password.is_some() || p.enabled == Some(false) || p.clear_keys;
                    let r = sh.users.update(name(), p);
                    if kick && r.is_ok() {
                        sh.disconnect_user(name());
                    }
                    user(r)
                }
                Err(_) => Err(bad("Ungültige Angaben zum Benutzer.")),
            },
            "users.remove" => {
                let r = sh.users.remove(name()).map_err(internal);
                sh.disconnect_user(name());
                self.sftp_changed();
                r.map(|()| Value::Null)
            }
            "generatePassword" => users::generate_password().map(Value::from).map_err(internal),
            "audit" => Ok(json!(sh.audit.recent(300))),
            "disconnect" => {
                sh.disconnect(a.as_str().unwrap_or_default());
                Ok(Value::Null)
            }
            "openInConnect" => self.sftp_open(a),
            _ => return None,
        })
    }

    /// Ist ein Programm für Links wie `name://` eingerichtet? Das Öffnen selbst meldet unter Linux keinen Fehler.
    fn scheme_known(&self, name: &str) -> bool {
        let limit = Duration::from_secs(5);
        if self.dirs.os == trm_platform::Os::Windows {
            return self.sys.run("reg", &["query", &format!("HKCR\\{name}"), "/ve"], limit).code == 0;
        }
        let r = self
            .sys
            .run("xdg-mime", &["query", "default", &format!("x-scheme-handler/{name}")], limit);
        !r.missing && !r.stdout.trim().is_empty()
    }

    /// Öffnet TRM-Connect über seinen Link. `false`, wenn kein Programm dafür eingerichtet ist.
    fn sftp_open(&self, a: &Value) -> Result<Value, ApiError> {
        let fine = |v: &Value, extra: &[u8]| {
            v.as_str()
                .filter(|s| !s.is_empty() && s.len() <= 253 && s.bytes().all(|b| b.is_ascii_alphanumeric() || extra.contains(&b)))
                .map(|s| s.replace(':', "%3A"))
        };
        let (host, user) = (fine(&a["host"], b".:-_"), fine(&a["user"], b"._-"));
        let port = a["port"].as_u64().filter(|p| (1..=65535).contains(p));
        let (Some(h), Some(u), Some(p)) = (host, user, port) else {
            return Err(err(ErrorCode::InvalidArgs, "Ungültige Verbindungsdaten."));
        };
        if !self.scheme_known("trm-connect") {
            return Ok(false.into());
        }
        let url = format!("trm-connect://connect?protocol=sftp&host={h}&port={p}&user={u}");
        Ok(self.host.open_url(&url).is_ok().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_mods_and_configs() {
        assert!(is_mod("mods/A.JAR") && is_mod("plugins/x.jar") && !is_mod("mods/sub/x.jar") && !is_mod("x.jar"));
        assert!(is_config("server.properties") && is_config("config/a/b.json") && is_config("plugins/X/config.yml"));
        assert!(is_mod_dir("Mods") && !is_mod_dir("mods/x") && !is_mod_dir("config"));
        assert!(!is_config("world/level.dat") && !is_config("logs/latest.log"));
    }

    #[test]
    fn the_setting_decides_who_may_enter() {
        let ok = |access: &str, ip: &str| may_enter(&json!(access), ip.parse().unwrap());
        assert!(ok("local", "192.168.1.5") && !ok("local", "100.101.1.2") && !ok("local", "8.8.8.8"));
        assert!(ok("tailscale", "192.168.1.5") && ok("tailscale", "100.101.1.2") && !ok("tailscale", "8.8.8.8"));
    }
}
