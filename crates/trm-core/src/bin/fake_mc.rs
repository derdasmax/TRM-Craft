//! Ersatz für einen Minecraft-Server (nur für Tests): schreibt Logzeilen, versteht `stop`, `crash`, `join`, `leave`, `raw`
//! und antwortet auf RCON `list`. Läuft auf Windows und Linux gleich, damit dieselben Tests auf beiden Systemen möglich sind.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use trm_core::rcon::{encode, PacketReader};

fn stamp() -> &'static str {
    match std::env::var("FAKE_STYLE").as_deref() {
        Ok("fabric") => "[12:00:01] [Server thread/INFO] (Minecraft) ",
        Ok("vanilla") => "[12:00:01] [Server thread/INFO]: ",
        _ => "[12:00:01 INFO]: ",
    }
}

#[tokio::main]
async fn main() {
    let players: Arc<Mutex<BTreeSet<String>>> = Arc::new(Mutex::new(BTreeSet::new()));
    println!("{}Starting server", stamp());
    // RCON-Zugang wie ein echter Server aus `server.properties` im Arbeitsordner, sonst aus der Umgebung.
    let props = std::fs::read_to_string("server.properties").unwrap_or_default();
    let prop = |k: &str| props.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=').map(str::to_string));
    let port = std::env::var("FAKE_RCON_PORT").ok().or_else(|| prop("rcon.port"));
    let pw = std::env::var("FAKE_RCON_PASSWORD").ok().or_else(|| prop("rcon.password"));
    let mut stop_ms = 0;
    if let (Some(port), Some(pw)) = (port, pw) {
        let l = TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap_or(0))).await.unwrap();
        let players = players.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let (players, pw) = (players.clone(), pw.clone());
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
                            let out = if p.kind == 3 {
                                encode(if p.body == pw { p.id } else { -1 }, 2, "")
                            } else {
                                let list: Vec<String> = players.lock().unwrap().iter().cloned().collect();
                                encode(
                                    p.id,
                                    0,
                                    &format!("There are {} of a max of 20 players online: {}", list.len(), list.join(", ")),
                                )
                            };
                            let _ = s.write_all(&out).await;
                        }
                    }
                });
            }
        });
    }
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    println!("{}Done (0.5s)! For help, type \"help\"", stamp());
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(l)) = lines.next_line().await {
        let (cmd, rest) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
        match cmd {
            "stop" => {
                println!("{}Stopping the server", stamp());
                tokio::time::sleep(std::time::Duration::from_millis(stop_ms)).await;
                std::process::exit(0);
            }
            "crash" => std::process::exit(rest.parse().unwrap_or(1)),
            "join" => {
                players.lock().unwrap().insert(rest.to_string());
                println!("{}{rest} joined the game", stamp());
            }
            "leave" => {
                players.lock().unwrap().remove(rest);
                println!("{}{rest} left the game", stamp());
            }
            // Speichern dauert bei echten Servern Sekunden.
            "slowstop" => stop_ms = rest.parse().unwrap_or(0),
            // Spieler ändert sich, ohne dass etwas im Log steht (nur die RCON-Abfrage sieht es).
            "ghost" => {
                players.lock().unwrap().insert(rest.to_string());
            }
            "raw" => println!("{rest}"),
            _ => {}
        }
    }
}
