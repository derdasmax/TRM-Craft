//! Netzwerk: eigene Adressen, Portfreigabe (Router, Firewall), Domain, playit.gg.

pub(crate) mod agent;
pub(crate) mod cftunnel;
pub(crate) mod cloudflare;
mod ddns;
mod ip;
mod playit;
pub(crate) mod tailscale;
mod upnp;

use crate::servers::{bad, bedrock_port, err, internal, lock};
use crate::{files::write_atomic, App, Services};
use ddns::Domains;
use ip::public_ip;
use playit::{Deps, Playit, Wanted};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use trm_core::records::ServerRecord;
use trm_platform::firewall::{change, query, Firewall, Proto, Rule};
use trm_platform::{AppDirs, DirsInput};
use trm_remote::protocol::{ApiError, ErrorCode};

type Ports = Vec<(u16, Proto)>;

pub(crate) struct Net {
    domains: Mutex<Domains>,
    /// Hält Änderungen an DNS-Einträgen auseinander, damit keiner doppelt entsteht.
    dns: Mutex<()>,
    /// Zuletzt gemeldete Ports je Server (Haupt- und Bedrock-Port).
    ports: Mutex<BTreeMap<String, (Value, Value)>>,
    router: Mutex<Option<upnp::Control>>,
    /// Weiterleitungen, die in dieser Sitzung im Router angelegt wurden.
    mapped: Mutex<BTreeMap<String, Ports>>,
    pub(crate) playit: Arc<Playit>,
    last_problem: Mutex<Option<String>>,
    /// Der Nutzer hat den Agenten angehalten: Nur er startet ihn wieder (oder der nächste Start der App).
    halted: AtomicBool,
}

impl Net {
    pub fn new(dirs: &AppDirs, o: &crate::servers::Options, with: &Services) -> Net {
        let e = DirsInput::from_env();
        // Je nach Version und Installationsweise liegt der Schlüssel woanders.
        let secret_files = if trm_platform::WINDOWS {
            vec![e.localappdata.map(|p| p.join("playit_gg"))]
        } else {
            let cfg = e.xdg_config_home.or_else(|| e.home.map(|h| h.join(".config")));
            vec![cfg.map(|c| c.join("playit_gg"))]
        };
        let dir = dirs.tools.join("playit");
        let secret_files: Vec<PathBuf> = secret_files
            .into_iter()
            .flatten()
            .chain([dir.clone()])
            .map(|d| d.join("playit.toml"))
            .collect();
        let playit = Playit::new(Deps {
            secret_files: if with.sys.stand_in("playit").is_some() {
                vec![dir.join("playit.toml")]
            } else {
                secret_files
            },
            dir,
            emit: o.emit.clone(),
            http: o.http.clone(),
            sys: with.sys.clone(),
            host: with.host.clone(),
            vault: with.vault.clone(),
            second: o.second,
        });
        Net {
            domains: Mutex::new(Domains::open(&dirs.data.join("domains.json"))),
            dns: Mutex::default(),
            ports: Mutex::default(),
            router: Mutex::default(),
            mapped: Mutex::default(),
            playit,
            last_problem: Mutex::default(),
            halted: AtomicBool::new(false),
        }
    }
}

/// Alle Ports, die Spieler für diesen Server erreichen müssen.
fn ports_of(r: &ServerRecord) -> Ports {
    let main = if r.edition == "bedrock" { Proto::Udp } else { Proto::Tcp };
    let mut v = vec![(r.port, main)];
    v.extend(bedrock_port(r).map(|p| (p, Proto::Udp)));
    v
}

fn ports_json(p: &[(u16, Proto)]) -> Vec<Value> {
    p.iter().map(|(port, proto)| json!({ "port": port, "protocol": proto })).collect()
}

/// playit erlaubt nur einfache Zeichen im Namen.
fn plain_name(n: &str) -> String {
    let s: String = n.chars().filter(|c| c.is_ascii_alphanumeric() || " _.-".contains(*c)).collect();
    let s: String = s.trim().chars().take(24).collect();
    if s.is_empty() {
        "Server".into()
    } else {
        s
    }
}

impl App {
    pub(crate) fn net_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        let what = c.strip_prefix("net.")?;
        let id = || {
            a.as_str()
                .ok_or_else(|| bad("Erwartet eine Server-ID."))
                .and_then(|i| self.servers.record(i))
        };
        let http = self.servers.o.http.as_ref();
        let done = |()| Value::Null;
        Some(match what {
            "info" => Ok(json!({ "publicIp": public_ip(http), "localIps": self.sys.local_ips() })),
            "join" => id().map(|r| self.join_info(&r)),
            "reach" => id().and_then(|r| self.reach(&r)),
            "upnp.status" => {
                let ip = self.router().ok().map(|c| upnp::external_ip(http, &c));
                let all: Ports = lock(&self.net.mapped).values().flatten().copied().collect();
                let mut v = json!({ "available": ip.is_some(), "mapped": ports_json(&all) });
                if let Some(Some(ip)) = ip {
                    v["externalIp"] = ip.into();
                }
                Ok(v)
            }
            "upnp.open" => id().and_then(|r| self.upnp_open(&r)).map(done),
            "upnp.close" => id().and_then(|r| self.upnp_close(&r)).map(done),
            "firewall.status" => id().map(|r| self.firewall_status(&r)),
            "firewall.add" => id().and_then(|r| self.firewall_set(&r, true)).map(done),
            "firewall.remove" => id().and_then(|r| self.firewall_set(&r, false)).map(done),
            "cf.verify" => Ok(match self.cloudflare().map_err(|e| e.error).and_then(|c| c.verify()) {
                Ok(()) => json!({ "ok": true }),
                Err(e) => json!({ "ok": false, "message": e }),
            }),
            "domain.get" => id().map(|r| json!(lock(&self.net.domains).get(&r.id))),
            "domain.set" => self.domain_set(a),
            "domain.remove" => id().and_then(|r| self.domain_remove(&r.id)).map(done),
            "ddns.run" => {
                self.ddns_tick();
                Ok(Value::Null)
            }
            "tunnel.state" => Ok(self.net.playit.json()),
            // Start und Stopp merken sich die Wahl: Der Agent startet dann mit der App.
            "tunnel.start" => {
                self.net.halted.store(false, Ordering::SeqCst);
                self.patch_settings(json!({ "playit": { "enabled": true } })).map(|()| {
                    self.net.playit.start();
                    Value::Null
                })
            }
            "tunnel.stop" => {
                // Ausdrücklich gestoppt heißt gestoppt, auch wenn Server einen Tunnel haben möchten.
                self.net.halted.store(true, Ordering::SeqCst);
                self.net.playit.stop();
                self.patch_settings(json!({ "playit": { "enabled": false } })).map(done)
            }
            "tunnel.retry" => {
                self.net.playit.retry();
                Ok(Value::Null)
            }
            "tunnel.server" => self.tunnel_server(a).map(done),
            _ => return None,
        })
    }

    /// Ändert Einstellungen von innen; Oberfläche und Dienste erfahren davon.
    pub(crate) fn patch_settings(&self, p: Value) -> Result<(), ApiError> {
        let new = lock(&self.settings).update(&p)?;
        self.settings_changed(new);
        Ok(())
    }

    fn tunnel_server(&self, a: &Value) -> Result<(), ApiError> {
        let r = self.servers.record(a["id"].as_str().unwrap_or(""))?;
        let mut all = self.setting("playit")["servers"].take();
        let on = json!({ "java": a["java"] == true, "bedrock": a["bedrock"] == true });
        all[&r.id] = on;
        self.net.halted.store(false, Ordering::SeqCst);
        self.patch_settings(json!({ "playit": { "servers": all } }))
    }

    /// Gleicht Agent und Tunnel mit den Einstellungen ab.
    pub(crate) fn sync_playit(&self) {
        let cfg = self.setting("playit");
        let mut wanted = vec![];
        let records = lock(&self.servers.file).servers.clone();
        for r in &records {
            let o = &cfg["servers"][&r.id];
            let bedrock = r.edition == "bedrock";
            let mut want = |kind: &str, port: u16, is_bedrock: bool| {
                wanted.push(Wanted {
                    key: format!("{}:{}", kind.to_lowercase(), r.id),
                    name: format!("TRM-Craft {kind} {}", plain_name(&r.name)),
                    bedrock: is_bedrock,
                    port,
                });
            };
            if o["java"] == true && !bedrock {
                want("Java", r.port, false);
            }
            if o["bedrock"] == true {
                if let Some(p) = if bedrock { Some(r.port) } else { bedrock_port(r) } {
                    want("Bedrock", p, true);
                }
            }
        }
        let halted = self.net.halted.load(Ordering::SeqCst);
        if !halted && (cfg["enabled"] == true || !wanted.is_empty()) {
            self.net.playit.ensure();
        } else if !self.net.playit.stopped() {
            self.net.playit.stop();
        }
        self.net.playit.set_wanted(wanted);
    }

    /// Fehler des Tunnels auch dem Error-Assistenten melden, jede Meldung nur einmal.
    pub(crate) fn tunnel_changed(&self) {
        let p = self.net.playit.problem();
        let new = {
            let mut l = lock(&self.net.last_problem);
            (*l != p).then(|| {
                l.clone_from(&p);
                p
            })
        };
        if let Some(Some(p)) = new {
            self.feed_problems(crate::problems::APP, &format!("[TRM-Craft] {p}"));
        }
    }

    pub(crate) fn join_info(&self, r: &ServerRecord) -> Value {
        let dom = lock(&self.net.domains).get(&r.id);
        let tunnels = self.net.playit.state().tunnels.unwrap_or_default();
        let via = |kind: &str| {
            let key = format!("{kind}:{}", r.id);
            tunnels
                .iter()
                .find(|t| t.key == key && t.status == "ok")
                .and_then(|t| t.address.clone())
        };
        let (java, bedrock) = (via("java"), via("bedrock"));
        let srv = dom.as_ref().is_some_and(|d| d.srv);
        // Nur wenn sonst keine Adresse bekannt ist, wird die öffentliche IP gebraucht.
        let host = dom.map(|d| d.host).or_else(|| public_ip(self.servers.o.http.as_ref()));
        let mut out = json!({});
        if r.edition != "bedrock" {
            if let Some(a) = java {
                out["java"] = json!({ "address": a, "note": "Über playit.gg, ohne Portfreigabe" });
            } else if let Some(h) = &host {
                let a = if srv || r.port == 25565 {
                    h.clone()
                } else {
                    format!("{h}:{}", r.port)
                };
                out["java"] = json!({ "address": a });
            }
        }
        let port = if r.edition == "bedrock" { Some(r.port) } else { bedrock_port(r) };
        if let (Some(p), Some(h)) = (port, &host) {
            out["bedrock"] = json!({ "address": h, "port": p });
        }
        if let Some((h, Ok(p))) = bedrock
            .as_deref()
            .and_then(|b| b.rsplit_once(':'))
            .map(|(h, p)| (h, p.parse::<u16>()))
        {
            out["bedrock"] = json!({ "address": h, "port": p });
        }
        out
    }

    /// Prüft über mcsrvstat.us, ob der Server von außen erreichbar ist. IP und Port gehen dafür an diesen Dienst.
    fn reach(&self, r: &ServerRecord) -> Result<Value, ApiError> {
        if self.servers.status_of(&r.id) != trm_core::process::Status::Running {
            return Err(err(ErrorCode::Conflict, "Starte den Server, um die Erreichbarkeit zu prüfen."));
        }
        let http = self.servers.o.http.as_ref();
        let net = |m: &str| err(ErrorCode::Network, m);
        let ip = public_ip(http).ok_or_else(|| net("Die öffentliche IP konnte nicht ermittelt werden. Bist du online?"))?;
        let fw = if trm_platform::WINDOWS {
            "die Windows-Firewall"
        } else {
            "die Firewall"
        };
        let one = |(port, proto): (u16, Proto)| {
            let udp = proto == Proto::Udp;
            let address = format!("{ip}:{port}");
            let url = format!("https://api.mcsrvstat.us/{}/{address}", if udp { "bedrock/3" } else { "3" });
            let v = crate::http::json_request(http, "mcsrvstat.us", "GET", &url, &[], None).map_err(|e| net(&e))?;
            let online = v["online"]
                .as_bool()
                .ok_or_else(|| net("Die Antwort von mcsrvstat.us ist nicht lesbar."))?;
            let mut o = json!({ "online": online, "address": address });
            if !online {
                let cgnat = if udp { "" } else { " Bei CGNAT hilft nur ein Tunnel." };
                o["hint"] = format!("Nicht erreichbar. Prüfe, ob der Server läuft, ob {}-Port {port} im Router weitergeleitet ist und ob {fw} ihn erlaubt.{cgnat}", proto.upper()).into();
            }
            Ok(o)
        };
        ports_of(r).into_iter().map(one).collect::<Result<Vec<_>, _>>().map(Value::from)
    }

    // ---------- Router ----------

    fn router(&self) -> Result<upnp::Control, ApiError> {
        let mut r = lock(&self.net.router);
        if r.is_none() {
            *r = upnp::connect(self.sys.as_ref(), self.servers.o.http.as_ref());
        }
        r.clone().ok_or_else(|| {
            err(
                ErrorCode::Network,
                "Kein UPnP-Router gefunden. Aktiviere UPnP im Router oder leite die Ports manuell weiter.",
            )
        })
    }

    fn upnp_open(&self, r: &ServerRecord) -> Result<(), ApiError> {
        let c = self.router()?;
        let ip = self
            .sys
            .local_ips()
            .first()
            .copied()
            .ok_or_else(|| bad("Keine lokale Netzwerkadresse gefunden."))?;
        for (port, proto) in ports_of(r) {
            let name = format!("TRM-Craft {}", plain_name(&r.name));
            upnp::add(self.servers.o.http.as_ref(), &c, port, proto, ip, &name).map_err(|e| {
                // Beim nächsten Versuch neu suchen: Der Router kann neu gestartet sein.
                *lock(&self.net.router) = None;
                err(ErrorCode::Network, e)
            })?;
            // Sofort merken: Scheitert der zweite Port, wird der erste beim Beenden trotzdem geschlossen.
            let mut m = lock(&self.net.mapped);
            let l = m.entry(r.id.clone()).or_default();
            if !l.contains(&(port, proto)) {
                l.push((port, proto));
            }
        }
        Ok(())
    }

    fn upnp_close(&self, r: &ServerRecord) -> Result<(), ApiError> {
        let c = self.router()?;
        let list = lock(&self.net.mapped).remove(&r.id).unwrap_or_else(|| ports_of(r));
        for (port, proto) in list {
            let _ = upnp::delete(self.servers.o.http.as_ref(), &c, port, proto);
        }
        Ok(())
    }

    fn upnp_drop(&self, list: &[(u16, Proto)]) {
        let Some(c) = lock(&self.net.router).clone() else { return };
        for (port, proto) in list {
            let _ = upnp::delete(self.servers.o.http.as_ref(), &c, *port, *proto);
        }
    }

    // ---------- Firewall ----------

    fn rules(r: &ServerRecord) -> Vec<Rule> {
        ports_of(r).into_iter().map(|(port, proto)| Rule::new(&r.id, proto, port)).collect()
    }

    /// Freigaben, die TRM-Craft in ufw angelegt hat. ufw selbst verrät sie nur root.
    fn fw_noted(&self) -> BTreeSet<String> {
        let t = std::fs::read_to_string(self.fw_file()).unwrap_or_default();
        serde_json::from_str(&t).unwrap_or_default()
    }

    fn fw_file(&self) -> PathBuf {
        self.dirs.config.join("firewall.json")
    }

    fn fw_has(&self, fw: Firewall, r: &Rule) -> bool {
        match query(fw, r) {
            Some(c) => {
                let a: Vec<&str> = c.args.iter().map(String::as_str).collect();
                self.sys.run(&c.program, &a, Duration::from_secs(15)).code == 0
            }
            None => self.fw_noted().contains(&r.name),
        }
    }

    fn firewall_status(&self, r: &ServerRecord) -> Value {
        let fw = self.sys.firewall();
        let rules: Vec<Value> = Self::rules(r)
            .iter()
            // Ohne aktive Firewall ist jeder Port offen.
            .map(|x| json!({ "port": x.port, "protocol": x.proto, "present": fw == Firewall::None || self.fw_has(fw, x) }))
            .collect();
        let mut v =
            json!({ "supported": matches!(fw, Firewall::Windows | Firewall::Ufw | Firewall::Firewalld), "kind": fw, "rules": rules });
        if let (Firewall::None | Firewall::Nftables, Err(e)) = (fw, change(fw, &Self::rules(r), true)) {
            v["note"] = e.to_string().into();
        }
        v
    }

    fn firewall_set(&self, r: &ServerRecord, add: bool) -> Result<(), ApiError> {
        let fw = self.sys.firewall();
        let todo: Vec<Rule> = Self::rules(r).into_iter().filter(|x| self.fw_has(fw, x) != add).collect();
        if todo.is_empty() {
            return Ok(());
        }
        let c = change(fw, &todo, add).map_err(|e| bad(e.to_string()))?;
        let a: Vec<&str> = c.args.iter().map(String::as_str).collect();
        // Der Nutzer braucht Zeit für die Passwort-Abfrage.
        let run = self.sys.run(&c.program, &a, Duration::from_secs(180));
        if fw == Firewall::Ufw && run.code == 0 {
            let mut n = self.fw_noted();
            for x in &todo {
                if add {
                    n.insert(x.name.clone());
                } else {
                    n.remove(&x.name);
                }
            }
            write_atomic(&self.fw_file(), json!(n).to_string().as_bytes()).map_err(internal)?;
        }
        if todo.iter().all(|x| self.fw_has(fw, x) == add) {
            return Ok(());
        }
        Err(internal(if run.missing {
            "Die Passwort-Abfrage (pkexec) ist nicht installiert. Installiere das Paket „pkexec“."
        } else if !trm_platform::WINDOWS && matches!(run.code, 126 | 127) {
            "Die Administrator-Abfrage wurde abgebrochen."
        } else if trm_platform::WINDOWS {
            "Die Firewall-Regel konnte nicht geändert werden. Wurde die Windows-Abfrage bestätigt, liegt es an einer Gruppenrichtlinie oder einer anderen Firewall-Software; Port manuell freigeben: Windows-Sicherheit → Firewall → Eingehende Regeln."
        } else {
            "Die Firewall-Regel konnte nicht geändert werden."
        }))
    }

    // ---------- Lebenslauf ----------

    pub(crate) fn net_start(&self) {
        self.net_seed_ports();
        self.sync_playit();
        let (me, sec) = (self.me.clone(), self.servers.o.second);
        std::thread::spawn(move || loop {
            let Some(app) = me.upgrade() else { return };
            app.ddns_tick();
            drop(app);
            std::thread::sleep(sec * 300);
        });
    }

    /// Hat ein Server einen neuen Port, müssen Tunnel und SRV-Eintrag folgen. Läuft auf dem Faden des Absenders.
    pub(crate) fn net_status(&self, p: &Value) {
        let Some(id) = p["id"].as_str() else { return };
        let now = (p["port"].clone(), p["bedrockPort"].clone());
        let old = lock(&self.net.ports).insert(id.into(), now.clone());
        if old == Some(now) {
            return;
        }
        let me = self.me.clone();
        self.servers.o.rt.spawn_blocking(move || {
            if let Some(a) = me.upgrade() {
                a.sync_playit();
                a.srv_follow();
            }
        });
    }

    fn net_seed_ports(&self) {
        let list = self.servers.list();
        let ids = list.iter().filter_map(|s| Some((s["id"].as_str()?.to_string(), s)));
        lock(&self.net.ports).extend(ids.map(|(id, s)| (id, (s["port"].clone(), s["bedrockPort"].clone()))));
    }

    /// Räumt auf, was außerhalb der App zu einem gelöschten Server gehört.
    pub(crate) fn net_forget(&self, id: &str) {
        lock(&self.net.ports).remove(id);
        let list = lock(&self.net.mapped).remove(id).unwrap_or_default();
        self.upnp_drop(&list);
        if let Err(e) = self.domain_remove(id) {
            self.warn(&e.error);
        }
        let mut all = self.setting("playit")["servers"].take();
        if all.as_object_mut().is_some_and(|m| m.remove(id).is_some()) {
            if let Err(e) = self.patch_settings(json!({ "playit": { "servers": all } })) {
                self.warn(&e.error);
            }
        }
    }

    /// Beendet den Agenten und schließt unsere Weiterleitungen im Router (höchstens 3 s warten).
    pub(crate) fn net_stop(&self) {
        if !self.net.playit.stopped() {
            self.net.playit.stop();
        }
        let all: Ports = std::mem::take(&mut *lock(&self.net.mapped)).into_values().flatten().collect();
        let Some(app) = self.me.upgrade().filter(|_| !all.is_empty()) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            app.upnp_drop(&all);
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(Duration::from_secs(3));
    }
}
