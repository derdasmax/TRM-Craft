//! Was das Betriebssystem beantwortet: Programme ausführen, Netzwerkadressen, Router, Firewall. In Tests durch eine Attrappe ersetzbar.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use trm_platform::firewall::{ufw_enabled, Firewall};
use trm_platform::{output_within, quiet_command};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    /// Das Programm gibt es nicht.
    pub missing: bool,
}

pub trait Sys: Send + Sync {
    fn run(&self, program: &str, args: &[&str], limit: Duration) -> Run;
    /// Eigene IPv4-Adressen, Adressen im Heimnetz zuerst.
    fn local_ips(&self) -> Vec<Ipv4Addr>;
    /// Adresse der Gerätebeschreibung des Routers (UPnP), falls einer antwortet.
    fn gateway(&self) -> Option<String>;
    fn firewall(&self) -> Firewall;
    /// Nur für Tests: anderes Programm statt playit bzw. cloudflared.
    fn stand_in(&self, _tool: &str) -> Option<(PathBuf, Vec<String>)> {
        None
    }
}

pub fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

pub struct RealSys;

impl Sys for RealSys {
    fn run(&self, program: &str, args: &[&str], limit: Duration) -> Run {
        let mut c = quiet_command(program);
        c.args(args);
        match output_within(c, limit) {
            Ok(o) => Run {
                code: o.status.code().unwrap_or(1),
                stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
                missing: false,
            },
            Err(e) => Run {
                code: 1,
                stderr: e.to_string(),
                missing: e.kind() == std::io::ErrorKind::NotFound,
                ..Run::default()
            },
        }
    }

    fn local_ips(&self) -> Vec<Ipv4Addr> {
        let mut v: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .iter()
            .filter(|i| !i.is_loopback())
            .filter_map(|i| match i.ip() {
                IpAddr::V4(a) => Some(a),
                IpAddr::V6(_) => None,
            })
            .collect();
        v.sort_by_key(|a| !is_lan(*a));
        v
    }

    fn gateway(&self) -> Option<String> {
        discover(Duration::from_secs(3))
    }

    fn firewall(&self) -> Firewall {
        if trm_platform::WINDOWS {
            return Firewall::Windows;
        }
        let ok = |p: &str, a: &[&str]| self.run(p, a, Duration::from_secs(5)).code == 0;
        if ufw_enabled(&std::fs::read_to_string("/etc/ufw/ufw.conf").unwrap_or_default()) {
            Firewall::Ufw
        } else if ok("firewall-cmd", &["--state"]) {
            Firewall::Firewalld
        } else if ok("systemctl", &["is-active", "--quiet", "nftables"]) {
            Firewall::Nftables
        } else {
            Firewall::None
        }
    }
}

/// Sucht den Router per SSDP. Es zählt nur eine Antwort, deren Adresse im Heimnetz liegt.
fn discover(limit: Duration) -> Option<String> {
    let s = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    for v in [1, 2] {
        let q = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: urn:schemas-upnp-org:device:InternetGatewayDevice:{v}\r\n\r\n");
        s.send_to(q.as_bytes(), ("239.255.255.250", 1900)).ok()?;
    }
    let (end, mut buf) = (Instant::now() + limit, [0u8; 4096]);
    loop {
        let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        s.set_read_timeout(Some(left)).ok()?;
        let n = s.recv(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        let found = text
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("location"));
        if let Some((_, u)) = found.filter(|(_, u)| crate::http::lan_url(u.trim())) {
            return Some(u.trim().to_string());
        }
    }
}

/// Attrappe für Tests (auch aus Integrationstests nutzbar).
pub mod testing {
    use super::*;
    use std::sync::Mutex;

    pub struct MockSys {
        /// Antworten: Beginnt die Befehlszeile mit dem Text, gilt der Eintrag. Der letzte passende gewinnt.
        pub answers: Mutex<Vec<(String, Run)>>,
        pub log: Mutex<Vec<String>>,
        pub gateway: Option<String>,
        pub firewall: Firewall,
        pub stand_ins: Mutex<Vec<(String, PathBuf, Vec<String>)>>,
    }
    impl Default for MockSys {
        fn default() -> Self {
            MockSys {
                answers: Mutex::default(),
                log: Mutex::default(),
                gateway: None,
                firewall: Firewall::None,
                stand_ins: Mutex::default(),
            }
        }
    }
    impl MockSys {
        pub fn answer(&self, line: &str, code: i32, stdout: &str) {
            let r = Run {
                code,
                stdout: stdout.into(),
                ..Run::default()
            };
            crate::servers::lock(&self.answers).push((line.into(), r));
        }
    }
    impl Sys for MockSys {
        fn run(&self, program: &str, args: &[&str], _: Duration) -> Run {
            let line = format!("{program} {}", args.join(" "));
            crate::servers::lock(&self.log).push(line.clone());
            let a = crate::servers::lock(&self.answers);
            a.iter().rev().find(|(k, _)| line.starts_with(k.as_str())).map_or_else(
                || Run {
                    code: 1,
                    missing: true,
                    ..Run::default()
                },
                |(_, r)| r.clone(),
            )
        }
        fn local_ips(&self) -> Vec<Ipv4Addr> {
            vec![Ipv4Addr::new(192, 168, 1, 20)]
        }
        fn gateway(&self) -> Option<String> {
            self.gateway.clone()
        }
        fn firewall(&self) -> Firewall {
            self.firewall
        }
        fn stand_in(&self, tool: &str) -> Option<(PathBuf, Vec<String>)> {
            let l = crate::servers::lock(&self.stand_ins);
            l.iter().find(|s| s.0 == tool).map(|s| (s.1.clone(), s.2.clone()))
        }
    }
}
