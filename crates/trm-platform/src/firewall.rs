//! Firewall-Regeln als Befehlszeilen für Windows und die gängigen Linux-Firewalls.
//! Alle Teile sind vorher geprüft; ausgeführt werden sie mit Administrator-Abfrage (UAC bzw. `pkexec`), je Klick höchstens eine.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    pub const fn upper(self) -> &'static str {
        match self {
            Proto::Tcp => "TCP",
            Proto::Udp => "UDP",
        }
    }
    const fn lower(self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Firewall {
    Windows,
    Ufw,
    Firewalld,
    /// Eigene nftables-Regeln: Dort kann eine Freigabe in unserer Tabelle eine fremde Sperre nicht aufheben.
    Nftables,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
}

fn cmd<S: Into<String>>(program: &str, args: impl IntoIterator<Item = S>) -> Cmd {
    Cmd {
        program: program.into(),
        args: args.into_iter().map(Into::into).collect(),
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FirewallError {
    #[error("Ungültiger Port: {0}")]
    BadPort(u16),
    #[error("Auf diesem System ist keine Firewall aktiv. Es gibt nichts freizugeben.")]
    NoFirewall,
    #[error("Dieses System nutzt eigene nftables-Regeln. Die ändert TRM-Craft nicht. Erlaube dort: {0}")]
    Manual(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub port: u16,
    pub proto: Proto,
}

impl Rule {
    /// Name wie in der bisherigen Version, damit schon angelegte Regeln erkannt werden. Nur harmlose Zeichen.
    pub fn new(server: &str, proto: Proto, port: u16) -> Rule {
        let id: String = server
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(50)
            .collect();
        Rule {
            name: format!("TRM-Craft_{id}_{}_{port}", proto.upper()),
            port,
            proto,
        }
    }
    fn spec(&self) -> String {
        format!("{}/{}", self.port, self.proto.lower())
    }
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Verpackt einen Aufruf für die Administrator-Abfrage von Windows.
pub fn elevate_windows(program: &str, args: &[&str]) -> Cmd {
    let list: Vec<String> = args.iter().map(|a| ps_quote(a)).collect();
    let script = format!(
        "$p = Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -Wait -WindowStyle Hidden -PassThru -ErrorAction Stop; exit $p.ExitCode",
        ps_quote(program),
        list.join(",")
    );
    cmd("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script.as_str()])
}

/// Verpackt einen Aufruf für die Passwort-Abfrage von Linux (Polkit). Das Programm muss mit vollem Pfad oder aus dem Systempfad kommen.
pub fn elevate_linux(program: &str, args: &[&str]) -> Cmd {
    cmd("pkexec", std::iter::once(program).chain(args.iter().copied()))
}

/// Ein Aufruf mit Administratorrechten, der alle Regeln anlegt (`add`) oder entfernt.
pub fn change(fw: Firewall, rules: &[Rule], add: bool) -> Result<Cmd, FirewallError> {
    if let Some(r) = rules.iter().find(|r| r.port < 1024) {
        return Err(FirewallError::BadPort(r.port));
    }
    let specs: Vec<String> = rules.iter().map(Rule::spec).collect();
    let sh = |script: &str| {
        let mut a = vec!["-c", script, "trm-craft"];
        a.extend(specs.iter().map(String::as_str));
        elevate_linux("/bin/sh", &a)
    };
    Ok(match fw {
        Firewall::Windows => {
            let one = |r: &Rule| {
                if add {
                    format!(
                        "netsh advfirewall firewall add rule name={} dir=in action=allow protocol={} localport={} profile=private,public",
                        r.name,
                        r.proto.upper(),
                        r.port
                    )
                } else {
                    format!("netsh advfirewall firewall delete rule name={}", r.name)
                }
            };
            let line = rules.iter().map(one).collect::<Vec<_>>().join(" & ");
            elevate_windows("cmd.exe", &["/c", &line])
        }
        Firewall::Ufw if add => sh("for p in \"$@\"; do ufw allow \"$p\" comment TRM-Craft || exit 1; done"),
        Firewall::Ufw => sh("for p in \"$@\"; do ufw delete allow \"$p\" || exit 1; done"),
        Firewall::Firewalld if add => {
            sh("for p in \"$@\"; do firewall-cmd --permanent --add-port=\"$p\" || exit 1; done; firewall-cmd --reload")
        }
        Firewall::Firewalld => {
            sh("for p in \"$@\"; do firewall-cmd --permanent --remove-port=\"$p\" || exit 1; done; firewall-cmd --reload")
        }
        Firewall::Nftables => return Err(FirewallError::Manual(specs.join(", "))),
        Firewall::None => return Err(FirewallError::NoFirewall),
    })
}

/// Fragt eine Regel ohne Administratorrechte ab (Rückgabewert 0 = vorhanden). ufw verrät seine Regeln nur root.
pub fn query(fw: Firewall, r: &Rule) -> Option<Cmd> {
    match fw {
        Firewall::Windows => {
            let name = format!("name={}", r.name);
            Some(cmd("netsh", ["advfirewall", "firewall", "show", "rule", name.as_str()]))
        }
        Firewall::Firewalld => Some(cmd("firewall-cmd", [format!("--query-port={}", r.spec())])),
        _ => None,
    }
}

/// Steht in `/etc/ufw/ufw.conf`, ob ufw eingeschaltet ist (für alle lesbar).
pub fn ufw_enabled(conf: &str) -> bool {
    conf.lines().any(|l| l.trim().eq_ignore_ascii_case("enabled=yes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<Rule> {
        vec![Rule::new("a1; calc", Proto::Tcp, 25565), Rule::new("a1", Proto::Udp, 19132)]
    }

    #[test]
    fn windows_asks_once_for_all_rules() {
        let c = change(Firewall::Windows, &rules(), true).unwrap();
        assert_eq!(c.program, "powershell.exe");
        let s = &c.args[3];
        assert!(s.contains("-Verb RunAs") && s.contains("localport=25565") && s.contains("localport=19132"));
        assert!(s.contains("name=TRM-Craft_a1calc_TCP_25565"), "{s}");
        let d = change(Firewall::Windows, &rules(), false).unwrap();
        assert!(d.args[3].contains("delete rule name=TRM-Craft_a1_UDP_19132"));
    }

    #[test]
    fn linux_variants() {
        let c = change(Firewall::Ufw, &rules(), true).unwrap();
        assert_eq!((c.program.as_str(), c.args[0].as_str()), ("pkexec", "/bin/sh"));
        // Die Ports sind Argumente, sie stehen nie im Skript.
        assert_eq!(c.args[4..], ["25565/tcp".to_string(), "19132/udp".into()]);
        assert!(!c.args[2].contains("25565"));
        assert!(change(Firewall::Firewalld, &rules(), false).unwrap().args[2].contains("--remove-port"));
        assert_eq!(change(Firewall::None, &rules(), true), Err(FirewallError::NoFirewall));
        let m = change(Firewall::Nftables, &rules(), true).unwrap_err().to_string();
        assert!(m.contains("25565/tcp, 19132/udp"));
        assert_eq!(query(Firewall::Firewalld, &rules()[1]).unwrap().args, ["--query-port=19132/udp"]);
        assert_eq!(query(Firewall::Ufw, &rules()[1]), None);
    }

    #[test]
    fn privileged_ports_are_refused() {
        let r = [Rule::new("a", Proto::Tcp, 80)];
        assert_eq!(change(Firewall::Windows, &r, true), Err(FirewallError::BadPort(80)));
    }

    #[test]
    fn powershell_quotes_are_doubled() {
        assert!(elevate_windows("C:\\it's\\x.exe", &["a"]).args[3].contains("'C:\\it''s\\x.exe'"));
    }

    #[test]
    fn reads_the_ufw_switch() {
        assert!(ufw_enabled("# /etc/ufw/ufw.conf\nENABLED=yes\nLOGLEVEL=low\n"));
        assert!(!ufw_enabled("ENABLED=no\n#ENABLED=yes\n"));
    }
}
