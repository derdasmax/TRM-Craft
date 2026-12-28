//! Benachrichtigungen aufs Handy: über ntfy (ohne Konto) oder als Direktnachricht vom Discord-Bot.

use crate::servers::{bad, err, internal, lock, now_ms, random_hex};
use crate::App;
use chrono::{Local, NaiveTime, Timelike};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use trm_remote::protocol::{ApiError, ErrorCode};

const TOPIC: &str = "ntfy";
/// Dieselbe Meldung kommt höchstens so oft: Wer dreimal kurz hintereinander beitritt, löst eine Nachricht aus.
const REPEAT_MS: u64 = 5 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Crash,
    Join,
    Problem,
    Update,
    Backup,
}

impl Kind {
    fn key(self) -> &'static str {
        match self {
            Kind::Crash => "crash",
            Kind::Join => "join",
            Kind::Problem => "problem",
            Kind::Update => "update",
            Kind::Backup => "backup",
        }
    }
    /// Wichtigkeit bei ntfy (1–5) und das Symbol vor dem Titel.
    fn look(self) -> (u8, &'static str) {
        match self {
            Kind::Crash => (5, "rotating_light"),
            Kind::Backup | Kind::Problem => (4, "warning"),
            Kind::Join => (3, "wave"),
            Kind::Update => (2, "sparkles"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Phone {
    sent: Mutex<HashMap<String, u64>>,
}

/// Liegt `now` zwischen `from` und `to`? Der Zeitraum darf über Mitternacht gehen.
pub(crate) fn within(now: NaiveTime, from: &str, to: &str) -> bool {
    let t = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").ok();
    let (Some(a), Some(b)) = (t(from), t(to)) else { return false };
    let now = NaiveTime::from_hms_opt(now.hour(), now.minute(), 0).unwrap_or(now);
    if a <= b {
        (a..b).contains(&now)
    } else {
        now >= a || now < b
    }
}

/// Soll diese Meldung jetzt aufs Handy? In ruhigen Zeiten nur Abstürze.
fn wanted(set: &Value, kind: Kind, now: NaiveTime) -> bool {
    let q = &set["quiet"];
    let quiet = q["enabled"] == true && within(now, q["from"].as_str().unwrap_or(""), q["to"].as_str().unwrap_or(""));
    set["events"][kind.key()] == true && (!quiet || kind == Kind::Crash)
}

impl App {
    /// Schickt eine Meldung im Hintergrund an alle eingeschalteten Wege.
    pub(crate) fn phone(&self, kind: Kind, title: &str, text: &str) {
        let set = self.setting("phone");
        if set["ntfy"] != true && set["discord"] != true || !wanted(&set, kind, Local::now().time()) {
            return;
        }
        let (key, now) = (format!("{}|{title}|{text}", kind.key()), now_ms());
        {
            let mut m = lock(&self.phone.sent);
            m.retain(|_, t| now.saturating_sub(*t) < REPEAT_MS);
            if m.insert(key, now).is_some() {
                return;
            }
        }
        let (me, title, text) = (self.me.clone(), title.to_string(), text.to_string());
        self.servers.o.rt.spawn_blocking(move || {
            let Some(a) = me.upgrade() else { return };
            if let Err(e) = a.phone_send(&set, kind, &title, &text) {
                a.warn(&format!("Handy-Benachrichtigung nicht gesendet: {e}"));
            }
        });
    }

    fn phone_send(&self, set: &Value, kind: Kind, title: &str, text: &str) -> Result<(), String> {
        let text: String = text.chars().take(1500).collect();
        let a = if set["ntfy"] == true {
            self.ntfy(set, kind, title, &text)
        } else {
            Ok(())
        };
        let b = if set["discord"] == true {
            self.discord_dm(set["discordUser"].as_str().unwrap_or(""), title, &text)
        } else {
            Ok(())
        };
        a.and(b)
    }

    fn ntfy(&self, set: &Value, kind: Kind, title: &str, text: &str) -> Result<(), String> {
        let topic = self.vault.get(TOPIC).ok_or("Für ntfy ist noch kein Thema angelegt.")?;
        let url = format!("{}/", set["server"].as_str().unwrap_or("https://ntfy.sh").trim_end_matches('/'));
        let (priority, tag) = kind.look();
        let body = json!({ "topic": topic, "title": title, "message": text, "priority": priority, "tags": [tag] }).to_string();
        let h = [("content-type", "application/json")];
        let http = &self.servers.o.http;
        // Ein eigener ntfy-Server im Heimnetz hat oft kein https.
        let r = if crate::http::lan_url(&url) {
            http.lan("POST", &url, &h, Some(&body))
        } else {
            http.request("POST", &url, &h, Some(&body))
        };
        match r {
            Ok((200..=299, _)) => Ok(()),
            Ok((429, _)) => Err("ntfy nimmt gerade keine weiteren Nachrichten an. Versuche es später noch einmal.".into()),
            Ok((c, _)) => Err(format!("ntfy hat die Nachricht abgelehnt ({c}).")),
            Err(_) => Err("ntfy ist nicht erreichbar. Prüfe die Adresse und deine Internetverbindung.".into()),
        }
    }

    fn phone_state(&self) -> Value {
        let set = self.setting("phone");
        let server = set["server"].as_str().unwrap_or("https://ntfy.sh").to_string();
        let topic = self.vault.get(TOPIC);
        json!({
            "topic": topic, "url": topic.as_ref().map(|t| format!("{server}/{t}")),
            "bot": self.vault.get(crate::discord::TOKEN).is_some(), "people": self.discord.people(),
        })
    }

    pub(crate) fn phone_cmd(&self, c: &str, a: &Value) -> Option<Result<Value, ApiError>> {
        Some(match c {
            "phone.state" => Ok(self.phone_state()),
            // Das Thema ist zugleich das Passwort: lang, zufällig und jederzeit austauschbar.
            "phone.newTopic" => self
                .vault
                .set(TOPIC, &format!("trm-craft-{}", random_hex(10)))
                .map(|()| self.phone_state())
                .map_err(internal),
            "phone.test" => {
                let set = self.setting("phone");
                if set["ntfy"] != true && set["discord"] != true {
                    return Some(Err(bad("Schalte zuerst ntfy oder Discord ein.")));
                }
                let kind = a.as_str().map_or(Kind::Update, |k| match k {
                    "crash" => Kind::Crash,
                    "join" => Kind::Join,
                    "problem" => Kind::Problem,
                    "backup" => Kind::Backup,
                    _ => Kind::Update,
                });
                self.phone_send(&set, kind, "TRM-Craft", "Verbunden. So sehen Nachrichten auf deinem Handy aus.")
                    .map(|()| Value::Null)
                    .map_err(|e| err(ErrorCode::Network, e))
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use std::time::Duration;

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 30).unwrap()
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        for (t, inside) in [
            (at(22, 0), true),
            (at(3, 0), true),
            (at(7, 59), true),
            (at(8, 0), false),
            (at(12, 0), false),
        ] {
            assert_eq!(within(t, "22:00", "08:00"), inside, "{t}");
        }
        assert!(within(at(13, 0), "12:00", "14:00") && !within(at(14, 0), "12:00", "14:00"));
        assert!(!within(at(5, 0), "05:00", "05:00") && !within(at(5, 0), "kaputt", "08:00"));
    }

    #[test]
    fn at_night_only_crashes() {
        let set = json!({ "events": { "crash": true, "join": true, "backup": false }, "quiet": { "enabled": true, "from": "22:00", "to": "08:00" } });
        assert!(wanted(&set, Kind::Crash, at(3, 0)) && !wanted(&set, Kind::Join, at(3, 0)));
        assert!(wanted(&set, Kind::Join, at(12, 0)) && !wanted(&set, Kind::Backup, at(12, 0)));
    }

    #[test]
    fn sends_once_and_never_logs_the_topic() {
        let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
        let http = MockHttp {
            texts: [("POST https://ntfy.sh/".to_string(), "{}".to_string())].into(),
            ..MockHttp::default()
        };
        let log = http.log.clone();
        let a = crate::tests::app_with(d.path(), &rt, http);
        assert!(a.handle("phone.test", Value::Null).is_err(), "noch nichts eingeschaltet");
        a.handle(
            "settings.update",
            json!({ "phone": { "ntfy": true, "quiet": { "enabled": false }, "events": { "join": false } } }),
        )
        .unwrap();
        let s = a.handle("phone.newTopic", Value::Null).unwrap();
        let topic = s["topic"].as_str().unwrap().to_string();
        assert!(topic.len() >= 30 && s["url"].as_str().unwrap().ends_with(&topic));
        for _ in 0..3 {
            a.phone(Kind::Crash, "Test", "abgestürzt");
        }
        a.phone(Kind::Join, "Test", "Max");
        for _ in 0..100 {
            if !lock(&log).is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        let l = lock(&log).clone();
        assert_eq!(l.len(), 1, "{l:?}");
        assert!(l[0].contains("\"priority\":5") && l[0].contains(&topic));
        let own = std::fs::read_to_string(a.dirs.logs.join("main.log")).unwrap_or_default();
        assert!(!own.contains(&topic));
    }
}
