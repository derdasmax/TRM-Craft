use serde::Serialize;

/// Welche Linux-Familie läuft? WildOS wird gesondert erkannt, andere Debian-Systeme bekommen einen Hinweis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DistroKind {
    WildOs,
    DebianBased,
    OtherLinux,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Distro {
    pub kind: DistroKind,
    pub id: String,
    pub pretty_name: String,
    pub version_id: Option<String>,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
    let v = v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).unwrap_or(v);
    v.to_string()
}

/// Liest den Inhalt von `/etc/os-release`. Unbekannte oder kaputte Zeilen werden übersprungen.
pub fn parse_os_release(text: &str) -> Distro {
    let mut id = String::new();
    let mut like = String::new();
    let mut pretty = String::new();
    let mut version = None;
    let mut name = String::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = unquote(v);
        match k.trim() {
            "ID" => id = v.to_lowercase(),
            "ID_LIKE" => like = v.to_lowercase(),
            "PRETTY_NAME" => pretty = v,
            "NAME" => name = v,
            "VERSION_ID" => version = Some(v),
            _ => {}
        }
    }
    let hay = format!("{id} {name} {pretty}").to_lowercase();
    let kind = if id == "wildos" || hay.contains("wildos") || hay.contains("wild os") {
        DistroKind::WildOs
    } else if id == "debian" || like.split_whitespace().any(|x| x == "debian" || x == "ubuntu") || id == "ubuntu" {
        DistroKind::DebianBased
    } else {
        DistroKind::OtherLinux
    };
    if pretty.is_empty() {
        pretty = if name.is_empty() { "Linux".into() } else { name };
    }
    Distro {
        kind,
        id,
        pretty_name: pretty,
        version_id: version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_wildos() {
        let d = parse_os_release("PRETTY_NAME=\"WildOS 1.0\"\nNAME=\"WildOS\"\nID=wildos\nID_LIKE=debian\nVERSION_ID=\"1.0\"\n");
        assert_eq!(d.kind, DistroKind::WildOs);
        assert_eq!(d.version_id.as_deref(), Some("1.0"));
    }

    #[test]
    fn wildos_by_name_even_with_debian_id() {
        let d = parse_os_release("PRETTY_NAME=\"WildOS (Debian 13)\"\nID=debian\nVERSION_ID=\"13\"\n");
        assert_eq!(d.kind, DistroKind::WildOs);
    }

    #[test]
    fn debian_and_derivatives() {
        assert_eq!(parse_os_release("ID=debian\nVERSION_ID=\"13\"\n").kind, DistroKind::DebianBased);
        assert_eq!(
            parse_os_release("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n").kind,
            DistroKind::DebianBased
        );
    }

    #[test]
    fn other_systems_and_garbage() {
        assert_eq!(parse_os_release("ID=fedora\n").kind, DistroKind::OtherLinux);
        let d = parse_os_release("kaputt\n=\n\n#x");
        assert_eq!(d.kind, DistroKind::OtherLinux);
        assert_eq!(d.pretty_name, "Linux");
    }
}
