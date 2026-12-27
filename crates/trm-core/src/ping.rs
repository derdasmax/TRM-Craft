//! Server-List-Ping (Minecraft Java): fragt Spielerzahl und Namen ab, ohne Anmeldung und ohne RCON.

use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PingResult {
    pub online: u32,
    pub max: u32,
    pub sample: Vec<String>,
    pub version: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PingError {
    #[error("Ping fehlgeschlagen: {0}")]
    Io(#[from] std::io::Error),
    #[error("Ping: Zeitüberschreitung")]
    Timeout,
    #[error("Ping: Ungültige Antwort")]
    Protocol,
}

pub fn write_varint(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (n & 0x7f) as u8;
        n >>= 7;
        if n != 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

/// Liest einen VarInt; `None`, wenn die Daten noch nicht reichen; `Err` bei Überlänge.
pub fn read_varint(buf: &[u8]) -> Result<Option<(u32, usize)>, PingError> {
    let mut v = 0u32;
    for (i, b) in buf.iter().enumerate().take(5) {
        v |= u32::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(Some((v, i + 1)));
        }
    }
    if buf.len() >= 5 {
        return Err(PingError::Protocol);
    }
    Ok(None)
}

pub fn packet(id: u32, body: &[u8]) -> Vec<u8> {
    let mut inner = Vec::new();
    write_varint(id, &mut inner);
    inner.extend_from_slice(body);
    let mut out = Vec::new();
    write_varint(inner.len() as u32, &mut out);
    out.extend_from_slice(&inner);
    out
}

pub fn mc_string(s: &str) -> Vec<u8> {
    let mut o = Vec::new();
    write_varint(s.len() as u32, &mut o);
    o.extend_from_slice(s.as_bytes());
    o
}

/// Wertet die JSON-Antwort des Servers aus (auch ohne `sample`, z. B. bei Servern, die Namen verbergen).
pub fn parse_status(json: &str) -> Result<PingResult, PingError> {
    let v: Value = serde_json::from_str(json).map_err(|_| PingError::Protocol)?;
    let p = &v["players"];
    Ok(PingResult {
        online: p["online"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
        max: p["max"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
        sample: p["sample"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        version: v["version"]["name"].as_str().map(str::to_string),
    })
}

pub async fn server_list_ping(host: &str, port: u16, limit: Duration) -> Result<PingResult, PingError> {
    timeout(limit, async {
        let mut s = TcpStream::connect((host, port)).await?;
        let mut hs = Vec::new();
        write_varint(767, &mut hs);
        hs.extend_from_slice(&mc_string(host));
        hs.extend_from_slice(&port.to_be_bytes());
        write_varint(1, &mut hs);
        s.write_all(&packet(0, &hs)).await?;
        s.write_all(&packet(0, &[])).await?;
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let mut chunk = [0u8; 4096];
            let n = s.read(&mut chunk).await?;
            if n == 0 {
                return Err(PingError::Protocol);
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 1 << 20 {
                return Err(PingError::Protocol);
            }
            let Some((len, l1)) = read_varint(&buf)? else { continue };
            if buf.len() < l1 + len as usize {
                continue;
            }
            let body = &buf[l1..l1 + len as usize];
            let (id, l2) = read_varint(body)?.ok_or(PingError::Protocol)?;
            if id != 0 {
                return Err(PingError::Protocol);
            }
            let (slen, l3) = read_varint(&body[l2..])?.ok_or(PingError::Protocol)?;
            let start = l2 + l3;
            let json = body.get(start..start + slen as usize).ok_or(PingError::Protocol)?;
            return parse_status(&String::from_utf8_lossy(json));
        }
    })
    .await
    .map_err(|_| PingError::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_round_trip() {
        for n in [0u32, 1, 127, 128, 300, 25565, 2_097_151, u32::MAX >> 4] {
            let mut b = Vec::new();
            write_varint(n, &mut b);
            assert_eq!(read_varint(&b).unwrap(), Some((n, b.len())));
        }
        assert_eq!(read_varint(&[0x80]).unwrap(), None);
        assert!(read_varint(&[0x80, 0x80, 0x80, 0x80, 0x80]).is_err());
    }

    #[test]
    fn parses_status_json() {
        let r = parse_status(
            r#"{"version":{"name":"Paper 1.21.4"},"players":{"online":2,"max":20,"sample":[{"name":"Alice"},{"name":"Bob"}]}}"#,
        )
        .unwrap();
        assert_eq!((r.online, r.max, r.sample.len()), (2, 20, 2));
        assert_eq!(r.version.as_deref(), Some("Paper 1.21.4"));
        let n = parse_status(r#"{"players":{"online":3,"max":10}}"#).unwrap();
        assert_eq!((n.online, n.sample.len()), (3, 0));
        assert!(parse_status("kein json").is_err());
    }
}
