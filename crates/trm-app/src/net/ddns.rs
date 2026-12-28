//! Eigene Adresse je Server (z. B. play.meinname.net), die auch bei wechselnder öffentlicher IP stimmt.

use super::cloudflare::{valid_domain, valid_label, Cloudflare};
use super::ip::public_ip;
use crate::files::write_atomic;
use crate::servers::{bad, err, internal, lock, now_ms};
use crate::App;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use trm_remote::protocol::{ApiError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Domain {
    pub server_id: String,
    pub host: String,
    pub zone_name: String,
    pub srv: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_updated: Option<u64>,
}

pub(crate) struct Domains {
    file: PathBuf,
    pub(crate) items: Vec<Domain>,
    /// Port, der je Server zuletzt im SRV-Eintrag stand.
    ports: BTreeMap<String, u16>,
}

impl Domains {
    pub fn open(file: &Path) -> Domains {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct F {
            domains: Vec<Domain>,
            #[serde(default)]
            srv_ports: BTreeMap<String, u16>,
        }
        let t = std::fs::read_to_string(file).unwrap_or_default();
        let f = serde_json::from_str::<F>(&t).unwrap_or_default();
        Domains {
            file: file.into(),
            items: f.domains,
            ports: f.srv_ports,
        }
    }
    fn save(&mut self) -> Result<(), ApiError> {
        let items = &self.items;
        self.ports.retain(|id, _| items.iter().any(|i| i.server_id == *id));
        let t = serde_json::to_vec_pretty(&json!({ "domains": self.items, "srvPorts": self.ports })).map_err(internal)?;
        write_atomic(&self.file, &t).map_err(internal)
    }
    pub(crate) fn get(&self, id: &str) -> Option<Domain> {
        self.items.iter().find(|d| d.server_id == id).cloned()
    }
}

fn cf_err(e: String) -> ApiError {
    err(ErrorCode::Network, e)
}

impl App {
    pub(crate) fn cloudflare(&self) -> Result<Cloudflare<'_>, ApiError> {
        let token = self
            .vault
            .get("cloudflare")
            .ok_or_else(|| bad("Es ist kein Cloudflare-Token gespeichert."))?;
        Ok(Cloudflare {
            http: self.servers.o.http.as_ref(),
            token,
        })
    }

    pub(crate) fn domain_set(&self, a: &Value) -> Result<Value, ApiError> {
        let text = |k: &str| a[k].as_str().unwrap_or("").trim().to_lowercase();
        let (id, domain, sub, srv) = (a["id"].as_str().unwrap_or(""), text("domain"), text("sub"), a["srv"] == true);
        if !valid_domain(&domain) {
            return Err(bad("Ungültige Domain."));
        }
        if !sub.is_empty() && !valid_label(&sub) {
            return Err(bad("Ungültiger Subdomain-Name (nur Buchstaben, Zahlen und Bindestriche)."));
        }
        let port = self.servers.record(id)?.port;
        let host = if sub.is_empty() {
            domain.clone()
        } else {
            format!("{sub}.{domain}")
        };
        let clash = |d: &Domains| d.items.iter().any(|i| i.host == host && i.server_id != id);
        if clash(&lock(&self.net.domains)) {
            return Err(err(
                ErrorCode::Conflict,
                format!("{host} wird bereits für einen anderen Server genutzt."),
            ));
        }
        let cf = self.cloudflare()?;
        let ip =
            public_ip(self.servers.o.http.as_ref()).ok_or_else(|| cf_err("Die öffentliche IP konnte nicht ermittelt werden.".into()))?;
        let _one = lock(&self.net.dns);
        let zone = cf.zone(&domain).map_err(cf_err)?.id;
        cf.upsert_a(&zone, &host, &ip).map_err(cf_err)?;
        if srv {
            cf.upsert_srv(&zone, &host, port).map_err(cf_err)?;
        }
        let cfg = Domain {
            server_id: id.into(),
            host,
            zone_name: domain,
            srv,
            last_ip: Some(ip),
            last_updated: Some(now_ms()),
        };
        let mut d = lock(&self.net.domains);
        d.items.retain(|i| i.server_id != id);
        d.items.push(cfg.clone());
        d.ports.insert(id.into(), port);
        d.save()?;
        serde_json::to_value(cfg).map_err(internal)
    }

    /// Entfernt die Adresse. Klappt das bei Cloudflare nicht (z. B. Token widerrufen), verschwindet sie trotzdem aus der App.
    pub(crate) fn domain_remove(&self, id: &str) -> Result<(), ApiError> {
        let Some(c) = lock(&self.net.domains).get(id) else { return Ok(()) };
        if let Ok(cf) = self.cloudflare() {
            if let Err(e) = cf.zone(&c.zone_name).and_then(|z| cf.remove_game(&z.id, &c.host)) {
                self.warn(&format!("DNS-Eintrag {} nicht gelöscht: {e}", c.host));
            }
        }
        let mut d = lock(&self.net.domains);
        d.items.retain(|i| i.server_id != id);
        d.save()
    }

    /// Nach einem Portwechsel zeigt der SRV-Eintrag noch auf den alten Port. Klappt es jetzt nicht, dann beim nächsten Durchlauf.
    pub(crate) fn srv_follow(&self) {
        let _one = lock(&self.net.dns);
        let todo: Vec<(Domain, u16)> = {
            let d = lock(&self.net.domains);
            let port = |i: &Domain| self.servers.record(&i.server_id).ok().map(|r| r.port);
            let old = |i: &Domain| d.ports.get(&i.server_id).copied();
            d.items
                .iter()
                .filter(|i| i.srv)
                .filter_map(|i| Some((i.clone(), port(i).filter(|p| old(i) != Some(*p))?)))
                .collect()
        };
        if todo.is_empty() {
            return;
        }
        let Ok(cf) = self.cloudflare() else { return };
        for (c, port) in todo {
            match cf.zone(&c.zone_name).and_then(|z| cf.upsert_srv(&z.id, &c.host, port)) {
                Ok(()) => {
                    let mut d = lock(&self.net.domains);
                    d.ports.insert(c.server_id, port);
                    if let Err(e) = d.save() {
                        self.warn(&e.error);
                    }
                }
                Err(e) => self.warn(&format!("SRV-Eintrag für {} nicht geändert: {e}", c.host)),
            }
        }
    }

    /// Schreibt neue A-Einträge, wenn sich die öffentliche IP geändert hat. Rückgabe: Anzahl der Änderungen.
    pub(crate) fn ddns_tick(&self) -> usize {
        self.srv_follow();
        let _one = lock(&self.net.dns);
        let items = lock(&self.net.domains).items.clone();
        let Ok(cf) = self.cloudflare() else { return 0 };
        if items.is_empty() {
            return 0;
        }
        let Some(ip) = public_ip(self.servers.o.http.as_ref()) else {
            return 0;
        };
        let mut n = 0;
        for c in items.iter().filter(|i| i.last_ip.as_ref() != Some(&ip)) {
            match cf.zone(&c.zone_name).and_then(|z| cf.upsert_a(&z.id, &c.host, &ip)) {
                Ok(()) => {
                    let mut d = lock(&self.net.domains);
                    if let Some(x) = d.items.iter_mut().find(|i| i.server_id == c.server_id) {
                        x.last_ip = Some(ip.clone());
                        x.last_updated = Some(now_ms());
                    }
                    if let Err(e) = d.save() {
                        self.warn(&e.error);
                    }
                    n += 1;
                }
                Err(e) => self.warn(&format!("DNS-Update für {} fehlgeschlagen: {e}", c.host)),
            }
        }
        n
    }
}
