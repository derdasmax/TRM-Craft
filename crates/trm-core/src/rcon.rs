//! RCON-Client (Minecraft Java): fragt die echten Spieler ab (`list`), auch bei Paper, Fabric und Forge zuverlässig.
//! Die Verbindung geht nur nach 127.0.0.1, das Passwort ist zufällig und gilt nur für einen Start.

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const TYPE_COMMAND: i32 = 2;
const TYPE_AUTH: i32 = 3;
const TYPE_AUTH_RESPONSE: i32 = 2;
const MAX_PACKET: usize = 4110;

#[derive(Debug, thiserror::Error)]
pub enum RconError {
    #[error("RCON: Verbindung fehlgeschlagen ({0})")]
    Io(#[from] std::io::Error),
    #[error("RCON: Zeitüberschreitung")]
    Timeout,
    #[error("RCON: Das Passwort wurde abgelehnt")]
    BadPassword,
    #[error("RCON: Ungültige Antwort des Servers")]
    Protocol,
}

pub fn encode(id: i32, kind: i32, body: &str) -> Vec<u8> {
    let len = (10 + body.len()) as i32;
    let mut b = Vec::with_capacity(14 + body.len());
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(&id.to_le_bytes());
    b.extend_from_slice(&kind.to_le_bytes());
    b.extend_from_slice(body.as_bytes());
    b.extend_from_slice(&[0, 0]);
    b
}

#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    pub id: i32,
    pub kind: i32,
    pub body: String,
}

/// Setzt Pakete aus beliebig zerstückelten Datenblöcken zusammen.
#[derive(Default)]
pub struct PacketReader {
    buf: Vec<u8>,
}

impl PacketReader {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Das nächste vollständige Paket, `Ok(None)` wenn noch Daten fehlen, `Err` bei Müll.
    pub fn next_packet(&mut self) -> Result<Option<Packet>, RconError> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let len = i32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]);
        if !(10..=MAX_PACKET as i32).contains(&len) {
            return Err(RconError::Protocol);
        }
        let total = 4 + len as usize;
        if self.buf.len() < total {
            return Ok(None);
        }
        let id = i32::from_le_bytes([self.buf[4], self.buf[5], self.buf[6], self.buf[7]]);
        let kind = i32::from_le_bytes([self.buf[8], self.buf[9], self.buf[10], self.buf[11]]);
        let body = String::from_utf8_lossy(&self.buf[12..total - 2]).into_owned();
        self.buf.drain(..total);
        Ok(Some(Packet { id, kind, body }))
    }
}

async fn read_packet(s: &mut TcpStream, r: &mut PacketReader) -> Result<Packet, RconError> {
    loop {
        if let Some(p) = r.next_packet()? {
            return Ok(p);
        }
        let mut chunk = [0u8; 2048];
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Err(RconError::Protocol);
        }
        r.push(&chunk[..n]);
    }
}

/// Verbindet, meldet sich an, führt genau einen Befehl aus und schließt wieder.
pub async fn command(port: u16, password: &str, cmd: &str, limit: Duration) -> Result<String, RconError> {
    timeout(limit, async {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await?;
        let mut r = PacketReader::default();
        s.write_all(&encode(1, TYPE_AUTH, password)).await?;
        // Manche Server senden vor der Antwort ein leeres Paket (Typ 0).
        loop {
            let p = read_packet(&mut s, &mut r).await?;
            if p.kind == TYPE_AUTH_RESPONSE {
                if p.id == -1 {
                    return Err(RconError::BadPassword);
                }
                break;
            }
        }
        s.write_all(&encode(2, TYPE_COMMAND, cmd)).await?;
        let p = read_packet(&mut s, &mut r).await?;
        let _ = s.shutdown().await;
        Ok(p.body)
    })
    .await
    .map_err(|_| RconError::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Ein winziger RCON-Server für die Tests; `fragment` schickt die Antwort byteweise.
    async fn serve(password: &'static str, fragment: bool) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut r = PacketReader::default();
                    loop {
                        let mut c = [0u8; 512];
                        let Ok(n) = s.read(&mut c).await else { return };
                        if n == 0 {
                            return;
                        }
                        r.push(&c[..n]);
                        while let Ok(Some(p)) = r.next_packet() {
                            let out = match p.kind {
                                TYPE_AUTH => encode(if p.body == password { p.id } else { -1 }, TYPE_AUTH_RESPONSE, ""),
                                _ => encode(
                                    p.id,
                                    0,
                                    &if p.body == "list" {
                                        "There are 1 of a max of 20 players online: Alice".to_string()
                                    } else {
                                        "Unknown command".to_string()
                                    },
                                ),
                            };
                            if fragment {
                                for b in out {
                                    let _ = s.write_all(&[b]).await;
                                }
                            } else {
                                let _ = s.write_all(&out).await;
                            }
                        }
                    }
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn list_over_rcon() {
        let port = serve("geheim", false).await;
        let r = command(port, "geheim", "list", Duration::from_secs(3)).await.unwrap();
        assert!(r.contains("Alice"));
    }

    #[tokio::test]
    async fn fragmented_replies_are_reassembled() {
        let port = serve("geheim", true).await;
        let r = command(port, "geheim", "list", Duration::from_secs(5)).await.unwrap();
        assert_eq!(r, "There are 1 of a max of 20 players online: Alice");
    }

    #[tokio::test]
    async fn wrong_password_and_dead_port() {
        let port = serve("geheim", false).await;
        assert!(matches!(
            command(port, "falsch", "list", Duration::from_secs(3)).await,
            Err(RconError::BadPassword)
        ));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead = l.local_addr().unwrap().port();
        drop(l);
        assert!(matches!(
            command(dead, "x", "list", Duration::from_millis(500)).await,
            Err(RconError::Io(_) | RconError::Timeout)
        ));
    }

    #[test]
    fn reader_rejects_garbage_and_waits_for_more() {
        let mut r = PacketReader::default();
        r.push(&[1, 0]);
        assert_eq!(r.next_packet().unwrap(), None);
        let mut g = PacketReader::default();
        g.push(&[255, 255, 255, 127, 0, 0, 0, 0]);
        assert!(g.next_packet().is_err());
        let mut ok = PacketReader::default();
        ok.push(&encode(7, 2, "hi"));
        assert_eq!(
            ok.next_packet().unwrap(),
            Some(Packet {
                id: 7,
                kind: 2,
                body: "hi".into()
            })
        );
    }
}
