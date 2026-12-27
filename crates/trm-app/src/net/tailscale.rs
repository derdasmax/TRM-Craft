use crate::sys::Sys;
use serde_json::{json, Value};
use std::net::IpAddr;
use std::time::Duration;

const PROGRAMS: [&str; 3] = if trm_platform::WINDOWS {
    [
        "tailscale",
        "C:\\Program Files\\Tailscale\\tailscale.exe",
        "C:\\Program Files (x86)\\Tailscale\\tailscale.exe",
    ]
} else {
    ["tailscale", "/usr/bin/tailscale", "/usr/local/bin/tailscale"]
};

fn off(error: &str) -> Value {
    json!({ "installed": true, "running": false, "ips": [], "error": error })
}

/// Liest die Ausgabe von `tailscale status --json`.
fn parse(text: &str) -> Value {
    let Ok(d) = serde_json::from_str::<Value>(text) else {
        return off("Die Ausgabe von Tailscale war nicht lesbar.");
    };
    let ips: Vec<&str> = d["Self"]["TailscaleIPs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| s.parse::<IpAddr>().is_ok())
        .collect();
    let state = d["BackendState"].as_str().unwrap_or("unbekannt");
    if state == "Running" && !ips.is_empty() {
        let mut v = json!({ "installed": true, "running": true, "ips": ips });
        if let Some(n) = d["Self"]["DNSName"]
            .as_str()
            .map(|n| n.trim_end_matches('.'))
            .filter(|n| !n.is_empty())
        {
            v["dnsName"] = n.into();
        }
        return v;
    }
    let mut v = off(&match state {
        "NeedsLogin" => "Tailscale ist nicht angemeldet. Öffne Tailscale und melde dich an.".to_string(),
        "Stopped" if trm_platform::WINDOWS => "Tailscale ist ausgeschaltet. Schalte es in der Taskleiste ein.".into(),
        "Stopped" => "Tailscale ist ausgeschaltet. Schalte es mit „tailscale up“ ein.".into(),
        s => format!("Tailscale ist nicht verbunden ({s})."),
    });
    v["ips"] = json!(ips);
    v
}

pub(crate) fn detect(sys: &dyn Sys) -> Value {
    for p in PROGRAMS {
        let r = sys.run(p, &["status", "--json"], Duration::from_secs(6));
        if r.missing {
            continue;
        }
        if r.stdout.trim_start().starts_with('{') {
            return parse(&r.stdout);
        }
        let e: String = r.stderr.trim().chars().take(200).collect();
        return off(if e.is_empty() { "Tailscale antwortet nicht." } else { &e });
    }
    json!({ "installed": false, "running": false, "ips": [] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::testing::MockSys;

    #[test]
    fn reads_all_states() {
        let s = MockSys::default();
        assert_eq!(detect(&s)["installed"], false);
        s.answer(
            "tailscale status",
            0,
            r#"{"BackendState":"Running","Self":{"TailscaleIPs":["100.1.2.3","fd7a::1"],"DNSName":"pc.tail1.ts.net."}}"#,
        );
        let v = detect(&s);
        assert_eq!(
            (v["running"].clone(), v["dnsName"].clone()),
            (json!(true), json!("pc.tail1.ts.net"))
        );
        s.answer("tailscale status", 0, r#"{"BackendState":"NeedsLogin"}"#);
        assert!(detect(&s)["error"].as_str().unwrap().contains("nicht angemeldet"));
        s.answer("tailscale status", 1, "");
        assert_eq!(detect(&s)["error"], "Tailscale antwortet nicht.");
    }
}
