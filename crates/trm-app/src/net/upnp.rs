//! Portweiterleitung im Router per UPnP.

use crate::http::{lan_url, Http};
use crate::sys::{is_lan, Sys};
use std::net::Ipv4Addr;
use trm_platform::firewall::Proto;

const SERVICES: [&str; 3] = [
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Control {
    url: String,
    service: &'static str,
}

fn between<'a>(t: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = t.find(a)? + a.len();
    let rest = &t[i..];
    Some(rest[..rest.find(b)?].trim())
}

fn description(xml: &str, base: &str) -> Option<Control> {
    SERVICES.iter().find_map(|s| {
        let i = xml.find(&format!("<serviceType>{s}</serviceType>"))?;
        let u = between(&xml[i..], "<controlURL>", "</controlURL>")?;
        let url = if u.contains("://") {
            u.to_string()
        } else {
            let host = base.strip_prefix("http://")?.split('/').next()?;
            format!("http://{host}/{}", u.trim_start_matches('/'))
        };
        Some(Control { url, service: s })
    })
}

fn xml(s: &str) -> String {
    s.chars()
        .map(|c| {
            if "<>&\"'".contains(c) {
                format!("&#{};", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

pub(crate) fn connect(sys: &dyn Sys, http: &dyn Http) -> Option<Control> {
    let loc = sys.gateway().filter(|u| lan_url(u))?;
    let (code, text) = http.lan("GET", &loc, &[], None).ok()?;
    description(&text, &loc).filter(|c| code == 200 && lan_url(&c.url))
}

fn call(http: &dyn Http, c: &Control, action: &str, args: &[(&str, &str)]) -> Result<String, String> {
    let body: String = args.iter().map(|(k, v)| format!("<{k}>{}</{k}>", xml(v))).collect();
    let body = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{0}\">{body}</u:{action}></s:Body></s:Envelope>",
        c.service
    );
    let act = format!("\"{}#{action}\"", c.service);
    let h = [("content-type", "text/xml; charset=\"utf-8\""), ("soapaction", act.as_str())];
    let (code, t) = http.lan("POST", &c.url, &h, Some(&body))?;
    if code == 200 {
        return Ok(t);
    }
    let why = between(&t, "<errorDescription>", "</errorDescription>");
    Err(why.map_or_else(|| format!("UPnP-Fehler ({code})"), |w| format!("Der Router hat abgelehnt: {w}")))
}

pub(crate) fn external_ip(http: &dyn Http, c: &Control) -> Option<String> {
    let t = call(http, c, "GetExternalIPAddress", &[]).ok()?;
    between(&t, "<NewExternalIPAddress>", "</NewExternalIPAddress>")
        .filter(|s| s.parse::<Ipv4Addr>().is_ok())
        .map(str::to_string)
}

pub(crate) fn add(http: &dyn Http, c: &Control, port: u16, p: Proto, ip: Ipv4Addr, name: &str) -> Result<(), String> {
    if port < 1024 || !is_lan(ip) {
        return Err("Ungültiger Port oder ungültige lokale Adresse.".into());
    }
    let (port, ip) = (port.to_string(), ip.to_string());
    let args = [
        ("NewRemoteHost", ""),
        ("NewExternalPort", &port),
        ("NewProtocol", p.upper()),
        ("NewInternalPort", &port),
        ("NewInternalClient", &ip),
        ("NewEnabled", "1"),
        ("NewPortMappingDescription", name),
        ("NewLeaseDuration", "0"),
    ];
    call(http, c, "AddPortMapping", &args).map(drop)
}

pub(crate) fn delete(http: &dyn Http, c: &Control, port: u16, p: Proto) -> Result<(), String> {
    let port = port.to_string();
    let args = [
        ("NewRemoteHost", ""),
        ("NewExternalPort", port.as_str()),
        ("NewProtocol", p.upper()),
    ];
    call(http, c, "DeletePortMapping", &args).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_control_address() {
        let x =
            "<service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/igd/ctl</controlURL></service>";
        let c = description(x, "http://192.168.1.1:49000/desc/d.xml").unwrap();
        assert_eq!(c.url, "http://192.168.1.1:49000/igd/ctl");
        assert_eq!(c.service, SERVICES[1]);
        assert!(description("<a/>", "http://192.168.1.1/").is_none());
    }

    #[test]
    fn escapes_names() {
        assert_eq!(xml("a<b&\"c"), "a&#60;b&#38;&#34;c");
    }
}
