//! Ersatz für `java` (nur für Tests): ahmt die Installationsprogramme von Forge, NeoForge, Quilt und Spigot nach und
//! verhält sich sonst wie ein Minecraft-Server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../trm-core/src/bin/fake_mc.rs"]
mod mc;

use std::fs;
use std::path::Path;

fn put(p: impl AsRef<Path>, text: &str) {
    fs::create_dir_all(p.as_ref().parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let has = |x: &str| a.iter().any(|v| v == x);
    // Ersatz für die Agenten von playit und Cloudflare.
    if has("--agent") {
        println!("\u{1b}[32mVisit https://playit.gg/claim/abc123\u{1b}[0m");
        println!("Token {}", std::env::var("TUNNEL_TOKEN").unwrap_or_default());
        while !Path::new("weiter").exists() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        println!("Registered tunnel connection, agent connected");
        while !Path::new("ende").exists() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = fs::remove_file("ende");
        std::process::exit(3);
    }
    if has("--installServer") {
        // Der Inhalt der nachgeahmten Installer-Datei nennt den Ordner, in den das echte Programm installiert.
        let target = fs::read_to_string(&a[1]).unwrap();
        println!("Installing {target}");
        if target == "KAPUTT" {
            eprintln!("Es ging etwas schief");
            std::process::exit(1);
        }
        for os in ["win", "unix"] {
            put(format!("libraries/{target}/{os}_args.txt"), "-cp x");
        }
        return;
    }
    if has("install") && has("server") {
        assert!(has("--download-server") && has("--install-dir=."));
        put("./quilt-server-launch.jar", "quilt");
        put("./server.jar", "mc");
        return;
    }
    if let Some(i) = a.iter().position(|x| x == "--rev") {
        println!("Compiling Spigot");
        put(format!("../spigot-{}.jar", a[i + 1]), "spigot");
        return;
    }
    // Ein Server mit einer Mod, die ihn beim Start abstürzen lässt.
    if Path::new("mods/kaputt.jar").exists() {
        println!("[12:00:01] [main/ERROR]: Failed to start the minecraft server");
        std::process::exit(1);
    }
    mc::main();
}
