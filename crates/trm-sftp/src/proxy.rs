//! PROXY-Protokoll (v1 Text und v2 binär): Ein Tunnel-Programm auf diesem PC meldet damit die echte Adresse des Absenders.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const V2: [u8; 12] = *b"\r\n\r\n\0\r\nQUIT\n";
const V1: &[u8] = b"PROXY ";

#[derive(Debug, PartialEq, Eq)]
pub enum Header {
    /// Kein PROXY-Kopf: normale Verbindung.
    None,
    NeedMore,
    Found {
        ip: Option<IpAddr>,
        used: usize,
    },
}

pub fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

pub fn parse(b: &[u8]) -> Header {
    if b.starts_with(V1) {
        let Some(end) = b.windows(2).position(|w| w == b"\r\n") else {
            return if b.len() > 107 { Header::None } else { Header::NeedMore };
        };
        let line = String::from_utf8_lossy(&b[..end]);
        let mut p = line.split(' ').skip(1);
        let known = matches!(p.next(), Some("TCP4" | "TCP6"));
        return Header::Found {
            ip: p.next().filter(|_| known).and_then(|s| s.parse().ok()),
            used: end + 2,
        };
    }
    if b.starts_with(&V2) {
        let Some(h) = b.get(12..16) else { return Header::NeedMore };
        let used = 16 + usize::from(u16::from_be_bytes([h[2], h[3]]));
        let Some(body) = b.get(16..used) else { return Header::NeedMore };
        let ip = match (h[0] & 0x0f, h[1] >> 4) {
            (1, 1) if body.len() >= 12 => <[u8; 4]>::try_from(&body[..4]).ok().map(|a| Ipv4Addr::from(a).into()),
            (1, 2) if body.len() >= 36 => <[u8; 16]>::try_from(&body[..16]).ok().map(|a| Ipv6Addr::from(a).into()),
            _ => None,
        };
        return Header::Found { ip, used };
    }
    if V1.starts_with(b) || V2.starts_with(b) {
        return Header::NeedMore;
    }
    Header::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_versions() {
        let t = b"PROXY TCP4 203.0.113.7 10.0.0.1 5000 2022\r\nSSH-2.0-x";
        let want = Header::Found {
            ip: "203.0.113.7".parse().ok(),
            used: 43,
        };
        assert_eq!(parse(t), want);
        assert_eq!(parse(&t[..20]), Header::NeedMore);
        assert_eq!(parse(b"PROXY UNKNOWN\r\n"), Header::Found { ip: None, used: 15 });
        assert_eq!(parse(b"PRO"), Header::NeedMore);
        assert_eq!(parse(b"SSH-2.0-OpenSSH"), Header::None);
        assert_eq!(parse(&[b"PROXY ".as_slice(), &[b'x'; 200]].concat()), Header::None);
        let mut v2 = V2.to_vec();
        v2.extend([0x21, 0x11, 0, 12, 203, 0, 113, 8, 10, 0, 0, 1, 1, 1, 2, 2]);
        assert_eq!(
            parse(&v2),
            Header::Found {
                ip: "203.0.113.8".parse().ok(),
                used: 28
            }
        );
        assert_eq!(parse(&v2[..20]), Header::NeedMore);
        v2[12] = 0x20;
        assert_eq!(parse(&v2), Header::Found { ip: None, used: 28 }, "LOCAL trägt keine Adresse");
    }
}
