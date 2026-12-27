//! Diagnose: Java, Speicherplatz, RAM, Ports, playit, SFTP, Firewall und Internet. Jeder Haken ist grün, gelb oder rot, mit Lösung.

use crate::servers::port_free;
use crate::{javamgr, problems, App};
use serde_json::{json, Value};

const MOJANG: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

type Fix = Option<(&'static str, &'static str)>;

fn check(id: &str, group: &str, label: &str, status: &str, detail: String, fix: Fix) -> Value {
    let mut v = json!({ "id": id, "group": group, "label": label, "status": status, "detail": detail });
    if let Some((kind, label)) = fix {
        v["fix"] = json!({ "kind": kind, "label": label });
    }
    v
}

fn disk(free: Option<f64>) -> Value {
    let clean = Some(("open-cleaner", "Speicher-Aufräumer öffnen"));
    let (status, detail, fix) = match free {
        None => ("warn", "Konnte nicht gelesen werden.".to_string(), None),
        Some(g) if g < 2.0 => (
            "fail",
            format!("Nur {g:.1} GB frei. Welten können nicht mehr gespeichert werden."),
            clean,
        ),
        Some(g) if g < 10.0 => (
            "warn",
            format!("{g:.1} GB frei: knapp. Unter 10 GB lohnt sich das Aufräumen."),
            clean,
        ),
        Some(g) => ("ok", format!("{g:.0} GB frei."), None),
    };
    check("disk", "system", "Speicherplatz", status, detail, fix)
}

fn ram(total_mb: u64, free_mb: u64) -> Value {
    let (t, f) = (total_mb as f64 / 1024.0, free_mb as f64 / 1024.0);
    let (status, detail) = if free_mb < 1024 {
        ("warn", format!("Nur {f:.1} GB von {t:.0} GB frei. Schließe andere Programme."))
    } else {
        ("ok", format!("{f:.1} GB von {t:.0} GB frei."))
    };
    check("ram", "system", "Arbeitsspeicher", status, detail, None)
}

impl App {
    fn online(&self) -> bool {
        self.servers.o.http.request("HEAD", MOJANG, &[], None).is_ok_and(|(s, _)| s < 500)
    }

    fn data_writable(&self) -> bool {
        let f = self.dirs.data.join(".write-test");
        std::fs::write(&f, "1").and_then(|()| std::fs::remove_file(&f)).is_ok()
    }

    pub(crate) fn diagnose(&self) -> Vec<Value> {
        // Netz- und Firewall-Abfragen dauern am längsten und laufen deshalb nebeneinander.
        let (servers, online) = std::thread::scope(|s| {
            let net = s.spawn(|| self.online());
            (self.diagnose_servers(), net.join().unwrap_or(false))
        });
        let (total, free) = problems::memory();
        let mut out = vec![disk(self.disk().map(|d| d.0)), ram(total, free)];
        out.push(if self.data_writable() {
            check("data", "system", "Datenordner", "ok", "Schreibzugriff vorhanden.".into(), None)
        } else {
            let why = "TRM-Craft darf in seinen Datenordner nicht schreiben (Virenprogramm oder Rechte).";
            check("data", "system", "Datenordner", "fail", why.into(), None)
        });
        if [self.dirs.java(), self.dirs.data.clone()].iter().any(|d| trm_platform::noexec(d)) {
            let why = "Aus dem Ordner von TRM-Craft darf dein System keine Programme starten (noexec). Java und Bedrock laufen dort nicht. Lege den Ordner auf ein Laufwerk ohne diese Sperre.";
            out.push(check("noexec", "system", "Programme starten", "fail", why.into(), None));
        }
        let (status, text) = if online {
            ("ok", "Mojang-Server sind erreichbar.")
        } else {
            ("fail", "Kein Zugriff auf die Mojang-Server. Downloads und Anmeldung gehen nicht.")
        };
        out.push(check("internet", "netzwerk", "Internetverbindung", status, text.into(), None));
        out.extend(self.diagnose_java());
        out.extend(servers);
        out.push(self.diagnose_playit());
        out.push(self.diagnose_sftp());
        out
    }

    fn diagnose_java(&self) -> Vec<Value> {
        let have: Vec<u32> = javamgr::list(&self.dirs.java(), self.dirs.os).into_iter().map(|j| j.0).collect();
        let list = self.servers.list();
        let majors = list.iter().filter_map(|s| s["javaMajor"].as_u64()).filter(|m| *m > 0);
        let need: std::collections::BTreeSet<u64> = majors.collect();
        if need.is_empty() {
            return vec![check("java", "java", "Java", "ok", "Noch kein Server braucht Java.".into(), None)];
        }
        let one = |n: u64| {
            let (status, text) = if have.iter().any(|h| u64::from(*h) == n) {
                ("ok", "Installiert.")
            } else {
                ("warn", "Wird beim ersten Start geladen (ein paar Hundert MB).")
            };
            check(&format!("java-{n}"), "java", &format!("Java {n}"), status, text.into(), None)
        };
        need.into_iter().map(one).collect()
    }

    fn diagnose_servers(&self) -> Vec<Value> {
        let total = problems::memory().0;
        let mut out = vec![];
        for s in self.servers.list() {
            let (id, name) = (s["id"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default());
            let port = s["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
            let running = matches!(s["status"].as_str(), Some("running" | "starting"));
            let label = format!("Port {port} ({name})");
            out.push(if running || port_free(port, s["edition"] == "bedrock") {
                let text = if running { "Wird vom laufenden Server genutzt." } else { "Frei." };
                check(&format!("port-{id}"), "server", &label, "ok", text.into(), None)
            } else {
                let text = "Belegt: ein anderes Programm oder ein zweiter Server nutzt ihn.";
                let fix = Some(("open-properties", "Port ändern"));
                check(&format!("port-{id}"), "server", &label, "fail", text.into(), fix)
            });
            let proxy = matches!(s["loader"].as_str(), Some("velocity" | "waterfall" | "bungeecord"));
            if !proxy && s["eulaAcceptedAt"].as_str().is_none_or(str::is_empty) {
                let fix = Some(("open-properties", "Server-Einstellungen öffnen"));
                let text = "Noch nicht akzeptiert: Der Server startet nicht.";
                out.push(check(
                    &format!("eula-{id}"),
                    "server",
                    &format!("EULA ({name})"),
                    "fail",
                    text.into(),
                    fix,
                ));
            }
            let mb = s["ramMb"].as_u64().unwrap_or(0);
            if mb * 10 > total * 8 {
                let (g, t) = (mb as f64 / 1024.0, total as f64 / 1024.0);
                let text = format!("{g:.1} GB von {t:.0} GB: zu viel, der PC wird langsam.");
                let label = format!("RAM-Zuteilung ({name})");
                let fix = Some(("open-properties", "RAM senken"));
                out.push(check(&format!("ramset-{id}"), "server", &label, "warn", text, fix));
            }
            let Some(Ok(fw)) = self.net_cmd("net.firewall.status", &json!(id)) else {
                continue;
            };
            if fw["supported"] == true {
                let rules = fw["rules"].as_array().map(Vec::as_slice).unwrap_or_default();
                let label = format!("Firewall ({name})");
                let fine = !rules.is_empty() && rules.iter().all(|r| r["present"] == true);
                out.push(if fine {
                    check(&format!("fw-{id}"), "netzwerk", &label, "ok", "Regeln sind angelegt.".into(), None)
                } else {
                    let text = "Es fehlen Firewall-Regeln. Nur nötig, wenn jemand von außen oder im Heimnetz beitreten soll.";
                    let fix = Some(("open-network", "Netzwerk öffnen"));
                    check(&format!("fw-{id}"), "netzwerk", &label, "warn", text.into(), fix)
                });
            }
        }
        out
    }

    fn diagnose_playit(&self) -> Value {
        let t = match self.net_cmd("net.tunnel.state", &Value::Null) {
            Some(Ok(v)) => v,
            _ => Value::Null,
        };
        let (status, detail, fix): (_, _, Fix) = match t["status"].as_str() {
            Some("running") => ("ok", "Agent verbunden.", None),
            Some("error") => (
                "fail",
                t["error"].as_str().unwrap_or("Fehler beim Agenten."),
                Some(("open-network", "Netzwerk öffnen")),
            ),
            Some("stopped") | None => ("ok", "Aus (nicht nötig, wenn niemand von außen beitritt).", None),
            Some(_) => ("ok", "Startet …", None),
        };
        check("playit", "netzwerk", "playit.gg", status, detail.into(), fix)
    }

    fn diagnose_sftp(&self) -> Value {
        let s = self.setting("sftp");
        let open = Some(("open-sftp", "SFTP öffnen"));
        let (status, detail, fix) = match (s["enabled"] == true, self.sftp.server.port()) {
            (false, _) => ("ok", "Aus.".to_string(), None),
            (true, Some(p)) => ("ok", format!("Läuft auf Port {p}."), None),
            (true, None) => ("fail", self.sftp.last_error().unwrap_or_else(|| "Läuft nicht.".into()), open),
        };
        check("sftp", "netzwerk", "SFTP", status, detail, fix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds() {
        assert_eq!(disk(Some(1.5))["status"], "fail");
        assert_eq!(disk(Some(9.9))["fix"]["kind"], "open-cleaner");
        assert_eq!(
            (disk(Some(50.0))["status"].clone(), disk(None)["status"].clone()),
            (json!("ok"), json!("warn"))
        );
        assert_eq!(
            (ram(16_000, 900)["status"].clone(), ram(16_000, 4000)["status"].clone()),
            (json!("warn"), json!("ok"))
        );
    }
}
