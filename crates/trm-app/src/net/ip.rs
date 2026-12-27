use crate::http::Http;
use serde_json::Value;
use std::net::Ipv4Addr;

pub(crate) fn public_ip(http: &dyn Http) -> Option<String> {
    let (code, t) = http.request("GET", "https://api.ipify.org?format=json", &[], None).ok()?;
    let v: Value = serde_json::from_str(&t).ok()?;
    let ip = v["ip"].as_str().filter(|s| code == 200 && s.parse::<Ipv4Addr>().is_ok())?;
    Some(ip.to_string())
}
