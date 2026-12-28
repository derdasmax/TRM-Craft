//! playit.gg: Agent starten, Verbindungslink anzeigen und Tunnel anlegen, damit Freunde ohne Portfreigabe beitreten.

use super::agent;
use crate::host::Host;
use crate::http::Http;
use crate::servers::{lock, Emit};
use crate::sys::Sys;
use crate::vault::Vault;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use trm_platform::quiet_command;

const API: &str = "https://api.playit.gg";
/// Wartezeiten vor dem Neustart nach einem Absturz, in Sekunden.
pub(super) const DELAYS: [u32; 4] = [3, 10, 30, 60];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    pub key: String,
    name: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Address {
    address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    proto: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    status: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    claim_url: Option<String>,
    lines: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    addresses: Option<Vec<Address>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnels: Option<Vec<Entry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    restarts: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Stopped,
    Downloading,
    Starting,
    Running,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub key: String,
    /// Name bei playit.gg. Daran erkennt TRM-Craft, dass der Tunnel schon existiert.
    pub name: String,
    pub bedrock: bool,
    pub port: u16,
}

pub(crate) struct Deps {
    pub dir: PathBuf,
    /// Orte, an denen der Agent seinen Schlüssel ablegt.
    pub secret_files: Vec<PathBuf>,
    pub emit: Emit,
    pub http: Arc<dyn Http>,
    pub sys: Arc<dyn Sys>,
    pub host: Arc<dyn Host>,
    pub vault: Arc<dyn Vault>,
    pub second: Duration,
}

#[derive(Default)]
struct St {
    s: State,
    want: bool,
    /// Zählt bei jedem Start und Stopp hoch. Meldungen eines alten Laufs gelten nicht mehr.
    run: u64,
    busy: bool,
    pid: Option<u32>,
    crashes: usize,
    started: Option<Instant>,
    opened: HashSet<String>,
    wanted: Vec<Wanted>,
    /// Namen, die in dieser Sitzung angelegt wurden: Bis sie bei playit auftauchen, darf keiner doppelt entstehen.
    made: HashSet<String>,
}

pub(crate) struct Playit {
    me: Weak<Playit>,
    d: Deps,
    st: Mutex<St>,
    refreshing: Mutex<()>,
}

fn listed<'a>(l: &'a Value, name: &str) -> Option<&'a Value> {
    l.as_array()?.iter().find(|t| t["name"] == name)
}

fn pending(w: &Wanted) -> Entry {
    Entry {
        key: w.key.clone(),
        name: w.name.clone(),
        status: "pending",
        address: None,
        message: None,
    }
}

/// Nur Links auf playit.gg zählen.
fn claim_url(line: &str) -> Option<String> {
    let i = ["https://playit.gg/", "https://www.playit.gg/"].iter().find_map(|p| line.find(p))?;
    let end = |c: char| c.is_whitespace() || "\"'<>".contains(c);
    line[i..].split(end).next().map(str::to_string)
}

fn is_up(line: &str) -> bool {
    let l = line.to_lowercase();
    [
        "tunnel running",
        "control address",
        "program approved",
        "setup complete",
        "connected to",
    ]
    .iter()
    .any(|p| l.contains(p))
        || l.find("agent")
            .is_some_and(|i| l[i..].contains("running") || l[i..].contains("connected"))
}

/// Übersetzt Fehlercodes von playit in verständliche Sätze.
fn explain(code: &str) -> (&'static str, String) {
    if code.to_lowercase().contains("premium") {
        return (
            "needs-premium",
            "Dafür braucht dein playit.gg-Konto Premium (ca. 3 $ im Monat).".into(),
        );
    }
    match code {
        "RequiresVerifiedAccount" => ("error", "Bestätige zuerst deine E-Mail-Adresse bei playit.gg.".into()),
        "AgentVersionTooOld" => (
            "error",
            "Der playit-Agent ist zu alt. Stoppe ihn und starte ihn neu, dann lädt TRM-Craft die neueste Version.".into(),
        ),
        "no-secret" => (
            "pending",
            "Warte darauf, dass du den Agenten im Browser mit deinem playit.gg-Konto verbindest.".into(),
        ),
        c => ("error", format!("playit.gg hat den Tunnel abgelehnt ({c}).")),
    }
}

fn read_secret(file: &Path) -> Option<String> {
    let t = std::fs::read_to_string(file).ok()?;
    let l = t.lines().find(|l| l.trim_start().starts_with("secret_key"))?;
    l.split('"').nth(1).filter(|s| !s.is_empty()).map(str::to_string)
}

fn asset_names() -> &'static [&'static str] {
    if trm_platform::WINDOWS {
        // Ab playit 2.0 gibt es mehrere Programme. Nur dieses läuft ohne eigenen Dienst.
        &[
            "playit-windows-x86_64-signed.exe",
            "playit-windows-amd64-signed.exe",
            "playit-windows-x86_64.exe",
            "playit-windows-amd64.exe",
        ]
    } else if cfg!(target_arch = "aarch64") {
        &["playit-linux-aarch64", "playit-linux-arm64"]
    } else {
        &["playit-linux-amd64", "playit-linux-x86_64"]
    }
}

impl Playit {
    pub fn new(d: Deps) -> Arc<Playit> {
        Arc::new_cyclic(|me| Playit {
            me: me.clone(),
            d,
            st: Mutex::default(),
            refreshing: Mutex::default(),
        })
    }

    pub fn state(&self) -> State {
        lock(&self.st).s.clone()
    }

    pub fn json(&self) -> Value {
        serde_json::to_value(self.state()).unwrap_or_default()
    }

    /// Verbunden und ohne Fehler (für Diagnose und Status).
    pub fn problem(&self) -> Option<String> {
        let s = self.state();
        let bad = s
            .tunnels
            .iter()
            .flatten()
            .find(|t| t.status == "error" || t.status == "needs-premium");
        s.error
            .map(|e| format!("playit Agent: {e}"))
            .or_else(|| bad.map(|t| format!("Tunnel wurde von playit.gg abgelehnt ({})", t.message.as_deref().unwrap_or("?"))))
    }

    pub fn stopped(&self) -> bool {
        self.state().status == Phase::Stopped
    }

    fn change<T>(&self, f: impl FnOnce(&mut St) -> T) -> T {
        let (r, s) = {
            let mut st = lock(&self.st);
            let r = f(&mut st);
            (r, st.s.clone())
        };
        (self.d.emit)("net.tunnel", serde_json::to_value(s).unwrap_or_default());
        r
    }

    fn in_background(&self, f: impl FnOnce(&Playit) + Send + 'static) {
        let me = self.me.clone();
        std::thread::spawn(move || {
            if let Some(p) = me.upgrade() {
                f(&p);
            }
        });
    }

    /// Startet den Agenten, falls er nicht schon laufen soll.
    pub fn ensure(&self) {
        if !lock(&self.st).want {
            self.start();
        }
    }

    pub fn start(&self) {
        let run = {
            let mut st = lock(&self.st);
            st.want = true;
            if st.busy || st.pid.is_some() {
                return;
            }
            st.busy = true;
            st.run += 1;
            st.run
        };
        self.in_background(move |p| {
            if let Err(e) = p.launch(run) {
                p.failed(run, e);
            }
        });
    }

    fn launch(&self, run: u64) -> Result<(), String> {
        let stand_in = self.d.sys.stand_in("playit");
        let exe = self.d.dir.join(agent::exe_name("playit-cli"));
        std::fs::create_dir_all(&self.d.dir).map_err(|e| e.to_string())?;
        if stand_in.is_none() && !exe.exists() {
            self.phase(run, Phase::Downloading);
            agent::fetch_release(self.d.http.as_ref(), "playit-cloud/playit-agent", asset_names(), &exe, "playit")?;
        }
        self.phase(run, Phase::Starting);
        let (program, args) = stand_in.unwrap_or_else(|| (exe, vec!["-s".into()]));
        let mut c = quiet_command(program);
        c.args(args).current_dir(&self.d.dir);
        let (a, b) = (self.me.clone(), self.me.clone());
        {
            // Die Sperre hält Meldungen des neuen Prozesses zurück, bis er eingetragen ist.
            let mut st = lock(&self.st);
            if st.run != run {
                return Ok(());
            }
            let pid = agent::spawn(
                c,
                move |l| {
                    if let Some(p) = a.upgrade() {
                        p.line(run, l);
                    }
                },
                move |code| {
                    if let Some(p) = b.upgrade() {
                        p.exited(run, code);
                    }
                },
            )
            .map_err(|e| format!("Der playit-Agent startet nicht: {e}"))?;
            st.pid = Some(pid);
            st.busy = false;
            st.started = Some(Instant::now());
        }
        let (me, sec) = (self.me.clone(), self.d.second);
        std::thread::spawn(move || {
            for tick in 1u32.. {
                std::thread::sleep(sec);
                let Some(p) = me.upgrade() else { return };
                let (live, quiet) = {
                    let st = lock(&p.st);
                    (
                        st.run == run && st.pid.is_some(),
                        st.s.status == Phase::Starting && st.s.claim_url.is_none(),
                    )
                };
                if !live {
                    return;
                }
                // playit 2.0 meldet nicht ausdrücklich, dass es läuft: 12 s ohne offenen Verbindungslink gelten als verbunden.
                if tick == 12 && quiet {
                    p.phase(run, Phase::Running);
                }
                if tick % 10 == 0 {
                    p.refresh();
                }
            }
        });
        Ok(())
    }

    fn phase(&self, run: u64, phase: Phase) {
        self.change(|st| {
            if st.run == run {
                st.s.status = phase;
                if phase != Phase::Running {
                    st.s.lines.clear();
                    st.s.error = None;
                    st.s.claim_url = None;
                }
            }
        });
    }

    fn line(&self, run: u64, l: &str) {
        let claim = claim_url(l);
        let open = self.change(|st| {
            if st.run != run {
                return None;
            }
            st.s.lines.push(l.to_string());
            let extra = st.s.lines.len().saturating_sub(50);
            st.s.lines.drain(..extra);
            if is_up(l) {
                st.s.status = Phase::Running;
            }
            let c = claim?;
            st.s.claim_url = Some(c.clone());
            st.opened.insert(c.clone()).then_some(c)
        });
        if let Some(u) = open {
            let _ = self.d.host.open_url(&u);
        }
    }

    fn exited(&self, run: u64, code: Option<i32>) {
        let msg = match code {
            Some(0) => None,
            Some(c) => Some(format!("Der Agent wurde beendet (Code {c}) und startet neu.")),
            None => Some("Der Agent wurde beendet und startet neu.".to_string()),
        };
        if lock(&self.st).run == run {
            self.after_exit(run, Phase::Starting, msg);
        }
    }

    fn failed(&self, run: u64, e: String) {
        if lock(&self.st).run == run {
            self.after_exit(run, Phase::Error, Some(e));
        }
    }

    /// Neustart nach 3 s, dann 10 s, 30 s, danach jede Minute. Wer lange stabil lief, beginnt wieder vorn.
    fn after_exit(&self, run: u64, phase: Phase, error: Option<String>) {
        let wait = self.change(|st| {
            st.busy = false;
            st.pid = None;
            st.s.addresses = None;
            st.s.status = phase;
            st.s.error = error;
            st.s.restarts = Some(st.s.restarts.unwrap_or(0) + 1);
            if st.started.take().is_some_and(|t| t.elapsed() > self.d.second * 120) {
                st.crashes = 0;
            }
            let d = DELAYS[st.crashes.min(DELAYS.len() - 1)];
            st.crashes += 1;
            self.d.second * d
        });
        self.in_background(move |p| {
            std::thread::sleep(wait);
            let go = {
                let st = lock(&p.st);
                st.want && st.run == run
            };
            if go {
                p.start();
            }
        });
    }

    pub fn stop(&self) {
        let pid = self.change(|st| {
            st.want = false;
            st.run += 1;
            st.busy = false;
            st.crashes = 0;
            st.s.status = Phase::Stopped;
            st.s.error = None;
            st.s.claim_url = None;
            st.s.addresses = None;
            st.pid.take()
        });
        if let Some(p) = pid {
            agent::kill(p);
        }
    }

    /// Welche Tunnel es geben soll. Fehlende werden angelegt, sobald der Agent verbunden ist.
    pub fn set_wanted(&self, list: Vec<Wanted>) {
        if lock(&self.st).wanted != list {
            self.change(|st| {
                let old = st.s.tunnels.take().unwrap_or_default();
                let keep = |w: &Wanted| old.iter().find(|e| e.key == w.key && e.name == w.name).cloned();
                st.s.tunnels = Some(list.iter().map(|w| keep(w).unwrap_or_else(|| pending(w))).collect());
                st.made.retain(|n| list.iter().any(|w| w.name == *n));
                st.wanted = list;
            });
        }
        self.in_background(Playit::refresh);
    }

    /// Nach einem Fehler erneut versuchen, z. B. nachdem Premium gebucht wurde.
    pub fn retry(&self) {
        self.change(|st| {
            st.made.clear();
            st.s.tunnels = Some(st.wanted.iter().map(pending).collect());
        });
        self.in_background(Playit::refresh);
    }

    fn secret(&self) -> Option<String> {
        let saved = self.d.vault.get("playit-secret");
        let file = self.d.secret_files.iter().find_map(|f| read_secret(f));
        if let Some(f) = file.as_ref().filter(|f| Some(*f) != saved.as_ref()) {
            let _ = self.d.vault.set("playit-secret", f);
        }
        file.or(saved)
    }

    fn api(&self, path: &str, body: &Value) -> Result<Value, String> {
        let auth = format!("Agent-Key {}", self.secret().ok_or("no-secret")?);
        let h = [("authorization", auth.as_str()), ("content-type", "application/json")];
        let (code, t) = self.d.http.request("POST", &format!("{API}{path}"), &h, Some(&body.to_string()))?;
        let mut v: Value = serde_json::from_str(&t).unwrap_or_default();
        if v["status"] == "success" {
            return Ok(v["data"].take());
        }
        let d = &v["data"];
        Err(d
            .as_str()
            .or(d["type"].as_str())
            .map_or_else(|| format!("HTTP {code}"), str::to_string))
    }

    /// Fragt die vorhandenen Tunnel ab, legt fehlende an und zeigt die Adressen.
    fn refresh(&self) {
        let _one = lock(&self.refreshing);
        let (run, wanted, old, mut made) = {
            let st = lock(&self.st);
            if st.pid.is_none() {
                return;
            }
            (st.run, st.wanted.clone(), st.s.tunnels.clone().unwrap_or_default(), st.made.clone())
        };
        let Ok(mut data) = self.api("/v1/agents/rundata", &json!({})) else {
            return;
        };
        let find = |d: &Value, name: &str| {
            let t = listed(&d["tunnels"], name)?;
            t["display_address"].as_str().filter(|a| !a.is_empty()).map(str::to_string)
        };
        // Ein neuer Tunnel hat anfangs noch keine Adresse oder steht erst unter `pending`. Es gibt ihn trotzdem schon.
        let known = |d: &Value, name: &str| ["tunnels", "pending"].iter().any(|k| listed(&d[*k], name).is_some());
        let ok = |w: &Wanted, a: String| Entry {
            status: "ok",
            address: Some(a),
            ..pending(w)
        };
        let agent = data["agent_id"].as_str().map(str::to_string);
        let (mut list, mut created) = (vec![], false);
        for w in &wanted {
            let cur = old.iter().find(|e| e.key == w.key).cloned().unwrap_or_else(|| pending(w));
            let here = known(&data, &w.name) || made.contains(&w.name);
            list.push(match (find(&data, &w.name), &agent) {
                (Some(a), id) => match self.follow_port(listed(&data["tunnels"], &w.name), id.as_deref(), w, &wanted) {
                    Ok(()) => ok(w, a),
                    Err(e) => Entry {
                        status: "error",
                        message: Some(e),
                        ..pending(w)
                    },
                },
                (None, Some(id)) if cur.status == "pending" && !here => match self.create(id, w) {
                    Ok(()) => {
                        created = true;
                        made.insert(w.name.clone());
                        pending(w)
                    }
                    Err(c) => {
                        let (status, message) = explain(&c);
                        Entry {
                            status,
                            message: Some(message),
                            ..pending(w)
                        }
                    }
                },
                _ => cur,
            });
        }
        if created {
            lock(&self.st).made.extend(made);
            if let Ok(d) = self.api("/v1/agents/rundata", &json!({})) {
                data = d;
                for (w, e) in wanted.iter().zip(&mut list) {
                    if let Some(a) = find(&data, &w.name) {
                        *e = ok(w, a);
                    }
                }
            }
        }
        let addresses: Vec<Address> = data["tunnels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some(Address {
                    address: t["display_address"].as_str()?.into(),
                    name: t["name"].as_str().map(str::to_string),
                    proto: t["port_type"].as_str().unwrap_or("tcp").into(),
                })
            })
            .collect();
        {
            let st = lock(&self.st);
            // Inzwischen gestoppt oder andere Wünsche: Der nächste Durchlauf übernimmt.
            if st.run != run || st.wanted != wanted {
                return;
            }
            let same = st.s.addresses.as_ref() == Some(&addresses) && st.s.tunnels.clone().unwrap_or_default() == list;
            if same && st.s.status == Phase::Running {
                return;
            }
        }
        self.change(|st| {
            if st.run == run && st.wanted == wanted {
                st.s.addresses = Some(addresses);
                st.s.tunnels = Some(list);
                st.s.status = Phase::Running;
                st.s.claim_url = None;
            }
        });
    }

    /// Hat der Server einen anderen Port bekommen, muss auch der vorhandene Tunnel dorthin zeigen.
    fn follow_port(&self, t: Option<&Value>, agent: Option<&str>, w: &Wanted, all: &[Wanted]) -> Result<(), String> {
        let field = |t: &Value| {
            let l = t["agent_config"]["fields"].as_array()?;
            let f = l.iter().find(|f| f["name"] == "local_port")?;
            f["value"].as_str()?.trim().parse::<u16>().ok()
        };
        // Teilen sich zwei Server einen Namen, ist nicht klar, wem der Tunnel gehört.
        let own = all.iter().filter(|x| x.name == w.name).count() == 1;
        let Some((t, id)) = t.filter(|t| own && field(t).is_some_and(|p| p != w.port)).zip(agent) else {
            return Ok(());
        };
        let body = json!({
            "tunnel_id": t["id"], "local_ip": "127.0.0.1", "local_port": w.port, "agent_id": id,
            "enabled": t["disabled_reason"].is_null(),
        });
        self.api("/tunnels/update", &body).map(drop).map_err(|e| {
            format!(
                "Der Tunnel zeigt noch auf den alten Port und ließ sich nicht ändern ({e}). Stelle ihn bei playit.gg auf {}.",
                w.port
            )
        })
    }

    fn create(&self, agent: &str, w: &Wanted) -> Result<(), String> {
        let body = json!({
            "name": w.name,
            "tunnel_type": if w.bedrock { "minecraft-bedrock" } else { "minecraft-java" },
            "port_type": if w.bedrock { "udp" } else { "tcp" },
            "port_count": 1,
            "origin": { "type": "agent", "data": { "agent_id": agent, "local_ip": "127.0.0.1", "local_port": w.port } },
            "enabled": true, "alloc": null, "firewall_id": null, "proxy_protocol": null,
        });
        self.api("/tunnels/create", &body).map(drop)
    }
}

impl Drop for Playit {
    fn drop(&mut self) {
        if let Some(p) = lock(&self.st).pid.take() {
            agent::kill(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_links_to_playit_count() {
        assert_eq!(
            claim_url("Visit https://playit.gg/claim/ab12 now").as_deref(),
            Some("https://playit.gg/claim/ab12")
        );
        assert_eq!(claim_url("https://playit.gg.boese.de/claim/x"), None);
        assert_eq!(claim_url("nichts"), None);
    }

    #[test]
    fn explains_errors() {
        assert_eq!(explain("RequiresPlayitPremium").0, "needs-premium");
        assert_eq!(explain("no-secret").0, "pending");
        assert!(explain("Neu").1.contains("(Neu)"));
        assert!(is_up("INFO agent registered and running") && !is_up("waiting"));
    }

    #[test]
    fn reads_the_key_of_the_agent() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("playit.toml");
        assert_eq!(read_secret(&f), None);
        std::fs::write(&f, "last_update = 1\nsecret_key = \"abc\"\n").unwrap();
        assert_eq!(read_secret(&f).as_deref(), Some("abc"));
    }
}
