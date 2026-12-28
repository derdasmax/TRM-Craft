//! Cloudflare-Tunnel für den Fernzugriff: einrichten, `cloudflared` starten oder als Systemdienst installieren.

use super::agent;
use super::cloudflare::{valid_domain, valid_label, Cloudflare};
use super::playit::DELAYS;
use crate::http::Http;
use crate::servers::lock;
use crate::sys::Sys;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use trm_platform::firewall::{elevate_linux, elevate_windows};
use trm_platform::quiet_command;

const NAME: &str = "TRM-Craft";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Info {
    /// none, ready, stopped, downloading, starting, connected, error
    pub phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub service_installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reachable: Option<bool>,
    pub lines: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Meta {
    pub host: String,
    pub tunnel_id: String,
    pub account_id: String,
    pub zone_id: String,
    pub domain: String,
    #[serde(default)]
    pub service: bool,
    /// Lokaler Port, auf den der Tunnel bei Cloudflare zeigt. Fehlt in älteren Dateien.
    #[serde(default)]
    pub port: Option<u16>,
}

/// Legt Tunnel, Weiterleitung und DNS-Eintrag an. Mehrfach aufrufbar.
pub(crate) fn setup(cf: &Cloudflare, domain: &str, sub: &str, port: u16) -> Result<(Meta, String), String> {
    let (domain, sub) = (domain.trim().to_lowercase(), sub.trim().to_lowercase());
    if !valid_domain(&domain) {
        return Err("Ungültige Domain.".into());
    }
    if !valid_label(&sub) {
        return Err("Ungültiger Name vor der Domain (nur a–z, 0–9 und -).".into());
    }
    let host = format!("{sub}.{domain}");
    // Kein `verify`: Konto-Tokens lehnen den Benutzer-Endpunkt ab. Ein ungültiger Token fällt bei der Zonen-Abfrage auf.
    let zone = cf.zone(&domain)?;
    let no = "Cloudflare hat die Konto-ID der Domain nicht geliefert. Prüfe die Token-Rechte (Konto: Lesen).";
    let account = zone.account.ok_or(no)?;
    let tunnel = cf.tunnel(&account, NAME)?;
    cf.configure_tunnel(&account, &tunnel, &host, port)?;
    cf.upsert_cname(&zone.id, &host, &tunnel)?;
    let token = cf.tunnel_token(&account, &tunnel)?;
    let meta = Meta {
        host,
        tunnel_id: tunnel,
        account_id: account,
        zone_id: zone.id,
        domain,
        service: false,
        port: Some(port),
    };
    Ok((meta, token))
}

pub(crate) fn remove(cf: &Cloudflare, m: &Meta) -> Result<(), String> {
    cf.remove_cname(&m.zone_id, &m.host)?;
    cf.delete_tunnel(&m.account_id, &m.tunnel_id)
}

/// Lässt den Tunnel auf einen anderen lokalen Port zeigen. cloudflared übernimmt das ohne Neustart.
pub(crate) fn point_to(cf: &Cloudflare, m: &Meta, port: u16) -> Result<(), String> {
    cf.configure_tunnel(&m.account_id, &m.tunnel_id, &m.host, port)
}

fn token_ok(t: &str) -> bool {
    (20..=4000).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b))
}

const ASSET: &str = if trm_platform::WINDOWS {
    "cloudflared-windows-amd64.exe"
} else if cfg!(target_arch = "aarch64") {
    "cloudflared-linux-arm64"
} else {
    "cloudflared-linux-amd64"
};

#[derive(Default)]
struct St {
    s: Info,
    run: u64,
    busy: bool,
    pid: Option<u32>,
    crashes: usize,
    started: Option<Instant>,
}

pub(crate) struct Runner {
    me: Weak<Runner>,
    dir: PathBuf,
    http: Arc<dyn Http>,
    sys: Arc<dyn Sys>,
    changed: Box<dyn Fn(&Info) + Send + Sync>,
    st: Mutex<St>,
    second: Duration,
}

impl Runner {
    pub fn new(
        dir: PathBuf,
        http: Arc<dyn Http>,
        sys: Arc<dyn Sys>,
        changed: Box<dyn Fn(&Info) + Send + Sync>,
        second: Duration,
    ) -> Arc<Runner> {
        let s = Info {
            phase: "none",
            ..Info::default()
        };
        Arc::new_cyclic(|me| Runner {
            me: me.clone(),
            dir,
            http,
            sys,
            changed,
            st: Mutex::new(St { s, ..St::default() }),
            second,
        })
    }

    pub fn info(&self) -> Info {
        lock(&self.st).s.clone()
    }

    pub fn running(&self) -> bool {
        let s = lock(&self.st);
        s.busy || s.pid.is_some()
    }

    fn change<T>(&self, f: impl FnOnce(&mut St) -> T) -> T {
        let (r, s) = {
            let mut st = lock(&self.st);
            let r = f(&mut st);
            (r, st.s.clone())
        };
        (self.changed)(&s);
        r
    }

    /// Stand nach dem Laden der gespeicherten Einrichtung.
    pub fn configured(&self, host: Option<&str>, service: bool) {
        self.change(|st| {
            st.s.host = host.map(str::to_string);
            st.s.service_installed = service && host.is_some();
            if host.is_none() {
                st.s.phase = "none";
            } else if st.s.phase == "none" {
                st.s.phase = "ready";
            }
        });
    }

    fn binary(&self) -> Result<PathBuf, String> {
        let exe = self.dir.join(agent::exe_name("cloudflared"));
        if exe.exists() {
            return Ok(exe);
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        self.change(|st| {
            st.s.phase = "downloading";
            st.s.error = None;
        });
        agent::fetch_release(self.http.as_ref(), "cloudflare/cloudflared", &[ASSET], &exe, "cloudflared")?;
        Ok(exe)
    }

    pub fn start(&self, token: &str) {
        self.start_if(token, None);
    }

    /// Mit `after` nur, wenn seit diesem Lauf niemand gestoppt oder neu gestartet hat.
    fn start_if(&self, token: &str, after: Option<u64>) {
        let run = {
            let mut st = lock(&self.st);
            if st.busy || st.pid.is_some() || after.is_some_and(|r| r != st.run) {
                return;
            }
            st.busy = true;
            st.run += 1;
            st.run
        };
        let (me, token) = (self.me.clone(), token.to_string());
        std::thread::spawn(move || {
            let Some(r) = me.upgrade() else { return };
            if let Err(e) = r.launch(run, &token) {
                // Mit einem kaputten Token hilft auch kein neuer Versuch.
                if token_ok(&token) {
                    return r.again(run, &token, "error", e);
                }
                r.change(|st| {
                    if st.run == run {
                        st.busy = false;
                        st.s.phase = "error";
                        st.s.error = Some(e);
                    }
                });
            }
        });
    }

    /// Neustart nach denselben Wartezeiten wie beim playit-Agenten. Stoppen oder ein neuer Start kommt ihm zuvor.
    fn again(&self, run: u64, token: &str, phase: &'static str, error: String) {
        let wait = self.change(|st| {
            if st.run != run {
                return None;
            }
            st.busy = false;
            st.pid = None;
            st.s.reachable = None;
            st.s.phase = phase;
            st.s.error = Some(error);
            if st.started.take().is_some_and(|t| t.elapsed() > self.second * 120) {
                st.crashes = 0;
            }
            let d = DELAYS[st.crashes.min(DELAYS.len() - 1)];
            st.crashes += 1;
            Some(self.second * d)
        });
        let Some(wait) = wait else { return };
        let (me, token) = (self.me.clone(), token.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            if let Some(r) = me.upgrade() {
                r.start_if(&token, Some(run));
            }
        });
    }

    fn launch(&self, run: u64, token: &str) -> Result<(), String> {
        if !token_ok(token) {
            return Err("Der Tunnel-Token ist ungültig. Richte den Tunnel neu ein.".into());
        }
        let (exe, args) = match self.sys.stand_in("cloudflared") {
            Some(s) => s,
            None => (self.binary()?, ["tunnel", "--no-autoupdate", "run"].map(String::from).to_vec()),
        };
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        self.change(|st| {
            if st.run == run {
                st.s.phase = "starting";
                st.s.lines.clear();
                st.s.error = None;
            }
        });
        let mut c = quiet_command(exe);
        // Der Token geht über die Umgebung, nicht über die Befehlszeile (die jeder in der Prozessliste sieht).
        c.args(args).current_dir(&self.dir).env("TUNNEL_TOKEN", token);
        let (a, b, secret, token) = (self.me.clone(), self.me.clone(), token.to_string(), token.to_string());
        let mut st = lock(&self.st);
        if st.run != run {
            return Ok(());
        }
        let pid = agent::spawn(
            c,
            move |l| {
                let Some(r) = a.upgrade() else { return };
                let up = l.contains("Registered tunnel connection") || (l.contains("Connection ") && l.contains(" registered"));
                r.change(|st| {
                    if st.run == run {
                        st.s.lines.push(l.replace(&secret, "***"));
                        let extra = st.s.lines.len().saturating_sub(50);
                        st.s.lines.drain(..extra);
                        if up {
                            st.s.phase = "connected";
                        }
                    }
                });
            },
            move |code| {
                let Some(r) = b.upgrade() else { return };
                let code = code.map(|c| format!(" (Code {c})")).unwrap_or_default();
                r.again(run, &token, "starting", format!("cloudflared wurde beendet{code} und startet neu."));
            },
        )
        .map_err(|e| format!("cloudflared startet nicht: {e}"))?;
        st.pid = Some(pid);
        st.busy = false;
        st.started = Some(Instant::now());
        Ok(())
    }

    pub fn stop(&self) {
        let pid = self.change(|st| {
            st.run += 1;
            st.busy = false;
            st.crashes = 0;
            st.s.reachable = None;
            st.s.error = None;
            if !st.s.service_installed {
                st.s.phase = if st.s.host.is_some() { "stopped" } else { "none" };
            }
            st.pid.take()
        });
        if let Some(p) = pid {
            agent::kill(p);
        }
    }

    /// Der Dienst startet mit dem System, auch ohne die App.
    pub fn service(&self, token: Option<&str>) -> Result<(), String> {
        let exe = self.binary()?;
        let exe = exe.to_string_lossy();
        let args = match token {
            Some(t) if token_ok(t) => vec!["service", "install", t],
            Some(_) => return Err("Der Tunnel-Token ist ungültig.".into()),
            None => vec!["service", "uninstall"],
        };
        if token.is_some() {
            // Läuft der Tunnel schon als Kindprozess, würde er sich doppelt verbinden.
            self.stop();
        }
        let c = if trm_platform::WINDOWS {
            // `Start-Process` trennt Argumente an Leerzeichen; Token und Befehle enthalten keine.
            elevate_windows(&exe, &args)
        } else {
            elevate_linux(&exe, &args)
        };
        let a: Vec<&str> = c.args.iter().map(String::as_str).collect();
        let r = self.sys.run(&c.program, &a, Duration::from_secs(180));
        if r.missing {
            return Err("Die Passwort-Abfrage (pkexec) ist nicht installiert. Installiere das Paket „pkexec“.".into());
        }
        let on = token.is_some();
        if r.code != 0 {
            let what = if on { "eingerichtet" } else { "entfernt" };
            return Err(format!("Der Dienst wurde nicht {what} (Administrator-Abfrage abgelehnt?)."));
        }
        self.change(|st| {
            st.s.service_installed = on;
            st.s.phase = if on { "connected" } else { "stopped" };
            st.s.error = None;
        });
        Ok(())
    }

    /// Prüft, ob die API über die öffentliche Adresse antwortet.
    pub fn check(&self, origin: &str) -> bool {
        let Some(h) = self.info().host else { return false };
        let r = self
            .http
            .request("GET", &format!("https://{h}/api/v1/info"), &[("origin", origin)], None);
        let name = |t: String| serde_json::from_str::<serde_json::Value>(&t).ok().map(|v| v["name"] == NAME);
        let ok = r.is_ok_and(|(code, t)| code == 200 && name(t) == Some(true));
        self.change(|st| st.s.reachable = Some(ok));
        ok
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Some(p) = lock(&self.st).pid.take() {
            agent::kill(p);
        }
    }
}
