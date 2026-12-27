//! Firewall-Regeln als Befehlszeilen (ohne Shell, jedes Argument einzeln) für Windows und die gängigen Linux-Firewalls.
//! Ausgeführt werden sie später mit Administrator-Abfrage (UAC bzw. `pkexec`) und nach Bestätigung des Nutzers.

use crate::Os;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    fn as_str(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinuxFirewall {
    Ufw,
    Firewalld,
    Nftables,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
}

fn cmd(program: &str, args: &[&str]) -> Cmd {
    Cmd {
        program: program.into(),
        args: args.iter().map(|a| (*a).to_string()).collect(),
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FirewallError {
    #[error("Ungültiger Port: {0}")]
    BadPort(u32),
    #[error("Es ist keine unterstützte Firewall aktiv. Dann ist nichts freizugeben.")]
    NoFirewall,
}

/// Name der Regel: nur harmlose Zeichen, damit nichts in einen Befehl rutscht.
fn rule_name(app: &str, port: u16, proto: Proto) -> String {
    let clean: String = app
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(30)
        .collect();
    format!("{clean}-{port}-{}", proto.as_str())
}

/// Welche Linux-Firewall ist vorhanden? `available` sind die gefundenen Programme, `active` meldet, ob sie eingeschaltet ist.
pub fn pick_linux_firewall(available: &[&str], ufw_active: bool, firewalld_active: bool) -> LinuxFirewall {
    if available.contains(&"ufw") && ufw_active {
        LinuxFirewall::Ufw
    } else if available.contains(&"firewall-cmd") && firewalld_active {
        LinuxFirewall::Firewalld
    } else if available.contains(&"nft") {
        LinuxFirewall::Nftables
    } else {
        LinuxFirewall::None
    }
}

pub fn allow_port_windows(port: u16, proto: Proto, name: &str) -> Result<Vec<Cmd>, FirewallError> {
    if port < 1024 {
        return Err(FirewallError::BadPort(u32::from(port)));
    }
    let rn = rule_name(name, port, proto);
    Ok(vec![cmd(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={rn}"),
            "dir=in",
            "action=allow",
            &format!("protocol={}", proto.as_str()),
            &format!("localport={port}"),
            "profile=private",
        ],
    )])
}

pub fn allow_port_linux(fw: LinuxFirewall, port: u16, proto: Proto, name: &str) -> Result<Vec<Cmd>, FirewallError> {
    if port < 1024 {
        return Err(FirewallError::BadPort(u32::from(port)));
    }
    let p = format!("{port}/{}", proto.as_str());
    let rn = rule_name(name, port, proto);
    match fw {
        LinuxFirewall::Ufw => Ok(vec![cmd("ufw", &["allow", &p, "comment", &rn])]),
        LinuxFirewall::Firewalld => Ok(vec![
            cmd("firewall-cmd", &["--permanent", &format!("--add-port={p}")]),
            cmd("firewall-cmd", &["--reload"]),
        ]),
        // nftables: eigene Tabelle, die wir allein verwalten, damit fremde Regeln nie angefasst werden.
        LinuxFirewall::Nftables => Ok(vec![
            cmd("nft", &["add", "table", "inet", "trm_craft"]),
            cmd(
                "nft",
                &[
                    "add",
                    "chain",
                    "inet",
                    "trm_craft",
                    "input",
                    "{ type filter hook input priority 0 ; policy accept ; }",
                ],
            ),
            cmd(
                "nft",
                &[
                    "add",
                    "rule",
                    "inet",
                    "trm_craft",
                    "input",
                    proto.as_str(),
                    "dport",
                    &port.to_string(),
                    "accept",
                    "comment",
                    &format!("\"{rn}\""),
                ],
            ),
        ]),
        LinuxFirewall::None => Err(FirewallError::NoFirewall),
    }
}

pub fn allow_port(os: Os, fw: LinuxFirewall, port: u16, proto: Proto, name: &str) -> Result<Vec<Cmd>, FirewallError> {
    match os {
        Os::Windows => allow_port_windows(port, proto, name),
        Os::Linux => allow_port_linux(fw, port, proto, name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_rule_has_no_shell_and_private_profile() {
        let c = allow_port(Os::Windows, LinuxFirewall::None, 25565, Proto::Tcp, "TRM Craft; calc").unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].program, "netsh");
        assert!(c[0].args.contains(&"localport=25565".to_string()) && c[0].args.contains(&"profile=private".to_string()));
        // Kein Leerzeichen/Semikolon im Namen:
        let name = c[0].args.iter().find(|a| a.starts_with("name=")).unwrap();
        assert!(!name.contains(' ') && !name.contains(';'), "{name}");
    }

    #[test]
    fn linux_variants() {
        assert_eq!(
            allow_port_linux(LinuxFirewall::Ufw, 19132, Proto::Udp, "Bedrock").unwrap()[0].args[..2],
            ["allow".to_string(), "19132/udp".to_string()]
        );
        let f = allow_port_linux(LinuxFirewall::Firewalld, 25565, Proto::Tcp, "x").unwrap();
        assert_eq!(f.len(), 2);
        assert!(f[0].args.contains(&"--add-port=25565/tcp".to_string()));
        let n = allow_port_linux(LinuxFirewall::Nftables, 25565, Proto::Tcp, "x").unwrap();
        assert!(n.iter().all(|c| c.program == "nft") && n[2].args.contains(&"25565".to_string()));
        assert_eq!(
            allow_port_linux(LinuxFirewall::None, 25565, Proto::Tcp, "x"),
            Err(FirewallError::NoFirewall)
        );
    }

    #[test]
    fn privileged_ports_are_refused() {
        assert_eq!(allow_port_windows(80, Proto::Tcp, "x"), Err(FirewallError::BadPort(80)));
        assert_eq!(
            allow_port_linux(LinuxFirewall::Ufw, 22, Proto::Tcp, "x"),
            Err(FirewallError::BadPort(22))
        );
    }

    #[test]
    fn picks_the_active_firewall() {
        assert_eq!(pick_linux_firewall(&["ufw", "nft"], true, false), LinuxFirewall::Ufw);
        assert_eq!(pick_linux_firewall(&["ufw", "firewall-cmd"], false, true), LinuxFirewall::Firewalld);
        assert_eq!(pick_linux_firewall(&["nft"], false, false), LinuxFirewall::Nftables);
        assert_eq!(pick_linux_firewall(&[], false, false), LinuxFirewall::None);
    }
}
