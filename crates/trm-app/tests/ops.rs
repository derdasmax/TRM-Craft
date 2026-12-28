//! Alle Server-Arten und die Arbeit an vorhandenen Servern: Update, Klonen, Import, Dateien, Welten, Backups, Smart-Start.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use base64::Engine;
use common::*;
use md5::Md5;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use trm_app::http::testing::MockHttp;
use trm_remote::protocol::ErrorCode;

const BEDROCK: &str = if trm_platform::WINDOWS {
    "bedrock_server.exe"
} else {
    "bedrock_server"
};

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn paper(m: &mut MockHttp, build: u32, jar: &[u8]) {
    let url = format!("https://fill-data.papermc.io/{build}");
    m.texts.insert(
        "https://fill.papermc.io/v3/projects/paper/versions/1.21.4/builds".into(),
        json!([{"id":build,"channel":"STABLE","downloads":{"server:default":{"name":"paper.jar","url":url,"checksums":{"sha256":hex::encode(Sha256::digest(jar))}}}}]).to_string(),
    );
    m.files.insert(url, jar.to_vec());
}

/// Attrappen aller Anbieter, mit denselben Adressen wie im echten Netz.
fn all() -> MockHttp {
    let mut m = http(true);
    paper(&mut m, 9, b"PAPER-9");
    let mut t = |u: &str, v: &str| {
        m.texts.insert(u.into(), v.into());
    };
    t(
        "https://api.purpurmc.org/v2/purpur/1.21.4",
        r#"{"builds":{"latest":"2400","all":["2400"]}}"#,
    );
    let md = hex::encode(Md5::digest(b"PURPUR"));
    t(
        "https://api.purpurmc.org/v2/purpur/1.21.4/2400",
        &format!(r#"{{"result":"SUCCESS","md5":"{md}"}}"#),
    );
    t(
        "https://meta.fabricmc.net/v2/versions/loader",
        r#"[{"version":"0.16.9","stable":true}]"#,
    );
    t(
        "https://meta.fabricmc.net/v2/versions/installer",
        r#"[{"version":"1.0.1","stable":true}]"#,
    );
    t("https://meta.quiltmc.org/v3/versions/installer", r#"[{"version":"0.12.1"}]"#);
    t(
        "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
        r#"{"promos":{"1.21.4-latest":"54.0.6","1.8.9-latest":"11.15"}}"#,
    );
    t(
        "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
        r#"{"versions":["21.4.50"]}"#,
    );
    t(
        "https://net-secondary.web.minecraft-services.net/api/v1.0/download/links",
        r#"{"result":{"links":[{"downloadType":"serverBedrockLinux","downloadUrl":"https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.21.50.7.zip"},{"downloadType":"serverBedrockWindows","downloadUrl":"https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.21.50.7.zip"}]}}"#,
    );
    for (p, b) in [("geyser", b"GEYSER" as &[u8]), ("floodgate", b"FLOOD")] {
        let base = format!("https://download.geysermc.org/v2/projects/{p}/versions/latest/builds/latest");
        let sum = hex::encode(Sha256::digest(b));
        t(
            &base,
            &format!(r#"{{"downloads":{{"spigot":{{"name":"x.jar","sha256":"{sum}"}}}}}}"#),
        );
        m.files.insert(format!("{base}/downloads/spigot"), b.to_vec());
    }
    t(
        "https://update.pmmp.io/api?channel=stable",
        r#"{"php_version":"8.2","base_version":"5.21.0","mcpe_version":"1.21.40"}"#,
    );
    let phar = hex::encode(Sha256::digest(b"PHAR"));
    t(
        "https://api.github.com/repos/pmmp/PocketMine-MP/releases/tags/5.21.0",
        &format!(
            r#"{{"assets":[{{"name":"PocketMine-MP.phar","digest":"sha256:{phar}","browser_download_url":"https://github.com/p.phar"}}]}}"#
        ),
    );
    m.files.insert("https://github.com/p.phar".into(), b"PHAR".to_vec());
    let fake = fs::read(env!("CARGO_BIN_EXE_fake-java")).unwrap();
    let bedrock = zip_of(&[
        (BEDROCK, &fake),
        ("server.properties", b"server-name=x\nlevel-name=Bedrock level\n"),
    ]);
    for (u, b) in [
        ("https://api.purpurmc.org/v2/purpur/1.21.4/2400/download", b"PURPUR".to_vec()),
        (
            "https://meta.fabricmc.net/v2/versions/loader/1.21.4/0.16.9/1.0.1/server/jar",
            b"FABRIC".to_vec(),
        ),
        (
            "https://maven.quiltmc.org/repository/release/org/quiltmc/quilt-installer/0.12.1/quilt-installer-0.12.1.jar",
            b"Q".to_vec(),
        ),
        (
            "https://maven.minecraftforge.net/net/minecraftforge/forge/1.21.4-54.0.6/forge-1.21.4-54.0.6-installer.jar",
            b"net/minecraftforge/forge/1.21.4-54.0.6".to_vec(),
        ),
        (
            "https://maven.minecraftforge.net/net/minecraftforge/forge/1.8.9-11.15/forge-1.8.9-11.15-installer.jar",
            b"KAPUTT".to_vec(),
        ),
        (
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.4.50/neoforge-21.4.50-installer.jar",
            b"net/neoforged/neoforge/21.4.50".to_vec(),
        ),
        (
            "https://hub.spigotmc.org/jenkins/job/BuildTools/lastSuccessfulBuild/artifact/target/BuildTools.jar",
            b"BT".to_vec(),
        ),
        (
            "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/artifact/bootstrap/target/BungeeCord.jar",
            b"BUNGEE".to_vec(),
        ),
        (
            "https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.21.50.7.zip",
            bedrock,
        ),
    ] {
        m.files.insert(u.into(), b);
    }
    m
}

fn input(name: &str, loader: &str, version: &str) -> Value {
    json!({"token":"t","input":{"name":name,"loader":loader,"mcVersion":version,"ramMb":1024,"acceptEula":true}})
}
fn call(e: &Env, c: &str, a: Value) -> Value {
    e.app.handle(c, a).unwrap_or_else(|x| panic!("{c}: {}", x.error))
}
fn fails(e: &Env, c: &str, a: Value) -> trm_remote::protocol::ApiError {
    e.app.handle(c, a).expect_err(c)
}
fn make(e: &Env, loader: &str) -> (String, PathBuf) {
    let r = call(e, "servers.create", input(loader, loader, "1.21.4"));
    let id = r["id"].as_str().unwrap().to_string();
    let dir = e.app.dirs.servers().join(&id);
    (id, dir)
}
fn run_and_stop(e: &Env, id: &str) {
    call(e, "servers.start", json!(id));
    assert!(
        wait_status(e, id, "running"),
        "{id} startet nicht: {}",
        call(e, "servers.logs", json!(id))
    );
    call(e, "servers.stop", json!(id));
    assert!(wait_status(e, id, "stopped"), "{id} stoppt nicht");
}
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < end, "Zeit abgelaufen: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn every_loader_installs_and_starts() {
    let e = env(all());
    for (loader, launch, ext) in [
        ("paper", "server.jar", Some("plugins")),
        ("purpur", "server.jar", Some("plugins")),
        ("spigot", "server.jar", Some("plugins")),
        ("fabric", "server.jar", Some("mods")),
        ("quilt", "quilt-server-launch.jar", Some("mods")),
        (
            "forge",
            "libraries/net/minecraftforge/forge/1.21.4-54.0.6/{platform}_args.txt",
            Some("mods"),
        ),
        (
            "neoforge",
            "libraries/net/neoforged/neoforge/21.4.50/{platform}_args.txt",
            Some("mods"),
        ),
        ("bedrock", BEDROCK, None),
        ("pocketmine", "PocketMine-MP.phar", Some("plugins")),
    ] {
        let (id, dir) = make(&e, loader);
        let l = call(&e, "servers.list", Value::Null);
        let r = l.as_array().unwrap().iter().find(|s| s["id"] == json!(id)).unwrap();
        let start = [&r["launch"]["jar"], &r["launch"]["argsFile"], &r["launch"]["exe"]];
        assert!(start.iter().any(|x| **x == json!(launch)), "{loader}: {}", r["launch"]);
        if let Some(x) = ext {
            assert!(dir.join(x).is_dir(), "{loader}");
        }
        for rest in ["quilt-installer.jar", "forge-installer.jar", ".buildtools", "bedrock-server.zip"] {
            assert!(!dir.join(rest).exists(), "{loader}: {rest} blieb liegen");
        }
        assert_eq!(dir.join("eula.txt").exists(), !["bedrock", "pocketmine"].contains(&loader));
        run_and_stop(&e, &id);
    }
    // Proxys brauchen weder EULA noch server.properties und bekommen ihren Port von TRM-Craft, auch zwei davon.
    let (one, dir) = make(&e, "bungeecord");
    assert!(!dir.join("eula.txt").exists() && !dir.join("server.properties").exists());
    let two = call(&e, "servers.create", input("Zweiter", "bungeecord", "latest"));
    let port = two["port"].as_u64().unwrap();
    let id = two["id"].as_str().unwrap().to_string();
    let conf = e.app.dirs.servers().join(&id).join("config.yml");
    run_and_stop(&e, &id);
    assert!(port != 25577 && fs::read_to_string(&conf).unwrap().contains(&format!("0.0.0.0:{port}")));
    call(&e, "servers.update", json!({"id": id, "patch": {"port": port + 40}}));
    run_and_stop(&e, &id);
    assert!(fs::read_to_string(&conf).unwrap().contains(&format!("0.0.0.0:{}", port + 40)));
    call(&e, "servers.delete", json!(one));
    // Ein fehlgeschlagener Installer lässt nichts zurück und nennt den Grund.
    let before = fs::read_dir(e.app.dirs.servers()).unwrap().count();
    let x = fails(&e, "servers.create", input("K", "forge", "1.8.9"));
    assert!(x.error.contains("schief"), "{}", x.error);
    assert_eq!(fs::read_dir(e.app.dirs.servers()).unwrap().count(), before);
}

#[test]
fn crossplay_and_world_import() {
    let e = env(all());
    let zip = e.dir.path().join("welt.zip");
    fs::write(
        &zip,
        zip_of(&[("Meine Welt/level.dat", b"x"), ("Meine Welt/region/r.0.0.mca", b"y")]),
    )
    .unwrap();
    let mut i = input("Cross", "paper", "1.21.4");
    i["input"]["crossplay"] = json!(true);
    i["input"]["worldZip"] = json!(zip);
    let r = call(&e, "servers.create", i);
    let dir = e.app.dirs.servers().join(r["id"].as_str().unwrap());
    let b = r["bedrockPort"].as_u64().unwrap();
    assert!(b >= 19132);
    assert_eq!(fs::read(dir.join("plugins/Geyser-Spigot.jar")).unwrap(), b"GEYSER");
    assert!(fs::read_to_string(dir.join("plugins/Geyser-Spigot/config.yml"))
        .unwrap()
        .contains(&format!("port: {b}")));
    assert!(dir.join("world/region/r.0.0.mca").exists());
    // Der Klon bekommt eigene Ports, auch in der Geyser-Konfiguration.
    let c = call(&e, "servers.clone", json!({"id":r["id"],"name":"Kopie"}));
    assert_ne!(c["bedrockPort"], r["bedrockPort"]);
    assert_ne!(c["port"], r["port"]);
    let cd = e.app.dirs.servers().join(c["id"].as_str().unwrap());
    let nb = c["bedrockPort"].as_u64().unwrap();
    assert!(fs::read_to_string(cd.join("plugins/Geyser-Spigot/config.yml"))
        .unwrap()
        .contains(&format!("port: {nb}")));
    assert!(cd.join("world/level.dat").exists());
}

#[test]
fn software_update_keeps_the_old_file_and_makes_a_backup() {
    let mut m = all();
    paper(&mut m, 12, b"PAPER-12");
    let e = env(m);
    let (id, dir) = make(&e, "paper");
    assert_eq!(call(&e, "servers.softwareStatus", json!(id))["available"], false);
    assert_eq!(fails(&e, "servers.updateSoftware", json!(id)).code, ErrorCode::Conflict);
    // So sieht ein Server aus, der mit einem älteren Build angelegt wurde.
    fs::write(dir.join("server.jar"), b"PAPER-9").unwrap();
    let f = e.app.dirs.data.join("servers.json");
    let t = fs::read_to_string(&f).unwrap().replace("\"build\": \"12\"", "\"build\": \"9\"");
    fs::write(&f, t).unwrap();
    let e = e.reopen(|m| paper(m, 12, b"PAPER-12"));
    let s = call(&e, "servers.softwareStatus", json!(id));
    assert_eq!(
        (s["available"].as_bool(), s["current"].as_str(), s["latest"].as_str()),
        (Some(true), Some("9"), Some("12"))
    );
    call(&e, "servers.updateSoftware", json!(id));
    assert_eq!(fs::read(dir.join("server.jar")).unwrap(), b"PAPER-12");
    assert_eq!(fs::read(dir.join(".trm/server.jar.alt")).unwrap(), b"PAPER-9");
    assert_eq!(call(&e, "backups.list", json!(id))[0]["label"], "vor-update");
}

#[test]
fn import_folder_and_icon() {
    let e = env(all());
    let src = e.dir.path().join("alt");
    fs::create_dir_all(src.join("world")).unwrap();
    let a = json!({"path":src,"name":"Alt","loader":"paper","mcVersion":"1.21.4","ramMb":2048,"acceptEula":true});
    let x = fails(&e, "servers.import", a.clone()).error;
    assert!(x.contains("Server-JAR"), "{x}");
    fs::write(src.join("paper-1.21.4.jar"), "x").unwrap();
    fs::write(src.join("server.properties"), "server-port=25599\nmotd=Alt\n").unwrap();
    let r = call(&e, "servers.import", a.clone());
    assert_eq!(
        (r["port"].as_u64(), r["launch"]["jar"].as_str()),
        (Some(25599), Some("paper-1.21.4.jar"))
    );
    assert!(src.join("world").exists(), "das Original bleibt unangetastet");
    let mut own = a;
    own["path"] = json!(e.app.dirs.servers());
    assert!(fails(&e, "servers.import", own).error.contains("nicht importiert"));
    let id = r["id"].as_str().unwrap();
    run_and_stop(&e, id);

    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x40".to_vec();
    let enc = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    call(&e, "servers.setIcon", json!({"id":id,"png":enc(&png)}));
    assert_eq!(
        call(&e, "servers.getIcon", json!(id)),
        format!("data:image/png;base64,{}", enc(&png))
    );
    png[19] = 0x80;
    assert!(fails(&e, "servers.setIcon", json!({"id":id,"png":enc(&png)})).error.contains("64"));
}

#[test]
fn running_backup_restore_worlds_and_locks() {
    let e = env(all());
    let (id, dir) = make(&e, "paper");
    fs::create_dir_all(dir.join("world")).unwrap();
    fs::write(dir.join("world/level.dat"), "stand 1").unwrap();
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    let b = call(&e, "backups.create", json!({"id":id,"label":"Mein Backup"}));
    assert_eq!(b["label"], "mein-backup");
    let logs = || call(&e, "servers.logs", json!(id)).to_string();
    until("Speichern wieder an", || logs().contains("Speichern: save-on"));
    let l = logs();
    assert!(l.find("save-off").unwrap() < l.find("Saved the game").unwrap());
    for (c, a) in [
        ("backups.restore", json!({"id":id,"file":b["file"]})),
        ("worlds.reset", json!({"id":id,"name":"world"})),
        ("servers.clone", json!({"id":id,"name":"K"})),
        ("servers.updateSoftware", json!(id)),
    ] {
        assert_eq!(fails(&e, c, a).code, ErrorCode::Conflict, "{c} bei laufendem Server");
    }
    call(&e, "servers.stop", json!(id));
    assert!(wait_status(&e, &id, "stopped"));
    fs::write(dir.join("world/level.dat"), "stand 2").unwrap();
    let port = call(&e, "servers.properties.get", json!(id))["server-port"].clone();
    call(&e, "backups.restore", json!({"id":id,"file":b["file"]}));
    assert_eq!(fs::read_to_string(dir.join("world/level.dat")).unwrap(), "stand 1");
    assert_eq!(call(&e, "servers.properties.get", json!(id))["server-port"], port);

    let w = call(&e, "worlds.list", json!(id));
    assert_eq!((w[0]["name"].as_str(), w[0]["active"].as_bool()), (Some("world"), Some(true)));
    let out = e.dir.path().join("w.zip");
    call(&e, "worlds.export", json!({"id":id,"name":"world","dest":out}));
    assert_eq!(call(&e, "worlds.import", json!({"id":id,"zipPath":out})), "world-2");
    call(&e, "worlds.setActive", json!({"id":id,"name":"world-2"}));
    assert_eq!(call(&e, "worlds.list", json!(id))[0]["name"], "world-2");
    assert_eq!(
        fails(&e, "worlds.setActive", json!({"id":id,"name":"nix"})).code,
        ErrorCode::NotFound
    );
    call(&e, "worlds.reset", json!({"id":id,"name":"world-2"}));
    assert!(!dir.join("world-2").exists());
    assert!(call(&e, "backups.list", json!(id)).to_string().contains("vor-reset-world-2"));
}

#[test]
fn players_files_and_schedules() {
    let e = env(all());
    let (id, dir) = make(&e, "paper");
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    call(&e, "servers.command", json!({"id":id,"command":"join Alex"}));
    until("Alex online", || call(&e, "players.list", json!(id))[0]["online"] == true);
    let p = call(&e, "players.positions", json!(id));
    assert_eq!((p[0]["x"].as_f64(), p[0]["dim"].as_str()), (Some(12.5), Some("the_nether")));
    fs::write(dir.join("ops.json"), r#"[{"name":"alex"}]"#).unwrap();
    let pr = call(&e, "players.profile", json!({"id":id,"name":"Alex"}));
    assert_eq!(
        (pr["flags"]["op"].as_bool(), pr["flags"]["banned"].as_bool()),
        (Some(true), Some(false))
    );
    assert!(fails(&e, "players.action", json!({"id":id,"action":"op","name":"a\nstop"}))
        .error
        .contains("Spielername"));

    call(&e, "files.write", json!({"id":id,"path":"plugins/x.yml","content":"a: 1"}));
    assert_eq!(call(&e, "files.read", json!({"id":id,"path":"plugins/x.yml"}))["content"], "a: 1");
    assert_eq!(
        fails(&e, "files.read", json!({"id":id,"path":"../../servers.json"})).code,
        ErrorCode::InvalidArgs
    );

    // Zeitplan: Durchsage nach einer Minute, Neustart mit Vorwarnung.
    let task = |name: &str, action: Value| json!({"id":"","serverId":id,"name":name,"enabled":true,"spec":{"kind":"interval","everyMinutes":1},"action":action});
    call(
        &e,
        "schedules.save",
        task("Hallo", json!({"type":"announce","message":"Zeit für eine Pause"})),
    );
    let s = e.app.servers.clone();
    assert_eq!(s.run_schedules(chrono::Local::now()), 0);
    assert_eq!(s.run_schedules(chrono::Local::now() + chrono::Duration::seconds(61)), 1);
    let logs = || call(&e, "servers.logs", json!(id)).to_string();
    until("Durchsage", || logs().contains("[Server] Zeit für eine Pause"));
    let started = |e: &Env| call(e, "servers.list", Value::Null)[0]["startedAt"].as_u64();
    let first = started(&e);
    s.restart_with_warning(&id, 12).unwrap();
    until("neu gestartet", || started(&e).is_some_and(|t| Some(t) != first));
    assert!(e
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|(n, p)| n == "servers.log" && p.to_string().contains("in 10 Sekunden")));
    assert!(wait_status(&e, &id, "running"));
    call(&e, "servers.stop", json!(id));
    assert!(wait_status(&e, &id, "stopped"));
    call(&e, "servers.delete", json!(id));
    assert_eq!(call(&e, "schedules.list", Value::Null), json!([]));
}

#[test]
fn smart_start_sleeps_and_wakes() {
    let e = env(all());
    let (id, _) = make(&e, "paper");
    let view = || call(&e, "servers.list", Value::Null)[0].clone();
    let port = view()["port"].as_u64().unwrap() as u16;
    call(
        &e,
        "servers.update",
        json!({"id":id,"patch":{"smartStart":{"enabled":true,"idleMinutes":2}}}),
    );
    assert_eq!(view()["sleeping"], true);
    // Statusabfrage weckt nicht, sondern zeigt den Schlaftext.
    let st =
        e.rt.block_on(trm_core::ping::server_list_ping("127.0.0.1", port, Duration::from_secs(3)));
    assert!(st.is_ok(), "{st:?}");
    assert_eq!(view()["status"], "stopped");
    // Beitritt weckt ihn: Handshake mit „login“, dann Login Start.
    let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut hs = vec![0u8, 47, 9];
    hs.extend(b"localhost");
    hs.extend(port.to_be_bytes());
    hs.push(2);
    let mut out = vec![hs.len() as u8];
    out.extend(hs);
    out.extend([6, 0, 4, b'A', b'l', b'e', b'x']);
    c.write_all(&out).unwrap();
    assert!(wait_status(&e, &id, "running"), "{}", call(&e, "servers.logs", json!(id)));
    assert_eq!(view()["sleeping"], false);
    // Niemand da: Nach der eingestellten Zeit schläft er wieder ein.
    let s = e.app.servers.clone();
    let now = Instant::now();
    s.check_idle(now);
    s.check_idle(now + Duration::from_secs(59));
    assert_eq!(view()["status"], "running");
    s.check_idle(now + Duration::from_secs(61));
    until("schläft wieder", || view()["sleeping"] == true);
    // Von Hand starten muss den Port vom Wächter übernehmen (der Server bricht sonst beim Binden ab).
    run_and_stop(&e, &id);
    until("schläft wieder", || view()["sleeping"] == true);
    call(&e, "servers.delete", json!(id));
    assert!(std::net::TcpListener::bind(("0.0.0.0", port)).is_ok(), "Wächter hält den Port noch");
}

#[test]
fn stats_are_measured() {
    let e = env(all());
    let (id, _) = make(&e, "paper");
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    let sys = std::sync::Mutex::new(sysinfo::System::new());
    e.app.servers.sample(&sys);
    let h = call(&e, "stats.history", json!(id));
    assert_eq!(h.as_array().unwrap().len(), 1);
    assert!(h[0]["ramMb"].is_u64() && h[0]["t"].as_u64().unwrap() > 0);
}

/// Dual-Boot: Unter dem anderen System angelegt, hier zum ersten Mal gestartet.
#[test]
fn bedrock_server_of_the_other_system_gets_its_own_program() {
    let e = env(all());
    let (id, dir) = make(&e, "bedrock");
    let other = if trm_platform::WINDOWS {
        "bedrock_server"
    } else {
        "bedrock_server.exe"
    };
    let f = e.app.dirs.data.join("servers.json");
    let e = e.reopen(|h| {
        *h = all();
        fs::remove_file(dir.join(BEDROCK)).unwrap();
        fs::write(dir.join(other), "anderes System").unwrap();
        fs::write(dir.join("server.properties"), "server-name=Meine Welt\n").unwrap();
        let t = fs::read_to_string(&f)
            .unwrap()
            .replace(&format!("\"{BEDROCK}\""), &format!("\"{other}\""));
        fs::write(f, t).unwrap();
    });
    run_and_stop(&e, &id);
    assert!(dir.join(BEDROCK).is_file() && dir.join(other).is_file());
    assert!(fs::read_to_string(dir.join("server.properties")).unwrap().contains("Meine Welt"));
    assert!(!dir.join(".trm/bedrock-programm").exists());
}

/// Beide suchen ihren Port, bevor einer von ihnen in der Liste steht.
#[test]
fn servers_created_together_get_different_ports() {
    let mut m = all();
    m.hook = Some(std::sync::Arc::new(|url| {
        if url.contains("fill-data.papermc.io") {
            std::thread::sleep(Duration::from_millis(800));
        }
    }));
    let e = env(m);
    let made: Vec<Value> = std::thread::scope(|s| {
        let one = |n: &'static str| {
            let e = &e;
            s.spawn(move || {
                let mut i = input(n, "paper", "1.21.4");
                i["input"]["crossplay"] = json!(true);
                call(e, "servers.create", i)
            })
        };
        let all = [one("A"), one("B"), one("C")];
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    for k in ["port", "bedrockPort"] {
        let mut p: Vec<u64> = made.iter().map(|r| r[k].as_u64().unwrap()).collect();
        p.sort_unstable();
        p.dedup();
        assert_eq!(p.len(), 3, "{k}: {p:?}");
    }
    // Ein gescheiterter Versuch gibt seinen Port wieder her.
    let port = json!(free_port());
    let mut bad = input("K", "forge", "1.8.9");
    bad["input"]["port"] = port.clone();
    fails(&e, "servers.create", bad);
    let mut good = input("G", "paper", "1.21.4");
    good["input"]["port"] = port.clone();
    assert_eq!(call(&e, "servers.create", good)["port"], port);
}

#[test]
fn a_restored_bedrock_server_still_starts() {
    let e = env(all());
    let (id, _) = make(&e, "bedrock");
    let b = call(&e, "backups.create", json!({"id":id}));
    call(&e, "backups.restore", json!({"id":id,"file":b["file"]}));
    run_and_stop(&e, &id);
}

/// Ein schlafender Server ist nach dem Ändern des Ports sofort unter dem neuen erreichbar.
#[test]
fn sleeping_server_moves_to_its_new_port() {
    let e = env(all());
    let (id, _) = make(&e, "paper");
    call(
        &e,
        "servers.update",
        json!({"id":id,"patch":{"smartStart":{"enabled":true,"idleMinutes":2}}}),
    );
    let old = call(&e, "servers.list", Value::Null)[0]["port"].as_u64().unwrap() as u16;
    let new = free_port();
    call(
        &e,
        "servers.properties.set",
        json!({"id":id,"values":{"server-port":new.to_string()}}),
    );
    let ping = |p| {
        e.rt.block_on(trm_core::ping::server_list_ping("127.0.0.1", p, Duration::from_secs(3)))
    };
    assert!(ping(new).is_ok());
    assert!(ping(old).is_err());
    assert_eq!(call(&e, "servers.list", Value::Null)[0]["sleeping"], true);
}

/// Spieler mit Vorsilbe (Teams) oder ganz unlesbarem Namen zählen: Ihr Server geht nicht schlafen.
#[test]
fn smart_start_never_stops_a_server_with_players() {
    let e = env(all());
    let (id, _) = make(&e, "paper");
    call(
        &e,
        "servers.update",
        json!({"id":id,"patch":{"smartStart":{"enabled":true,"idleMinutes":2}}}),
    );
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    let s = e.app.servers.clone();
    let cmd = |c: &str| call(&e, "servers.command", json!({"id":id,"command":c}));
    let view = || call(&e, "servers.list", Value::Null)[0].clone();
    cmd("ghost [Admin] Steve");
    until("Steve erkannt", || {
        e.rt.block_on(s.reconcile());
        view()["players"] == json!(["Steve"])
    });
    let start = Instant::now();
    let idle = |min: u64| s.check_idle(start + Duration::from_secs(min * 60));
    idle(0);
    idle(60);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(view()["status"], "running");
    cmd("leave [Admin] Steve");
    until("Steve weg", || {
        e.rt.block_on(s.reconcile());
        view()["players"] == json!([])
    });
    cmd("ghost <<>>");
    std::thread::sleep(Duration::from_millis(200));
    e.rt.block_on(s.reconcile());
    idle(120);
    idle(180);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(view()["status"], "running");
    // Wirklich leer: Jetzt darf er schlafen.
    cmd("leave <<>>");
    std::thread::sleep(Duration::from_millis(200));
    e.rt.block_on(s.reconcile());
    idle(240);
    idle(300);
    until("schläft", || view()["sleeping"] == true);
}
