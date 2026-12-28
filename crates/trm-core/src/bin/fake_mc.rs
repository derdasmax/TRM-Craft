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

/// Als Bedrock-Server gestartet? Der nutzt UDP und andere Befehle.
fn bedrock() -> bool {
    std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains("bedrock_server"))
}

#[tokio::main]
pub async fn main() {
    let players: Arc<Mutex<BTreeSet<String>>> = Arc::new(Mutex::new(BTreeSet::new()));
    println!("{}Starting server", stamp());
    // RCON-Zugang wie ein echter Server aus `server.properties` im Arbeitsordner, sonst aus der Umgebung.
    let props = std::fs::read_to_string("server.properties").unwrap_or_default();
    let prop = |k: &str| props.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=').map(str::to_string));
    let port = std::env::var("FAKE_RCON_PORT").ok().or_else(|| prop("rcon.port"));
    let pw = std::env::var("FAKE_RCON_PASSWORD").ok().or_else(|| prop("rcon.password"));
    let mut stop_ms = 0;
    // Der Spiel-Port wird wie bei einem echten Server belegt; ein zweiter Lauscher auf dem Port fällt so im Test auf.
    let _game = match prop("server-port").and_then(|p| p.parse::<u16>().ok()) {
        Some(p) if !bedrock() => match TcpListener::bind(("0.0.0.0", p)).await {
            Ok(l) => Some(l),
            Err(_) => {
                println!("{}**** FAILED TO BIND TO PORT!", stamp());
                std::process::exit(1);
            }
        },
        _ => None,
    };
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
                            } else if p.body == "stop" {
                                std::process::exit(0);
                            } else if p.body == "tps" {
                                encode(p.id, 0, "§6TPS from last 1m, 5m, 15m: §a*20.0§r, §a19.9, §a19.8")
                            } else if let Some(q) = p.body.strip_prefix("data get entity ") {
                                let name = q.split(' ').next().unwrap_or("");
                                let v = if q.ends_with("Pos") {
                                    "[12.5d, 64.0d, -3.25d]"
                                } else {
                                    "\"minecraft:the_nether\""
                                };
                                encode(p.id, 0, &format!("{name} has the following entity data: {v}"))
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
    println!(">\r \r{}Done (0.5s)! For help, type \"help\"", stamp());
    let stop_word = std::env::var("FAKE_STOP_WORD").unwrap_or_else(|_| "stop".into());
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(l)) = lines.next_line().await {
        let (cmd, rest) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
        match cmd {
            // Proxys (an ihrer Datei zu erkennen) beendet `end`.
            _ if cmd == stop_word || cmd == "end" && std::path::Path::new("config.yml").exists() => {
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
            "save-all" => println!("{}Saved the game", stamp()),
            "save-off" | "save-on" => println!("{}Speichern: {cmd}", stamp()),
            "save" if rest == "query" => println!("Data saved. Files are now ready to be copied."),
            "say" => println!("{}[Server] {rest}", stamp()),
            "raw" => println!("{rest}"),
            _ => {}
        }
    }
}
