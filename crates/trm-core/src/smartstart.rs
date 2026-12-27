//! Smart-Start: Solange ein Java-Server schläft, belegt dieser kleine Listener seinen Port.
//! Die Serverliste zeigt „schläft – verbinde dich zum Wecken“, ein Beitrittsversuch weckt den Server.

use crate::ping::{mc_string, packet, read_varint};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, Notify};
use tokio::time::{timeout, Duration};

pub struct SleepServer {
    stop: Arc<Notify>,
    done: Option<oneshot::Receiver<()>>,
    port: u16,
}

pub struct SleepOptions {
    pub host: String,
    pub port: u16,
    pub motd: String,
    pub kick_text: String,
    /// Wird bei einem Beitrittsversuch aufgerufen (höchstens einmal pro Verbindung).
    pub on_wake: Arc<dyn Fn() + Send + Sync>,
}

impl SleepServer {
    /// Belegt den Port. `port: 0` wählt einen freien (für Tests); der echte Port steht in `port()`.
    pub async fn listen(o: SleepOptions) -> std::io::Result<SleepServer> {
        let listener = TcpListener::bind((o.host.as_str(), o.port)).await?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(Notify::new());
        let (tx, rx) = oneshot::channel();
        let stop2 = stop.clone();
        let o = Arc::new(o);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop2.notified() => break,
                    r = listener.accept() => match r {
                        Ok((s, _)) => { let o = o.clone(); tokio::spawn(async move { let _ = timeout(Duration::from_secs(8), handle(s, &o)).await; }); }
                        Err(_) => break,
                    },
                }
            }
            drop(listener);
            let _ = tx.send(());
        });
        Ok(SleepServer {
            stop,
            done: Some(rx),
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Gibt den Port frei und wartet, bis er wirklich wieder zu ist.
    pub async fn close(mut self) {
        self.stop.notify_one();
        if let Some(d) = self.done.take() {
            let _ = d.await;
        }
    }
}

async fn handle(mut s: TcpStream, o: &SleepOptions) {
    let mut buf: Vec<u8> = Vec::new();
    let mut state = 0u8; // 0 Handshake, 1 Status, 2 Login
    loop {
        let mut chunk = [0u8; 1024];
        let Ok(n) = s.read(&mut chunk).await else { return };
        if n == 0 || buf.len() + n > 4096 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        while let Ok(Some((len, l1))) = read_varint(&buf) {
            let end = l1 + len as usize;
            if buf.len() < end {
                break;
            }
            let body: Vec<u8> = buf[l1..end].to_vec();
            buf.drain(..end);
            let Ok(Some((id, l2))) = read_varint(&body) else { return };
            let rest = &body[l2..];
            match (state, id) {
                (0, 0) => {
                    let Ok(Some((_, a))) = read_varint(rest) else { return };
                    let Ok(Some((sl, b))) = read_varint(&rest[a..]) else { return };
                    let next = a + b + sl as usize + 2;
                    state = match rest.get(next).copied() {
                        Some(1) => 1,
                        _ => 2,
                    };
                }
                (1, 0) => {
                    let json = serde_json::json!({"version":{"name":"TRM-Craft","protocol":-1},"players":{"max":0,"online":0},"description":{"text":o.motd}}).to_string();
                    if s.write_all(&packet(0, &mc_string(&json))).await.is_err() {
                        return;
                    }
                }
                (1, 1) => {
                    let _ = s.write_all(&packet(1, &rest[..rest.len().min(8)])).await;
                    let _ = s.shutdown().await;
                    return;
                }
                (2, 0) => {
                    let kick = serde_json::json!({"text": o.kick_text}).to_string();
                    let _ = s.write_all(&packet(0, &mc_string(&kick))).await;
                    let _ = s.shutdown().await;
                    (o.on_wake)();
                    return;
                }
                _ => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ping::{server_list_ping, write_varint};
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn start(woke: Arc<AtomicUsize>) -> SleepServer {
        let w = woke.clone();
        SleepServer::listen(SleepOptions {
            host: "127.0.0.1".into(),
            port: 0,
            motd: "schläft".into(),
            kick_text: "wacht auf".into(),
            on_wake: Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn status_ping_shows_sleeping_and_does_not_wake() {
        let woke = Arc::new(AtomicUsize::new(0));
        let s = start(woke.clone()).await;
        let r = server_list_ping("127.0.0.1", s.port(), Duration::from_secs(3)).await.unwrap();
        assert_eq!((r.online, r.version.as_deref()), (0, Some("TRM-Craft")));
        assert_eq!(woke.load(Ordering::SeqCst), 0);
        s.close().await;
    }

    #[tokio::test]
    async fn join_attempt_wakes_once_and_shows_the_hint() {
        let woke = Arc::new(AtomicUsize::new(0));
        let s = start(woke.clone()).await;
        let mut c = TcpStream::connect(("127.0.0.1", s.port())).await.unwrap();
        let mut hs = Vec::new();
        write_varint(767, &mut hs);
        hs.extend_from_slice(&mc_string("localhost"));
        hs.extend_from_slice(&s.port().to_be_bytes());
        write_varint(2, &mut hs);
        c.write_all(&packet(0, &hs)).await.unwrap();
        let mut login = mc_string("Max");
        login.extend_from_slice(&[0u8; 16]);
        c.write_all(&packet(0, &login)).await.unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).await.unwrap();
        assert!(String::from_utf8_lossy(&out).contains("wacht auf"));
        assert_eq!(woke.load(Ordering::SeqCst), 1);
        s.close().await;
    }

    #[tokio::test]
    async fn garbage_does_not_crash_and_port_is_free_after_close() {
        let woke = Arc::new(AtomicUsize::new(0));
        let s = start(woke.clone()).await;
        let port = s.port();
        let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        c.write_all(&[255, 255, 255, 255, 255, 255, 1, 2]).await.unwrap();
        let mut sink = Vec::new();
        let _ = c.read_to_end(&mut sink).await;
        assert_eq!(woke.load(Ordering::SeqCst), 0);
        s.close().await;
        let again = TcpListener::bind(("127.0.0.1", port)).await;
        assert!(again.is_ok(), "Port nach close() nicht frei");
    }
}
