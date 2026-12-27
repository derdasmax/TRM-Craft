//! Cloudflare: Adressen (A, SRV, CNAME) und Tunnel über die offizielle Schnittstelle.

use crate::http::{enc, Http};
use serde_json::{json, Value};

const API: &str = "https://api.cloudflare.com/client/v4";

pub(crate) fn valid_label(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub(crate) fn valid_domain(d: &str) -> bool {
    let p: Vec<&str> = d.split('.').collect();
    let tld = p.last().copied().unwrap_or("");
    p.len() >= 2 && p.iter().all(|l| valid_label(l)) && (2..=24).contains(&tld.len()) && tld.bytes().all(|c| c.is_ascii_lowercase())
}

pub(crate) struct Cloudflare<'a> {
    pub http: &'a dyn Http,
    pub token: String,
}

/// Zone und Konto einer Domain.
pub(crate) struct Zone {
    pub id: String,
    pub account: Option<String>,
}

impl Cloudflare<'_> {
    fn req(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let auth = format!("Bearer {}", self.token);
        let h = [
            ("authorization", auth.as_str()),
            ("content-type", "application/json"),
            ("accept", "application/json"),
        ];
        let text = body.map(Value::to_string);
        let (code, t) = self
            .http
            .request(method, &format!("{API}{path}"), &h, text.as_deref())
            .map_err(|_| "Keine Verbindung zu Cloudflare. Prüfe deine Internetverbindung.".to_string())?;
        let mut v: Value = serde_json::from_str(&t).unwrap_or_default();
        if v["success"] == true {
            return Ok(v["result"].take());
        }
        if code == 401 || code == 403 {
            let p = path.split('?').next().unwrap_or(path);
            return Err(format!("Cloudflare hat den Token abgelehnt ({p}). Er braucht die Berechtigungen „Zone: DNS: Bearbeiten“, „Konto: Cloudflare Tunnel: Bearbeiten“ und „Konto: Kontoeinstellungen: Lesen“."));
        }
        Err(v["errors"][0]["message"]
            .as_str()
            .map_or_else(|| format!("Cloudflare-Fehler ({code})"), str::to_string))
    }

    fn id(v: &Value) -> Result<String, String> {
        // Die Kennung landet in Adressen. Alles andere als Hex und Bindestriche wäre keine von Cloudflare.
        let s = v["id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        s.map(str::to_string)
            .ok_or_else(|| "Die Antwort von Cloudflare ist nicht lesbar.".into())
    }

    pub fn verify(&self) -> Result<(), String> {
        let r = self.req("GET", "/user/tokens/verify", None)?;
        if r["status"] == "active" {
            Ok(())
        } else {
            Err("Der Token ist nicht aktiv.".into())
        }
    }

    pub fn zone(&self, domain: &str) -> Result<Zone, String> {
        if !valid_domain(domain) {
            return Err("Ungültige Domain.".into());
        }
        let r = self.req("GET", &format!("/zones?name={}", enc(domain)), None)?;
        let z = r.as_array().into_iter().flatten().find(|z| z["name"] == domain);
        let z = z.ok_or_else(|| format!("Die Domain {domain} gehört nicht zu diesem Cloudflare-Konto."))?;
        Ok(Zone {
            id: Self::id(z)?,
            account: Self::id(&z["account"]).ok(),
        })
    }

    fn find(&self, zone: &str, kind: &str, name: &str) -> Result<Option<String>, String> {
        let r = self.req("GET", &format!("/zones/{zone}/dns_records?type={kind}&name={}", enc(name)), None)?;
        r.as_array().and_then(|a| a.first()).map(Self::id).transpose()
    }

    fn upsert(&self, zone: &str, kind: &str, name: &str, mut body: Value) -> Result<(), String> {
        body["type"] = kind.into();
        body["name"] = name.into();
        body["comment"] = "TRM-Craft".into();
        match self.find(zone, kind, name)? {
            Some(id) => self.req("PUT", &format!("/zones/{zone}/dns_records/{id}"), Some(&body)),
            None => self.req("POST", &format!("/zones/{zone}/dns_records"), Some(&body)),
        }
        .map(drop)
    }

    fn drop_record(&self, zone: &str, kind: &str, name: &str) -> Result<(), String> {
        if let Some(id) = self.find(zone, kind, name)? {
            self.req("DELETE", &format!("/zones/{zone}/dns_records/{id}"), None)?;
        }
        Ok(())
    }

    /// Nicht über den Proxy von Cloudflare, sonst kommt Minecraft-Verkehr nicht durch.
    pub fn upsert_a(&self, zone: &str, host: &str, ip: &str) -> Result<(), String> {
        self.upsert(zone, "A", host, json!({ "content": ip, "ttl": 60, "proxied": false }))
    }

    /// Damit Java-Spieler ohne Port beitreten können. Bedrock kennt kein SRV.
    pub fn upsert_srv(&self, zone: &str, host: &str, port: u16) -> Result<(), String> {
        let data = json!({ "priority": 0, "weight": 5, "port": port, "target": host });
        self.upsert(zone, "SRV", &format!("_minecraft._tcp.{host}"), json!({ "ttl": 60, "data": data }))
    }

    /// Tunnel-Einträge müssen über den Proxy laufen.
    pub fn upsert_cname(&self, zone: &str, host: &str, tunnel: &str) -> Result<(), String> {
        let to = format!("{tunnel}.cfargotunnel.com");
        self.upsert(zone, "CNAME", host, json!({ "content": to, "ttl": 1, "proxied": true }))
    }

    pub fn remove_game(&self, zone: &str, host: &str) -> Result<(), String> {
        self.drop_record(zone, "A", host)?;
        self.drop_record(zone, "SRV", &format!("_minecraft._tcp.{host}"))
    }

    pub fn remove_cname(&self, zone: &str, host: &str) -> Result<(), String> {
        self.drop_record(zone, "CNAME", host)
    }

    pub fn tunnel(&self, account: &str, name: &str) -> Result<String, String> {
        let r = self.req(
            "GET",
            &format!("/accounts/{account}/cfd_tunnel?name={}&is_deleted=false", enc(name)),
            None,
        )?;
        if let Some(t) = r.as_array().into_iter().flatten().find(|t| t["name"] == name) {
            return Self::id(t);
        }
        let b = json!({ "name": name, "config_src": "cloudflare" });
        Self::id(&self.req("POST", &format!("/accounts/{account}/cfd_tunnel"), Some(&b))?)
    }

    pub fn tunnel_token(&self, account: &str, tunnel: &str) -> Result<String, String> {
        let r = self.req("GET", &format!("/accounts/{account}/cfd_tunnel/{tunnel}/token"), None)?;
        r.as_str()
            .map(str::to_string)
            .ok_or_else(|| "Cloudflare hat keinen Tunnel-Token geliefert.".into())
    }

    /// Leitet `host` an den lokalen Dienst weiter, alles andere liefert 404.
    pub fn configure_tunnel(&self, account: &str, tunnel: &str, host: &str, port: u16) -> Result<(), String> {
        let ingress = json!([{ "hostname": host, "service": format!("http://127.0.0.1:{port}"), "originRequest": {} }, { "service": "http_status:404" }]);
        let b = json!({ "config": { "ingress": ingress } });
        self.req("PUT", &format!("/accounts/{account}/cfd_tunnel/{tunnel}/configurations"), Some(&b))
            .map(drop)
    }

    pub fn delete_tunnel(&self, account: &str, tunnel: &str) -> Result<(), String> {
        let _ = self.req("DELETE", &format!("/accounts/{account}/cfd_tunnel/{tunnel}/connections"), None);
        self.req("DELETE", &format!("/accounts/{account}/cfd_tunnel/{tunnel}"), None)
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["meinname.net", "a.b-c.de"] {
            assert!(valid_domain(ok), "{ok}");
        }
        for no in ["localhost", "a..de", "-a.de", "a.d3", "a b.de", ""] {
            assert!(!valid_domain(no), "{no}");
        }
        assert!(valid_label("play") && !valid_label("play.x") && !valid_label("Play"));
    }
}
