//! Benachrichtigungen: Aus Zustandsänderungen eines Servers werden Hinweise auf dem Desktop und in Discord.

use crate::servers::{bad, err, lock};
use crate::App;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use trm_remote::protocol::{ApiError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started,
    Stopped,
    Crashed,
    Join(String),
    Leave(String),
}

#[derive(Debug, Clone, Default)]
pub struct Snap {
    pub status: String,
    pub players: BTreeSet<String>,
}

/// Vergleicht zwei Zustände.
pub fn diff(prev: Option<&Snap>, next: &Snap) -> Vec<Event> {
    let mut v = Vec::new();
    let was = prev.map_or("stopped", |p| p.status.as_str());
    if was != next.status {
        match next.status.as_str() {
            "running" => v.push(Event::Started),
            "crashed" => v.push(Event::Crashed),
            "stopped" if was == "running" || was == "stopping" => v.push(Event::Stopped),
            _ => {}
        }
    }
    let none = BTreeSet::new();
    let before = prev.map_or(&none, |p| &p.players);
    v.extend(next.players.difference(before).cloned().map(Event::Join));
    v.extend(before.difference(&next.players).cloned().map(Event::Leave));
    v
}

/// Nur echte Discord-Webhooks: So kann niemand die App Anfragen an beliebige Adressen schicken lassen.
pub fn is_webhook(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let Some((host, path)) = rest.split_once('/') else { return false };
    let mut p = path.split('/');
    let token = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"].contains(&host)
        && p.next() == Some("api")
        && p.next() == Some("webhooks")
        && p.next().is_some_and(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_digit()))
        && p.next().is_some_and(token)
        && p.next().is_none()
}

fn payload(text: &str, color: u32) -> Value {
    let t: String = text.chars().take(1800).collect();
    json!({ "username": "TRM-Craft", "allowed_mentions": { "parse": [] }, "embeds": [{ "description": t, "color": color }] })
}

impl App {
    fn discord(&self, id: &str, body: &Value) -> Result<(), String> {
        let url = self
            .vault
            .get(&format!("discord:{id}"))
            .filter(|u| is_webhook(u))
            .ok_or("Es ist kein Discord-Webhook gespeichert.")?;
        let h = [("content-type", "application/json")];
        match self.servers.o.http.request("POST", &url, &h, Some(&body.to_string())) {
            Ok((200..=299, _)) => Ok(()),
            Ok((c, _)) => Err(format!("Discord hat die Nachricht abgelehnt ({c}).")),
            // Die Fehlermeldung könnte die geheime Adresse enthalten.
            Err(_) => Err("Discord ist nicht erreichbar.".into()),
        }
    }

    pub(crate) fn discord_test(&self, id: &str) -> Result<Value, ApiError> {
        self.servers.record(id)?;
        if self.vault.get(&format!("discord:{id}")).is_none() {
            return Err(bad("Es ist kein Discord-Webhook gespeichert."));
        }
        self.discord(id, &payload("TRM-Craft ist verbunden. Dies ist eine Testnachricht.", 0xfb_bf24))
            .map(|()| Value::Null)
            .map_err(|e| err(ErrorCode::Network, e))
    }

    /// Wertet jede Zustandsmeldung eines Servers aus. Liefert die Ereignisse auch für die Fernsteuerung.
    pub(crate) fn notify_status(&self, v: &Value) -> Vec<Event> {
        let id = v["id"].as_str().unwrap_or("").to_string();
        let next = Snap {
            status: v["status"].as_str().unwrap_or("").into(),
            players: v["players"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p.as_str().map(str::to_string))
                .collect(),
        };
        let events = {
            let mut m = lock(&self.snaps);
            let e = diff(m.get(&id), &next);
            m.insert(id.clone(), next);
            e
        };
        let name = v["name"].as_str().unwrap_or("");
        let set = &v["notify"];
        let desktop = set["desktop"] == true && self.setting("notifications")["desktop"] == true;
        for e in &events {
            let social = matches!(e, Event::Join(_) | Event::Leave(_));
            if social && set["joins"] != true {
                continue;
            }
            let b = |n: &str| format!("**{n}**");
            let text = |n: &str| match e {
                Event::Started => format!("{n} ist online."),
                Event::Stopped => format!("{n} wurde gestoppt."),
                Event::Crashed => format!("{n} ist abgestürzt."),
                Event::Join(p) => format!("{p} hat {n} betreten."),
                Event::Leave(p) => format!("{p} hat {n} verlassen."),
            };
            if desktop && !matches!(e, Event::Leave(_) | Event::Stopped) {
                self.host.notify("TRM-Craft", &text(name));
            }
            if set["discord"] == true {
                let color = match e {
                    Event::Started => 0x34_d399,
                    Event::Crashed => 0xf8_7171,
                    Event::Join(_) => 0x6e_a8ff,
                    Event::Stopped | Event::Leave(_) => 0x8c_94a0,
                };
                let mut t = text(&b(name));
                if let (Event::Crashed, Some(m)) = (e, v["lastCrash"]["message"].as_str()) {
                    t = format!("{t}\n{m}");
                }
                let (me, id, body) = (self.me.clone(), id.clone(), payload(&t, color));
                self.servers.o.rt.spawn_blocking(move || {
                    let Some(a) = me.upgrade() else { return };
                    if let Err(m) = a.discord(&id, &body) {
                        a.servers.note(&id, &format!("[TRM-Craft] Discord: {m}"));
                    }
                });
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(s: &str, p: &[&str]) -> Snap {
        Snap {
            status: s.into(),
            players: p.iter().map(|x| x.to_string()).collect(),
        }
    }

    #[test]
    fn events_from_changes() {
        assert_eq!(diff(None, &snap("stopped", &[])), vec![]);
        assert_eq!(
            diff(Some(&snap("starting", &[])), &snap("running", &["Max"])),
            vec![Event::Started, Event::Join("Max".into())]
        );
        assert_eq!(
            diff(Some(&snap("running", &["Max"])), &snap("stopped", &[])),
            vec![Event::Stopped, Event::Leave("Max".into())]
        );
        assert_eq!(diff(Some(&snap("crashed", &[])), &snap("stopped", &[])), vec![]);
    }

    #[test]
    fn only_real_webhooks() {
        assert!(is_webhook("https://discord.com/api/webhooks/123/ab-C_d"));
        for u in [
            "http://discord.com/api/webhooks/1/a",
            "https://discord.com.evil.net/api/webhooks/1/a",
            "https://discord.com@evil.net/api/webhooks/1/a",
            "https://discord.com/api/webhooks/1/a/../x",
            "https://discord.com/api/webhooks/x/a",
            "https://discord.com/api/webhooks/1/a?x=1",
        ] {
            assert!(!is_webhook(u), "{u}");
        }
    }
}
