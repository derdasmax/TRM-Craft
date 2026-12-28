//! Mods, Modpacks, Sicherheitscheck, Error-Assistent, Speicher, Geheimnisse und Benachrichtigungen gegen Attrappen.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use trm_app::http::testing::MockHttp;
use trm_remote::protocol::ErrorCode;

const MR: &str = "https://api.modrinth.com/v2";

fn jar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}
fn call(e: &Env, c: &str, a: Value) -> Value {
    e.app.handle(c, a).unwrap_or_else(|x| panic!("{c}: {}", x.error))
}
fn fails(e: &Env, c: &str, a: Value) -> ErrorCode {
    e.app.handle(c, a).unwrap_err().code
}
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}
fn make(e: &Env, loader: &str) -> (String, PathBuf) {
    let i =
        json!({"token":"t","input":{"name":"S","loader":loader,"mcVersion":"1.21.4","ramMb":1024,"port":free_port(),"acceptEula":true}});
    let r = call(e, "servers.create", i);
    let id = r["id"].as_str().unwrap().to_string();
    let d = e.app.dirs.servers().join(&id);
    (id, d)
}
/// Ein Projekt bei Modrinth mit einer Version.
fn project(m: &mut MockHttp, id: &str, version: &str, body: &[u8], deps: Value) -> Value {
    let url = format!("https://cdn.modrinth.com/data/{id}/{version}.jar");
    m.files.insert(url.clone(), body.to_vec());
    let v = json!({"id": format!("{id}-{version}"), "version_number": version, "version_type": "release", "dependencies": deps,
        "files": [{"primary": true, "filename": format!("{id}-{version}.jar"), "url": url,
            "hashes": {"sha512": hex::encode(Sha512::digest(body)), "sha1": sha1_hex(body)}}]});
    let q = "loaders=%5B%22fabric%22%5D&game_versions=%5B%221.21.4%22%5D";
    m.texts.insert(format!("{MR}/project/{id}/version?{q}"), json!([v]).to_string());
    m.texts
        .insert(format!("{MR}/project/{id}"), json!({"title": id.to_uppercase()}).to_string());
    v
}
fn files(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d)
        .map(|r| r.flatten().map(|e| e.file_name().into_string().unwrap()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn mods_with_dependencies_updates_and_checksums() {
    let mut m = http(true);
    fabric(&mut m);
    project(&mut m, "api", "1", b"API", json!([]));
    project(
        &mut m,
        "sodium",
        "1",
        b"SODIUM-1",
        json!([{"project_id":"api","dependency_type":"required"}]),
    );
    project(&mut m, "falsch", "1", b"X", json!([]));
    m.files
        .insert("https://cdn.modrinth.com/data/falsch/1.jar".into(), b"MANIPULIERT".to_vec());
    // Die Aktualisierung bietet Version 2 an.
    let mut other = MockHttp::default();
    let v2 = project(&mut other, "sodium", "2", b"SODIUM-2", json!([]));
    m.texts.insert(
        format!("POST {MR}/version_files/update"),
        json!({ sha1_hex(b"SODIUM-1"): v2, sha1_hex(b"API"): {"id":"api-1","version_number":"1","files":[]} }).to_string(),
    );
    let e = env(m);
    let (id, dir) = make(&e, "fabric");
    let r = call(&e, "mods.install", json!({"id":id,"source":"modrinth","projectId":"sodium"}));
    assert_eq!(r["installed"].as_array().unwrap().len(), 2);
    assert_eq!(files(&dir.join("mods")), ["api-1.jar", "sodium-1.jar"]);
    // Falsche Prüfsumme: Es bleibt nichts zurück.
    assert_eq!(
        fails(&e, "mods.install", json!({"id":id,"source":"modrinth","projectId":"falsch"})),
        ErrorCode::Network
    );
    assert_eq!(files(&dir.join("mods")).len(), 2);
    call(&e, "mods.toggle", json!({"id":id,"file":"api-1.jar","enabled":false}));
    assert_eq!(files(&dir.join("mods")), ["api-1.jar.disabled", "sodium-1.jar"]);
    let u = call(&e, "mods.checkUpdates", json!(id));
    assert_eq!(u.as_array().unwrap().len(), 1, "{u}");
    let e = e.reopen(|h| {
        h.texts.extend(other.texts);
        h.files.extend(other.files);
    });
    call(&e, "mods.update", json!({"id":id,"file":"sodium-1.jar"}));
    assert_eq!(files(&dir.join("mods")), ["api-1.jar.disabled", "sodium-2.jar"]);
    let b = call(&e, "backups.list", json!(id));
    assert!(b[0]["file"].as_str().unwrap_or("").contains("vor-mod-update"), "{b}");
    // Eigene Dateien: Ein Bukkit-Plugin gehört nicht auf Fabric.
    let p = e.dir.path().join("plugin.jar");
    fs::write(&p, jar(&[("plugin.yml", b"name: X")])).unwrap();
    let r = call(&e, "mods.addFiles", json!({"id":id,"paths":[p]}));
    assert!(r["installed"].as_array().unwrap().is_empty() && r["warnings"][0].as_str().unwrap().contains("bukkit"));
    call(&e, "mods.remove", json!({"id":id,"file":"api-1.jar"}));
    assert_eq!(call(&e, "mods.installed", json!(id)).as_array().unwrap().len(), 1);
    assert_eq!(
        fails(&e, "mods.remove", json!({"id":id,"file":"../server.jar"})),
        ErrorCode::NotFound
    );
}

#[test]
fn modpacks_from_file() {
    let mut m = http(true);
    fabric(&mut m);
    m.files.insert("https://cdn.modrinth.com/a.jar".into(), b"A".to_vec());
    let e = env(m);
    let entry = |p: &str, url: &str, server: &str| json!({"path":p,"downloads":[url],"hashes":{"sha512":hex::encode(Sha512::digest(b"A"))},"env":{"server":server}});
    let index = json!({"name":"Mein Pack","dependencies":{"minecraft":"1.21.4","fabric-loader":"0.15.0"},"files":[
        entry("mods/a.jar","https://cdn.modrinth.com/a.jar","required"),
        entry("mods/client.jar","https://cdn.modrinth.com/a.jar","unsupported"),
        entry("mods/fremd.jar","https://boese.example/a.jar","required")]});
    let pack = |extra: &str| {
        let p = e.dir.path().join("p.mrpack");
        fs::write(
            &p,
            jar(&[
                ("modrinth.index.json", index.to_string().as_bytes()),
                (extra, b"server-port=1\nmotd=Pack\n"),
            ]),
        )
        .unwrap();
        json!({"token":"p","source":{"type":"file","path":p},"ramMb":2048,"acceptEula":true})
    };
    let r = call(&e, "modpacks.install", pack("overrides/server.properties"));
    let dir = e.app.dirs.servers().join(r["record"]["id"].as_str().unwrap());
    assert_eq!(r["record"]["name"], "Mein Pack");
    assert_eq!(files(&dir.join("mods")), ["a.jar"]);
    assert_eq!(r["warnings"], json!(["Konnte mods/fremd.jar nicht laden."]));
    let p = fs::read_to_string(dir.join("server.properties")).unwrap();
    assert!(p.contains("motd=Pack") && p.contains(&format!("server-port={}", r["record"]["port"])));
    // Ein Pack, das aus dem Ordner ausbrechen will, hinterlässt keinen Server.
    assert!(e.app.handle("modpacks.install", pack("overrides/../../../boese.txt")).is_err());
    assert_eq!(call(&e, "servers.list", Value::Null).as_array().unwrap().len(), 1);
    assert!(!e.dir.path().join("boese.txt").exists());
}

/// Solange die Mods noch laden, startet der neue Server nicht: Sonst entstünde seine Welt ohne sie.
#[test]
fn a_server_can_not_start_while_its_modpack_installs() {
    let mut m = http(true);
    fabric(&mut m);
    m.files.insert("https://cdn.modrinth.com/a.jar".into(), b"A".to_vec());
    let gate = Gate::on(&mut m, "cdn.modrinth.com/a.jar");
    let e = env(m);
    let p = e.dir.path().join("p.mrpack");
    let index = json!({"name":"Pack","dependencies":{"minecraft":"1.21.4","fabric-loader":"0.16.9"},"files":[
        {"path":"mods/a.jar","downloads":["https://cdn.modrinth.com/a.jar"],"hashes":{"sha512":hex::encode(Sha512::digest(b"A"))}}]});
    fs::write(&p, jar(&[("modrinth.index.json", index.to_string().as_bytes())])).unwrap();
    let id = std::thread::scope(|s| {
        let t = s.spawn(|| {
            call(
                &e,
                "modpacks.install",
                json!({"token":"p","source":{"type":"file","path":p},"ramMb":2048,"acceptEula":true}),
            )
        });
        gate.reached();
        let l = call(&e, "servers.list", Value::Null);
        let started = e.app.handle("servers.start", l[0]["id"].clone());
        gate.open();
        assert_eq!(started.unwrap_err().code, ErrorCode::Conflict);
        t.join().unwrap()["record"]["id"].clone()
    });
    // Danach ist er frei.
    call(&e, "servers.start", id.clone());
    assert!(wait_status(&e, id.as_str().unwrap(), "running"));
}

/// Wer eine bekannte gefährliche Datei noch einmal in den Ordner legt, ist trotzdem geschützt.
#[test]
fn dangerous_files_are_caught_again() {
    let mut m = http(true);
    fabric(&mut m);
    let e = env(m);
    let (id, dir) = make(&e, "fabric");
    let bad = jar(&[("a/A.class", b"files-8ie.pages.dev")]);
    fs::create_dir_all(dir.join("mods")).unwrap();
    for name in ["boese.jar", "boese.jar", "umbenannt.jar"] {
        fs::write(dir.join("mods").join(name), &bad).unwrap();
        call(&e, "servers.start", json!(id));
        assert!(wait_status(&e, &id, "running"));
        assert!(files(&dir.join("mods")).is_empty(), "{name} liegt noch im Ordner");
        call(&e, "servers.stop", json!(id));
        assert!(wait_status(&e, &id, "stopped"));
    }
}

#[test]
fn dangerous_files_are_quarantined_before_the_start() {
    let mut m = http(true);
    fabric(&mut m);
    let e = env(m);
    let (id, dir) = make(&e, "fabric");
    fs::create_dir_all(dir.join("mods")).unwrap();
    fs::write(dir.join("mods/boese.jar"), jar(&[("a/A.class", b"files-8ie.pages.dev")])).unwrap();
    fs::write(dir.join("mods/gut.jar"), jar(&[("a/A.class", b"harmlos")])).unwrap();
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    assert_eq!(files(&dir.join("mods")), ["gut.jar"]);
    let l = call(&e, "security.list", json!({"serverId":id}));
    let bad = l.as_array().unwrap().iter().find(|v| v["file"] == "boese.jar").unwrap();
    assert!(bad["verdict"] == "red" && bad["quarantined"] == true);
    assert!(e.host.0.lock().unwrap().iter().any(|n| n.contains("Quarantäne")));
    let p = call(&e, "problems.list", json!({"serverId":id}));
    assert!(p.as_array().unwrap().iter().any(|p| p["defId"] == "mod-quarantined"), "{p}");
    call(&e, "servers.stop", json!(id));
    assert_eq!(
        fails(&e, "security.release", json!({"serverId":id,"file":"../boese.jar"})),
        ErrorCode::NotFound
    );
    call(&e, "security.release", json!({"serverId":id,"file":"boese.jar"}));
    // Freigegeben bleibt freigegeben, auch beim nächsten Scan.
    let l = call(&e, "security.scan", json!({"serverId":id}));
    assert!(
        l.as_array()
            .unwrap()
            .iter()
            .all(|v| v["verdict"] == "yellow" && v["quarantined"].is_null()),
        "{l}"
    );
    assert_eq!(files(&dir.join("mods")).len(), 2);
}

#[test]
fn problems_are_found_explained_and_fixed() {
    let e = env(http(true));
    let (id, dir) = make(&e, "vanilla");
    let list = || call(&e, "problems.list", json!({"serverId":id})).as_array().unwrap().clone();
    // Beim Absturz zählt auch der Crash-Report.
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    fs::create_dir_all(dir.join("crash-reports")).unwrap();
    fs::write(
        dir.join("crash-reports/crash-1.txt"),
        "java.lang.OutOfMemoryError: Java heap space\n",
    )
    .unwrap();
    call(&e, "servers.update", json!({"id":id,"patch":{"autoRestart":false}}));
    call(&e, "servers.command", json!({"id":id,"command":"crash 1"}));
    until("Speicherfehler erkannt", || list().iter().any(|p| p["defId"] == "java-oom-heap"));
    let p = list().into_iter().find(|p| p["defId"] == "java-oom-heap").unwrap();
    assert!(p["status"] == "open" && p["firstSeen"].is_u64() && p["steps"].as_array().is_some_and(|s| !s.is_empty()));
    // Weitere Zeilen des Absturzes können noch Probleme ergänzen.
    until("Zähler stimmt", || {
        call(&e, "problems.counts", Value::Null)[&id] == json!(list().len())
    });
    assert_eq!(call(&e, "health.all", Value::Null)[&id]["level"], "red");
    let r = call(&e, "problems.fix", json!({"serverId":id,"key":p["key"]}));
    assert_eq!(r["ok"], true, "{r}");
    let ram = call(&e, "servers.list", Value::Null)[0]["ramMb"].as_u64().unwrap();
    assert!(ram > 1024, "{ram}");
    let t = call(&e, "problems.report", json!({"serverId":id,"key":p["key"]}));
    assert!(t.as_str().unwrap().contains("TRM-Craft Fehlerbericht"));
    // Ohne Zustimmung und Schlüssel geht nichts an eine KI.
    assert_eq!(
        fails(&e, "problems.explainAi", json!({"serverId":id,"key":p["key"]})),
        ErrorCode::InvalidArgs
    );
    // Behobenes übersteht einen Neustart der App.
    let e = e.reopen(|_| {});
    let l = call(&e, "problems.list", json!({"serverId":id}));
    assert!(l.as_array().unwrap().iter().any(|x| x["key"] == p["key"] && x["status"] == "fixed"));
    // Vorab-Prüfung: Der Port ist belegt, die Lösung stellt um.
    let port = call(&e, "servers.list", Value::Null)[0]["port"].as_u64().unwrap() as u16;
    let _l = std::net::TcpListener::bind(("0.0.0.0", port)).unwrap();
    let w = call(&e, "problems.preflight", json!({"serverId":id}));
    assert!(w.as_array().unwrap().iter().any(|x| x["id"] == "port"), "{w}");
}

#[test]
fn mod_doctor_finds_the_culprit() {
    let mut m = http(true);
    fabric(&mut m);
    let e = env(m);
    let (id, dir) = make(&e, "fabric");
    fs::create_dir_all(dir.join("mods")).unwrap();
    for f in ["a", "b", "kaputt", "x", "z"] {
        fs::write(dir.join(format!("mods/{f}.jar")), jar(&[("fabric.mod.json", f.as_bytes())])).unwrap();
    }
    call(&e, "mods.toggle", json!({"id":id,"file":"z.jar","enabled":false}));
    call(&e, "problems.doctor", json!({"serverId":id,"action":"start"}));
    assert_eq!(
        fails(&e, "problems.doctor", json!({"serverId":id,"action":"undo"})),
        ErrorCode::Conflict
    );
    let state = || {
        e.events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|x| x.0 == "problems.doctor")
            .unwrap()
            .1
            .clone()
    };
    until("Doktor fertig", || ["done", "failed"].contains(&state()["phase"].as_str().unwrap()));
    assert_eq!(state()["culprit"], "kaputt.jar", "{}", state());
    assert_eq!(
        files(&dir.join("mods")),
        ["a.jar", "b.jar", "kaputt.jar.disabled", "x.jar", "z.jar.disabled"]
    );
    call(&e, "problems.doctor", json!({"serverId":id,"action":"undo"}));
    assert_eq!(
        files(&dir.join("mods")),
        ["a.jar", "b.jar", "kaputt.jar", "x.jar", "z.jar.disabled"]
    );
}

#[test]
fn storage_is_cleaned_into_the_trash_and_restored() {
    let e = env(http(true));
    let (id, dir) = make(&e, "vanilla");
    fs::write(dir.join("halb.part"), "1234").unwrap();
    fs::create_dir_all(dir.join("world")).unwrap();
    fs::write(dir.join("world/level.dat"), "W").unwrap();
    let r = call(&e, "storage.scan", Value::Null);
    let item = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "cache")
        .unwrap()
        .clone();
    assert!(item["bytes"] == 4 && r["freeGb"].as_f64().unwrap() > 0.0);
    // Eine erfundene Kennung löscht nichts.
    let c = call(&e, "storage.cleanup", json!([item["id"], "/etc/passwd"]));
    assert_eq!((c["removed"].as_u64(), &c["skipped"]), (Some(1), &json!(["/etc/passwd"])));
    assert!(!dir.join("halb.part").exists() && dir.join("world/level.dat").exists());
    let t = call(&e, "storage.trash", Value::Null);
    assert_eq!(call(&e, "storage.restore", t[0]["id"].clone()), true);
    assert_eq!(fs::read_to_string(dir.join("halb.part")).unwrap(), "1234");
    // Ein gelöschter Server kommt vollständig zurück, auch in die Liste.
    call(
        &e,
        "secrets.set",
        json!({"name":format!("discord:{id}"),"value":"https://discord.com/api/webhooks/1/a"}),
    );
    call(&e, "servers.delete", json!(id));
    assert_eq!(call(&e, "secrets.has", json!(format!("discord:{id}"))), false);
    let t = call(&e, "storage.trash", Value::Null);
    assert_eq!(call(&e, "storage.restore", t[0]["id"].clone()), true);
    assert_eq!(call(&e, "servers.list", Value::Null)[0]["id"], json!(id));
    assert!(dir.join("world/level.dat").exists());
    fs::write(dir.join("halb.part"), "1").unwrap();
    let r = call(&e, "storage.scan", Value::Null);
    let item = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "cache")
        .unwrap()
        .clone();
    call(&e, "storage.cleanup", json!([item["id"]]));
    assert_eq!(call(&e, "storage.emptyTrash", Value::Null), 1);
    assert_eq!(files(&e.app.dirs.trash()), ["manifest.json"]);
}

#[test]
fn discord_secrets_and_settings() {
    let mut m = http(true);
    m.texts
        .insert("POST https://discord.com/api/webhooks/1/geheim".into(), String::new());
    let log = m.log.clone();
    let e = env(m);
    let (id, _) = make(&e, "vanilla");
    let name = format!("discord:{id}");
    assert_eq!(fails(&e, "notify.discordTest", json!(id)), ErrorCode::InvalidArgs);
    assert_eq!(
        fails(&e, "secrets.set", json!({"name":name,"value":"https://example.com/x"})),
        ErrorCode::InvalidArgs
    );
    assert_eq!(
        fails(&e, "secrets.set", json!({"name":"remote-tokens","value":"x"})),
        ErrorCode::InvalidArgs
    );
    call(
        &e,
        "secrets.set",
        json!({"name":name,"value":"https://discord.com/api/webhooks/1/geheim"}),
    );
    call(&e, "notify.discordTest", json!(id));
    call(
        &e,
        "servers.update",
        json!({"id":id,"patch":{"notify":{"desktop":true,"discord":true,"joins":true}}}),
    );
    call(&e, "servers.start", json!(id));
    assert!(wait_status(&e, &id, "running"));
    call(&e, "servers.command", json!({"id":id,"command":"join Max"}));
    let sent = |t: &str| log.lock().unwrap().iter().any(|c| c.contains("discord.com") && c.contains(t));
    until("Discord: online und Beitritt", || sent("ist online") && sent("Max hat"));
    assert!(e.host.0.lock().unwrap().iter().any(|n| n.contains("Max hat S betreten")));
    call(&e, "servers.stop", json!(id));
    // Einstellungen als Datei: ohne Geheimnisse und ohne Kopplungen, Fremdes wird ignoriert.
    let f = e.dir.path().join("e.json");
    call(&e, "settings.update", json!({"theme":"light"}));
    call(&e, "settings.export", json!(f));
    let t = fs::read_to_string(&f).unwrap();
    assert!(!t.contains("geheim") && !t.contains("\"remote\""));
    call(&e, "settings.update", json!({"theme":"dark"}));
    fs::write(&f, t.replacen("\"theme\"", "\"quatsch\": 1, \"theme\"", 1)).unwrap();
    let s = call(&e, "settings.import", json!(f));
    assert!(s["theme"] == "light" && s["quatsch"].is_null(), "{s}");
    fs::write(&f, "{}").unwrap();
    assert_eq!(fails(&e, "settings.import", json!(f)), ErrorCode::InvalidArgs);
    // Links: nur https, sonst ließen sich beliebige Programme öffnen.
    assert_eq!(fails(&e, "shell.openExternal", json!("file:///etc/passwd")), ErrorCode::InvalidArgs);
    call(&e, "shell.openExternal", json!("https://modrinth.com"));
    call(&e, "app.log", json!({"level":"error","msg":"Zeile 1\nZeile 2"}));
    assert!(fs::read_to_string(e.app.dirs.logs.join("renderer.log"))
        .unwrap()
        .contains("ERROR Zeile 1\n    Zeile 2"));
    // Absturzbericht der App.
    assert_eq!(call(&e, "app.crash.get", Value::Null), Value::Null);
    trm_app::system::record_crash(&e.app.dirs.data, "2", "Rust", "in /home/paula/x");
    assert_eq!(call(&e, "app.crash.get", Value::Null)["text"], "in /home/<Benutzer>/x");
    call(&e, "app.crash.clear", Value::Null);
    assert_eq!(call(&e, "app.crash.get", Value::Null), Value::Null);
    assert!(call(&e, "debug.report", Value::Null)["processes"][0]["memMb"].as_u64().unwrap() > 0);
}

#[test]
fn benchmark_measures_this_computer() {
    let e = env(http(true));
    let r = call(&e, "bench.run", json!({"network":false}));
    assert!(r["metrics"]["cpuSingle"].as_f64().unwrap() > 1.0 && r["metrics"]["diskWriteMBs"].as_f64().unwrap() > 0.0);
    assert_eq!(call(&e, "bench.history", Value::Null).as_array().unwrap().len(), 1);
    assert!(!e.app.dirs.data.join("bench-tmp").exists());
}
